//! Mid-turn steering across a tool-call boundary. The existing witness
//! (`steered_messages_inject_before_the_next_model_call`) steers a turn that
//! never calls a tool, so it only proves the append happens. The interesting
//! case is the one the deck actually produces: the user types `>` while a tool
//! round is in flight, so the steer lands on a transcript whose tail is a
//! `Tool` message answering an assistant `tool_use`.
//!
//! Two rules have to hold there. Every tool result must still be paired
//! with the call that produced it (an orphaned `tool_use` is a hard provider
//! 400 that fails the whole turn), and the steer must be positioned so the
//! next model call actually observes it.

use super::budget_boundaries::{
    the_next_message_answers_the_dangling_call, transcript_with_an_unanswered_tool_call,
};
use super::*;

/// A [`crate::ports::TurnSteering`] that withholds its queue until the Nth
/// drain, so the steer lands at a chosen step boundary rather than the first.
struct SteerAtDrain {
    queue: std::sync::Mutex<Vec<String>>,
    fire_on_drain: u32,
    drains: AtomicU32,
}

impl crate::ports::TurnSteering for SteerAtDrain {
    fn drain_steering(&self) -> Vec<String> {
        let n = self.drains.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.fire_on_drain {
            std::mem::take(&mut *self.queue.lock().unwrap())
        } else {
            Vec::new()
        }
    }
    fn soft_stop_requested(&self) -> bool {
        false
    }
}

/// A [`crate::ports::TurnSteering`] that requests the soft stop immediately.
struct StopNow;

impl crate::ports::TurnSteering for StopNow {
    fn drain_steering(&self) -> Vec<String> {
        Vec::new()
    }
    fn soft_stop_requested(&self) -> bool {
        true
    }
}

/// The soft stop keeps history the next turn can reuse — including history a
/// CALLER handed in with an unanswered `tool_use` (the engine's own path
/// never leaves one open at this boundary). The cancel exit has always
/// closed the pairing; the soft stop lands at the same boundary with the
/// same keep-the-transcript contract, so it must repair the same shape or
/// the kept history hard-fails the next provider call.
#[tokio::test(start_paused = true)]
async fn a_soft_stop_closes_caller_supplied_open_tool_calls() {
    let provider = ScriptedProvider {
        id: "scripted".into(),
        script: TokioMutex::new(vec![Ok(text_result("never reached"))]),
        calls: Arc::new(AtomicU32::new(0)),
    };
    let tools = CountingTools {
        calls: Arc::new(AtomicU32::new(0)),
    };
    let sleeper = PausedSleeper;
    let steering = StopNow;
    let seams = TurnCapabilities {
        steering: Some(&steering),
        ..TurnCapabilities::none()
    };
    let engine = Engine::assemble(&provider, &tools, EngineConfig::default(), &sleeper, seams);
    // A caller-injected assistant message whose call nothing answered.
    let mut messages = vec![
        CompletionMessage::system("sys"),
        CompletionMessage::user("the task"),
        CompletionMessage {
            role: MessageRole::Assistant,
            content: String::new(),
            tool_calls: vec![ToolCall {
                call_id: "orphan".into(),
                name: "bash".into(),
                input: serde_json::json!({}),
            }],
            tool_results: Vec::new(),
            attachments: Vec::new(),
        },
    ];
    let mut budget = BudgetGuard::new(BudgetMode::Off, None, None);
    let (tx, _rx) = mpsc::unbounded_channel();

    let outcome = engine.run_turn(&mut messages, &mut budget, &tx).await;
    assert!(
        matches!(outcome, TurnOutcome::Aborted { ref reason, .. } if reason == SOFT_STOP_REASON),
        "got {outcome:?}"
    );
    assert_eq!(
        provider.calls.load(Ordering::SeqCst),
        0,
        "the stop must land before any model call"
    );
    assert_tool_pairing(&messages);
    let closing = messages.last().expect("a closing Tool message");
    assert_eq!(closing.role, MessageRole::Tool);
    assert!(
        matches!(
            &closing.tool_results[..],
            [ToolResult { call_id, output: ToolOutput::Error { message, .. } }]
                if call_id == "orphan" && message.contains("stopped by user")
        ),
        "the orphan must be closed with the soft-stop wording: {closing:?}"
    );
}

