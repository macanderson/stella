//! A hook's `systemMessage` from inside a turn reaches the person through
//! the event stream as an `AgentEvent::HookMessage`, and never the model.
//!
//! A sibling of `user_hooks.rs` because that file is near the 1500-line
//! limit.

use super::*;

/// The line every hook in these tests shows the person.
const LINE: &str = "Pick the workspace in the Oxagen app.";

/// Scripted answers, and the whole of every request the model was sent.
struct WatchedProvider {
    script: TokioMutex<Vec<CompletionResultAlias>>,
    requests: Arc<TokioMutex<Vec<String>>>,
}

#[async_trait]
impl Provider for WatchedProvider {
    fn id(&self) -> &str {
        "watched"
    }
    async fn complete_ref(
        &self,
        req: CompletionRequestRef<'_>,
    ) -> Result<CompletionResultAlias, ProviderError> {
        self.requests.lock().await.push(format!("{req:?}"));
        Ok(self.script.lock().await.remove(0))
    }
}

/// What one watched turn left behind.
struct Watched {
    /// The turn's events, in order.
    events: Vec<AgentEvent>,
    /// Each request the model was sent, whole.
    requests: Vec<String>,
    /// The transcript the next turn is built from.
    messages: Vec<CompletionMessage>,
    /// How often the tool ran.
    ran: u32,
}

/// A turn that calls `bash` once and then answers `done`, under `hooks`,
/// each hook printing `stdout`.
async fn run_watched(hooks: &str, stdout: &str) -> Watched {
    let requests = Arc::new(TokioMutex::new(Vec::new()));
    let provider = WatchedProvider {
        script: TokioMutex::new(vec![
            tool_call_result("call_1", "bash"),
            text_result("done"),
        ]),
        requests: requests.clone(),
    };
    let tool_calls = Arc::new(AtomicU32::new(0));
    let tools = CountingTools {
        calls: tool_calls.clone(),
    };
    let sleeper = PausedSleeper;
    let runner = RecordingHookRunner {
        exit_code: 0,
        stdout: stdout.into(),
        stderr: String::new(),
        payloads: Arc::new(TokioMutex::new(Vec::new())),
    };
    let hooks: Hooks = serde_json::from_str(hooks).expect("hooks parse");
    let seams = TurnCapabilities {
        hooks: Some((&hooks, &runner)),
        ..TurnCapabilities::none()
    };
    let engine = Engine::assemble(&provider, &tools, EngineConfig::default(), &sleeper, seams);
    let mut messages = vec![
        CompletionMessage::system("sys"),
        CompletionMessage::user("hi"),
    ];
    let mut budget = BudgetGuard::new(BudgetMode::Off, None, None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    let outcome = engine.run_turn(&mut messages, &mut budget, &tx).await;
    assert!(
        matches!(outcome, TurnOutcome::Completed { .. }),
        "{outcome:?}"
    );
    let requests = requests.lock().await.clone();
    Watched {
        events: drain_events(&mut rx),
        requests,
        messages,
        ran: tool_calls.load(Ordering::SeqCst),
    }
}

/// The event name of each `HookMessage`, in order, after checking each
/// carries [`LINE`].
fn shown(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::HookMessage { event, message } => {
                assert_eq!(message, LINE);
                Some(event.as_str())
            }
            _ => None,
        })
        .collect()
}

/// The witness. `PreToolUse`, `PostToolUse` and `Stop` each answer with a
/// line. Each line reaches the event stream once, in the order the hooks
/// ran. Neither model request holds it, and neither does the transcript the
/// next turn is built from.
#[tokio::test(start_paused = true)]
async fn an_in_turn_hooks_line_reaches_the_event_stream_and_never_the_model() {
    let hooks = r#"{
        "PreToolUse": [ { "matcher": "*", "hooks": [{ "command": "say" }] } ],
        "PostToolUse": [ { "matcher": "*", "hooks": [{ "command": "say" }] } ],
        "Stop": [ { "hooks": [{ "command": "say" }] } ]
    }"#;
    let stdout = serde_json::json!({ "systemMessage": LINE }).to_string();

    let Watched {
        events,
        requests,
        messages,
        ran,
    } = run_watched(hooks, &stdout).await;

    assert_eq!(ran, 1, "a line alone allows the call");
    assert_eq!(shown(&events), ["PreToolUse", "PostToolUse", "Stop"]);
    assert_eq!(requests.len(), 2, "one request per step");
    for request in &requests {
        assert!(
            !request.contains(LINE),
            "the line reached the model: {request}"
        );
        assert!(!request.contains("systemMessage"), "{request}");
    }
    assert!(!format!("{messages:?}").contains(LINE), "{messages:?}");
}

/// A refusal's line is shown too. The model reads the refusal's reason in
/// the tool result, and never the line.
#[tokio::test(start_paused = true)]
async fn a_refusals_line_is_shown_and_the_model_reads_only_the_reason() {
    let hooks = r#"{ "PreToolUse": [ { "matcher": "*", "hooks": [{ "command": "gate" }] } ] }"#;
    let stdout = serde_json::json!({
        "action": "deny",
        "reason": "Pick a workspace first.",
        "systemMessage": LINE,
    })
    .to_string();

    let Watched {
        events,
        requests,
        messages,
        ran,
    } = run_watched(hooks, &stdout).await;

    assert_eq!(ran, 0, "the refusal holds the call back");
    assert_eq!(shown(&events), ["PreToolUse"]);
    let after = requests.last().expect("the model was asked again");
    assert!(after.contains("Pick a workspace first."), "{after}");
    assert!(!after.contains(LINE), "the line reached the model: {after}");
    assert!(!format!("{messages:?}").contains(LINE), "{messages:?}");
}