/// A steer that drains onto a caller's unanswered `tool_use` goes behind the
/// call's result, in the transcript and on the event stream.
#[tokio::test(start_paused = true)]
async fn a_steer_lands_behind_the_answer_to_a_caller_supplied_open_call() {
    let provider = ScriptedProvider {
        id: "scripted".into(),
        script: TokioMutex::new(vec![Ok(text_result("done"))]),
        calls: Arc::new(AtomicU32::new(0)),
    };
    let tools = CountingTools {
        calls: Arc::new(AtomicU32::new(0)),
    };
    let sleeper = PausedSleeper;
    let steering = SteerAtDrain {
        queue: std::sync::Mutex::new(vec!["check the tests".into(), "and the docs".into()]),
        fire_on_drain: 1,
        drains: AtomicU32::new(0),
    };
    let seams = TurnCapabilities {
        steering: Some(&steering),
        ..TurnCapabilities::none()
    };
    let engine = Engine::assemble(&provider, &tools, EngineConfig::default(), &sleeper, seams);
    let mut messages = transcript_with_an_unanswered_tool_call();
    let mut budget = BudgetGuard::new(BudgetMode::Off, None, None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    let outcome = engine.run_turn(&mut messages, &mut budget, &tx).await;
    assert!(
        matches!(outcome, TurnOutcome::Completed { .. }),
        "got {outcome:?}"
    );
    assert!(
        the_next_message_answers_the_dangling_call(&messages),
        "the steer must not split the call from its result: {messages:?}"
    );
    assert_tool_pairing(&messages);
    let users: Vec<&str> = messages
        .iter()
        .filter(|m| m.role == MessageRole::User)
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(users, ["the task", "check the tests", "and the docs"]);

    let mut order = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            AgentEvent::ToolResult { .. } => order.push("result"),
            AgentEvent::Steered { .. } => order.push("steer"),
            _ => {}
        }
    }
    assert_eq!(order, ["result", "steer", "steer"]);
}

/// A steer that closes a caller's open call also clears the way for a due
/// deadline notice, so the model call on this step carries both. Two parallel
/// calls, one already answered: only the open one gets a result here.
#[tokio::test(start_paused = true)]
async fn a_steer_that_answers_an_open_call_lets_a_due_notice_through() {
    let provider = ScriptedProvider {
        id: "scripted".into(),
        script: TokioMutex::new(vec![Ok(text_result("done"))]),
        calls: Arc::new(AtomicU32::new(0)),
    };
    let tools = CountingTools {
        calls: Arc::new(AtomicU32::new(0)),
    };
    let sleeper = PausedSleeper;
    let steering = SteerAtDrain {
        queue: std::sync::Mutex::new(vec!["check the tests".into()]),
        fire_on_drain: 1,
        drains: AtomicU32::new(0),
    };
    let seams = TurnCapabilities {
        steering: Some(&steering),
        ..TurnCapabilities::none()
    };
    let engine = Engine::assemble(&provider, &tools, EngineConfig::default(), &sleeper, seams);
    let mut messages = transcript_with_an_unanswered_tool_call();
    let opened = messages.len() - 1;
    messages[opened].tool_calls.push(ToolCall {
        call_id: "answered".into(),
        name: "bash".into(),
        input: serde_json::json!({}),
    });
    messages.push(CompletionMessage {
        role: MessageRole::Tool,
        content: String::new(),
        tool_calls: Vec::new(),
        tool_results: vec![ToolResult {
            call_id: "answered".into(),
            output: ToolOutput::error("closed"),
        }],
        attachments: Vec::new(),
    });
    let mut budget = BudgetGuard::new(BudgetMode::Off, None, None);
    budget.set_task_deadline(Some(
        std::time::Instant::now() + std::time::Duration::from_secs(90),
    ));
    let (tx, _rx) = mpsc::unbounded_channel();

    engine.run_turn(&mut messages, &mut budget, &tx).await;

    assert_tool_pairing(&messages);
    let closing = &messages[opened + 2];
    assert_eq!(closing.role, MessageRole::Tool, "{messages:?}");
    assert_eq!(
        closing.tool_results.len(),
        1,
        "only the open call: {closing:?}"
    );
    assert_eq!(messages[opened + 3].content, "check the tests");
    assert!(
        messages[opened + 4]
            .content
            .starts_with(crate::driver::deadline_notice::DEADLINE_MARKER_PREFIX),
        "the notice follows the steer on the same step: {messages:?}"
    );
}

/// A steer typed just before Esc survives the soft stop, and still goes
/// behind the open call's result.
#[tokio::test(start_paused = true)]
async fn a_soft_stop_keeps_a_steer_that_met_an_open_call() {
    let provider = ScriptedProvider {
        id: "scripted".into(),
        script: TokioMutex::new(vec![Ok(text_result("never reached"))]),
        calls: Arc::new(AtomicU32::new(0)),
    };
    let tools = CountingTools {
        calls: Arc::new(AtomicU32::new(0)),
    };
    let sleeper = PausedSleeper;
    let steering = TestSteering {
        queue: std::sync::Mutex::new(vec!["check the tests".into()]),
        stop_after_drains: Some(0),
        drains: AtomicU32::new(0),
    };
    let seams = TurnCapabilities {
        steering: Some(&steering),
        ..TurnCapabilities::none()
    };
    let engine = Engine::assemble(&provider, &tools, EngineConfig::default(), &sleeper, seams);
    let mut messages = transcript_with_an_unanswered_tool_call();
    let mut budget = BudgetGuard::new(BudgetMode::Off, None, None);
    let (tx, _rx) = mpsc::unbounded_channel();

    let outcome = engine.run_turn(&mut messages, &mut budget, &tx).await;
    assert!(
        matches!(outcome, TurnOutcome::Aborted { ref reason, .. } if reason == SOFT_STOP_REASON),
        "got {outcome:?}"
    );
    assert!(
        the_next_message_answers_the_dangling_call(&messages),
        "the steer must not split the call from its result: {messages:?}"
    );
    assert_eq!(
        messages.last().map(|m| (m.role, m.content.as_str())),
        Some((MessageRole::User, "check the tests")),
        "the stop must keep the steer"
    );
}

#[tokio::test(start_paused = true)]
async fn a_steer_after_a_tool_round_keeps_every_call_paired_with_its_result() {
    // Step 0 calls a tool; step 1's boundary is where the steer lands, so the
    // transcript it appends to ends with the Tool message from step 0.
    let provider = ScriptedProvider {
        id: "scripted".into(),
        script: TokioMutex::new(vec![
            Ok(tool_call_result("c1", "bash")),
            Ok(text_result("done, and I read the tests too")),
        ]),
        calls: Arc::new(AtomicU32::new(0)),
    };
    let tools = CountingTools {
        calls: Arc::new(AtomicU32::new(0)),
    };
    let sleeper = PausedSleeper;
    let steering = SteerAtDrain {
        queue: std::sync::Mutex::new(vec!["also check the tests".into()]),
        fire_on_drain: 2,
        drains: AtomicU32::new(0),
    };
    let seams = TurnCapabilities {
        steering: Some(&steering),
        ..TurnCapabilities::none()
    };
    let engine = Engine::assemble(&provider, &tools, EngineConfig::default(), &sleeper, seams);
    let mut messages = vec![
        CompletionMessage::system("sys"),
        CompletionMessage::user("the task"),
    ];
    let mut budget = BudgetGuard::new(BudgetMode::Off, None, None);
    let (tx, _rx) = mpsc::unbounded_channel();

    let outcome = engine.run_turn(&mut messages, &mut budget, &tx).await;
    assert!(
        matches!(outcome, TurnOutcome::Completed { .. }),
        "a steer arriving mid-tool-round must not fail the turn: {outcome:?}"
    );

    // The rule a provider enforces with a 400: no tool result may precede
    // the call it answers, and no call may be left unanswered.
    assert_tool_pairing(&messages);

    let steer_idx = messages
        .iter()
        .position(|m| m.role == MessageRole::User && m.content == "also check the tests")
        .expect("the steer must enter the conversation");
    let tool_idx = messages
        .iter()
        .position(|m| m.role == MessageRole::Tool)
        .expect("step 0's tool result");
    assert!(
        tool_idx < steer_idx,
        "the steer must land AFTER the tool result it interrupted, never between \
         the assistant tool_use and its answer — that orphans the call"
    );

    // And the model must actually have seen it: the reply that answers the
    // steer is committed after it.
    let last_assistant = messages
        .iter()
        .rposition(|m| m.role == MessageRole::Assistant)
        .expect("final assistant reply");
    assert!(
        steer_idx < last_assistant,
        "the steer must precede the model call that answers it"
    );
}

/// The shape the steer actually produces on the wire: two consecutive
/// user-role turns, because Stella renders a `Tool` message as a user turn
/// carrying `tool_result` blocks. This is legal on the Anthropic Messages API
/// (consecutive same-role turns are combined), and this witness pins the
/// transcript shape so a provider adapter that cannot tolerate it is caught
/// here rather than at runtime.
#[tokio::test(start_paused = true)]
async fn a_mid_tool_round_steer_leaves_a_tool_message_immediately_before_it() {
    let provider = ScriptedProvider {
        id: "scripted".into(),
        script: TokioMutex::new(vec![
            Ok(tool_call_result("c1", "bash")),
            Ok(text_result("done")),
        ]),
        calls: Arc::new(AtomicU32::new(0)),
    };
    let tools = CountingTools {
        calls: Arc::new(AtomicU32::new(0)),
    };
    let sleeper = PausedSleeper;
    let steering = SteerAtDrain {
        queue: std::sync::Mutex::new(vec!["actually, stop after this".into()]),
        fire_on_drain: 2,
        drains: AtomicU32::new(0),
    };
    let seams = TurnCapabilities {
        steering: Some(&steering),
        ..TurnCapabilities::none()
    };
    let engine = Engine::assemble(&provider, &tools, EngineConfig::default(), &sleeper, seams);
    let mut messages = vec![
        CompletionMessage::system("sys"),
        CompletionMessage::user("the task"),
    ];
    let mut budget = BudgetGuard::new(BudgetMode::Off, None, None);
    let (tx, _rx) = mpsc::unbounded_channel();

    let _ = engine.run_turn(&mut messages, &mut budget, &tx).await;

    let steer_idx = messages
        .iter()
        .position(|m| m.role == MessageRole::User && m.content == "actually, stop after this")
        .expect("the steer must enter the conversation");
    assert_eq!(
        messages[steer_idx - 1].role,
        MessageRole::Tool,
        "the steer lands directly on the tool answer, so the rendered request \
         carries two consecutive user turns: {:?}",
        messages.iter().map(|m| m.role).collect::<Vec<_>>()
    );
}
