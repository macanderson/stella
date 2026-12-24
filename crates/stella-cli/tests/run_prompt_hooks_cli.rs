// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! `stella run` fires its session hooks in Claude Code's order, and a
//! `UserPromptSubmit` hook can add context to the prompt the way a Claude
//! Code hook does.
//!
//! Claude Code, Stella's interactive mode and its deck fire `SessionStart` before the
//! first `UserPromptSubmit`. A recorder that sees a prompt before its session
//! opens has no session to file it under. A hook that answers with
//! `hookSpecificOutput.additionalContext` hands the model text to read beside
//! the prompt. Oxagen's recorder uses that to give the first prompt after a
//! workspace pick the steering of the workspace that was picked.
//!
//! Each test runs the real binary against a `wiremock` model, the way
//! `run_resume_cli.rs` does. The model's saved requests show what it was
//! sent, and the hooks write each payload they get to one log, in order.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod common;
use common::SealsEmbedderBackend;

const PROMPT: &str = "fix the flaky parser test";

/// What the prompt hook hands the model in the context tests.
const STEERING: &str = "Workspace steering: spell the company name Oxagen.";

/// What the session hook prints, which lands in the system prompt.
const SESSION_NOTE: &str = "on-call: the session hook";

/// The header the context message opens with
/// (`agent::engine::PROMPT_HOOK_CONTEXT_HEADER`).
const CONTEXT_HEADER: &str = "Prompt context (from UserPromptSubmit hooks):\n";

/// The header `SessionStart` output is appended under
/// (`agent::engine::SESSION_HOOK_CONTEXT_HEADER`).
const SESSION_HEADER: &str = "\n\nSession context (from SessionStart hooks):\n";

/// One streamed answer, sent in one piece.
fn sse_completion(text: &str) -> String {
    let content = serde_json::to_string(text).expect("text encodes");
    format!(
        "data: {{\"choices\":[{{\"delta\":{{\"content\":{content}}}}}]}}\n\n\
         data: {{\"choices\":[{{\"delta\":{{}}}}],\"usage\":{{\"prompt_tokens\":8,\"completion_tokens\":3}}}}\n\n\
         data: [DONE]\n\n"
    )
}

/// A model that says `text` to every call.
async fn answering(server: &MockServer, text: &str) {
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(sse_completion(text), "text/event-stream"),
        )
        .mount(server)
        .await;
}

/// A trusted workspace whose `SessionStart` and `UserPromptSubmit` hooks
/// each add the payload they get to `events.jsonl`. The session hook then
/// prints [`SESSION_NOTE`]. The prompt hook then prints `prompt_answer`, its
/// answer on stdout, when there is one.
fn seed_workspace(workspace: &Path, prompt_answer: Option<&str>) {
    seed_hooks(workspace, SESSION_NOTE, prompt_answer);
}

/// [`seed_workspace`], with the session hook printing `session_answer`.
fn seed_hooks(workspace: &Path, session_answer: &str, prompt_answer: Option<&str>) {
    std::fs::write(workspace.join("lib.rs"), "pub fn hello() {}\n").expect("source file");
    let log = workspace.join("events.jsonl");
    let record = format!("cat >> '{0}'; echo >> '{0}'", log.display());
    let session_start = format!("{record}; printf '%s\\n' '{session_answer}'");
    let prompt_submit = match prompt_answer {
        Some(answer) => format!("{record}; printf '%s\\n' '{answer}'"),
        None => record,
    };
    let settings = serde_json::json!({
        "hooks": {
            "SessionStart": [{ "hooks": [{ "command": session_start }] }],
            "UserPromptSubmit": [{ "hooks": [{ "command": prompt_submit }] }],
        }
    });
    std::fs::create_dir_all(workspace.join(".stella")).expect(".stella");
    std::fs::write(
        workspace.join(".stella").join("settings.json"),
        settings.to_string(),
    )
    .expect("settings.json");
}

/// Every hook payload, in the order the hooks ran.
fn hook_events(workspace: &Path) -> Vec<Value> {
    std::fs::read_to_string(workspace.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("a payload is JSON"))
        .collect()
}

/// The event name of each payload, in order.
fn event_names(events: &[Value]) -> Vec<&str> {
    events
        .iter()
        .map(|event| event["event"].as_str().unwrap_or_default())
        .collect()
}

/// Run one sealed `stella run` in `workspace` against `base_url`.
fn stella_run(workspace: &Path, data: &Path, base_url: &str, run_args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stella"));
    command
        .without_embedder_backend()
        .args([
            "--model",
            "zai/glm-5.2",
            "--api-key",
            "sk-test-zai",
            "--base-url",
            base_url,
            "--spend-limit",
            "5.0",
            "--foreground",
            "run",
        ])
        .args(run_args)
        .current_dir(workspace)
        .env("STELLA_HOME", data)
        .env("STELLA_DATA_DIR", data)
        .env("STELLA_NO_ENV_FILE", "1")
        .env("STELLA_TRUST_PROJECT", "1")
        .env("STELLA_DISABLE_REFLECTION", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for key in [
        "OPENROUTER_API_KEY",
        "ANTHROPIC_API_KEY",
        "ZAI_API_KEY",
        "OPENAI_API_KEY",
        "XAI_API_KEY",
        "DEEPSEEK_API_KEY",
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "VERTEX_ACCESS_TOKEN",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
        "AWS_REGION",
        "AWS_DEFAULT_REGION",
        "STELLA_OUTPUT_FORMAT",
    ] {
        command.env_remove(key);
    }
    command.output().expect("spawn stella run")
}

/// Run `stella run` on its own thread, so the mock model keeps answering.
async fn run_blocking(workspace: &Path, data: &Path, base_url: &str, args: &[&str]) -> Output {
    let (workspace, data) = (workspace.to_path_buf(), data.to_path_buf());
    let base_url = base_url.to_string();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
    tokio::task::spawn_blocking(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        stella_run(&workspace, &data, &base_url, &args)
    })
    .await
    .expect("the run thread joins")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Each request the model got, oldest first.
async fn requests(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect()
}

/// The `messages` list of one request.
fn messages_of(body: &str) -> Vec<Value> {
    let request: Value = serde_json::from_str(body).expect("a request is JSON");
    request["messages"]
        .as_array()
        .cloned()
        .expect("a request carries messages")
}

/// The session opens before its first prompt is judged: `SessionStart`
/// fires, then `UserPromptSubmit`, both naming the session. Before this,
/// `stella run` judged the prompt first and opened the session after.
#[tokio::test]
async fn a_run_opens_its_session_before_it_judges_the_prompt() {
    let workspace = tempfile::tempdir().expect("workspace");
    let data = tempfile::tempdir().expect("data dir");
    seed_workspace(workspace.path(), None);
    let server = MockServer::start().await;
    answering(&server, "fixed the parser").await;

    let output = run_blocking(workspace.path(), data.path(), &server.uri(), &[PROMPT]).await;

    assert!(output.status.success(), "{}", stderr(&output));
    let events = hook_events(workspace.path());
    assert_eq!(
        event_names(&events),
        ["SessionStart", "UserPromptSubmit"],
        "{events:?}"
    );
    assert_eq!(events[0]["source"], "startup", "{events:?}");
    assert_eq!(events[1]["prompt"], PROMPT, "{events:?}");
    let session = events[0]["session_id"].as_str().expect("a session id");
    assert!(session.starts_with("ses-"), "{events:?}");
    assert_eq!(events[1]["session_id"], session, "{events:?}");
    let named = stderr(&output);
    let line = named
        .lines()
        .find_map(|line| line.strip_prefix("stella: session "))
        .unwrap_or_else(|| panic!("the run named no session: {named}"));
    assert_eq!(
        line.trim(),
        session,
        "the hooks name the session the run named"
    );
}

/// A refused prompt has run the session's two hooks and nothing else: no
/// model call is made, and the refusal's reason is what the run reports.
#[tokio::test]
async fn a_refused_prompt_runs_its_two_hooks_and_nothing_else() {
    let workspace = tempfile::tempdir().expect("workspace");
    let data = tempfile::tempdir().expect("data dir");
    let refusal = r#"{"decision":"block","reason":"Pick a workspace first."}"#;
    seed_workspace(workspace.path(), Some(refusal));
    let server = MockServer::start().await;
    answering(&server, "never sent").await;

    let output = run_blocking(workspace.path(), data.path(), &server.uri(), &[PROMPT]).await;

    assert!(!output.status.success(), "a refused prompt fails the run");
    assert!(
        stderr(&output).contains("Pick a workspace first."),
        "{}",
        stderr(&output)
    );
    let events = hook_events(workspace.path());
    assert_eq!(
        event_names(&events),
        ["SessionStart", "UserPromptSubmit"],
        "{events:?}"
    );
    assert!(requests(&server).await.is_empty(), "no model call was made");
}

/// A prompt hook that adds context, the way a Claude Code hook does, opens
/// the user turn with it: the context under its header, then the prompt as
/// typed. The system prompt does not carry it and still ends with what the
/// session hook printed.
#[tokio::test]
async fn a_prompt_hooks_context_opens_the_user_turn_ahead_of_the_prompt() {
    let workspace = tempfile::tempdir().expect("workspace");
    let data = tempfile::tempdir().expect("data dir");
    let answer = serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit",
            "additionalContext": STEERING,
        }
    })
    .to_string();
    seed_workspace(workspace.path(), Some(&answer));
    let server = MockServer::start().await;
    answering(&server, "fixed the parser").await;

    let output = run_blocking(workspace.path(), data.path(), &server.uri(), &[PROMPT]).await;

    assert!(output.status.success(), "{}", stderr(&output));
    let bodies = requests(&server).await;
    let sent = messages_of(bodies.first().expect("the run called the model"));
    let [.., context, prompt] = sent.as_slice() else {
        panic!("the request carries a turn: {sent:?}");
    };
    assert_eq!(context["role"], "user", "{sent:?}");
    assert_eq!(
        context["content"],
        format!("{CONTEXT_HEADER}{STEERING}"),
        "{sent:?}"
    );
    assert_eq!(prompt["role"], "user", "{sent:?}");
    assert_eq!(prompt["content"], PROMPT, "the prompt is sent as typed");

    let system = sent[0]["content"].as_str().expect("a system prompt");
    assert_eq!(sent[0]["role"], "system", "{sent:?}");
    assert!(
        system.ends_with(&format!("{SESSION_HEADER}{SESSION_NOTE}")),
        "the session hook's output still ends the system prompt: {system}"
    );
    assert!(
        !system.contains(STEERING) && !system.contains(CONTEXT_HEADER),
        "the prompt context stays out of the system prompt: {system}"
    );
    assert_eq!(
        sent.iter()
            .filter(|message| message["content"].to_string().contains(STEERING))
            .count(),
        1,
        "the context is sent once: {sent:?}"
    );
}

/// A prompt hook that prints prose, or JSON with none of these keys, sends
/// the prompt alone, as it always did: no context message joins the turn.
#[tokio::test]
async fn a_prompt_hook_that_adds_nothing_sends_the_prompt_alone() {
    let workspace = tempfile::tempdir().expect("workspace");
    let data = tempfile::tempdir().expect("data dir");
    seed_workspace(workspace.path(), Some(r#"{"continue":true}"#));
    let server = MockServer::start().await;
    answering(&server, "fixed the parser").await;

    let output = run_blocking(workspace.path(), data.path(), &server.uri(), &[PROMPT]).await;

    assert!(output.status.success(), "{}", stderr(&output));
    let bodies = requests(&server).await;
    let sent = messages_of(bodies.first().expect("the run called the model"));
    assert_eq!(
        sent.last().map(|message| &message["content"]),
        Some(&Value::from(PROMPT)),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .all(|message| !message["content"].to_string().contains("Prompt context")),
        "{sent:?}"
    );
}

/// Every hook the run fires names the Stella that ran it, just as Cargo
/// wrote the version. A hook reads that as proof this Stella reads the
/// answers below.
#[tokio::test]
async fn every_hook_the_run_fires_names_its_stella_version() {
    let workspace = tempfile::tempdir().expect("workspace");
    let data = tempfile::tempdir().expect("data dir");
    seed_workspace(workspace.path(), None);
    let server = MockServer::start().await;
    answering(&server, "fixed the parser").await;

    let output = run_blocking(workspace.path(), data.path(), &server.uri(), &[PROMPT]).await;

    assert!(output.status.success(), "{}", stderr(&output));
    let events = hook_events(workspace.path());
    assert_eq!(
        event_names(&events),
        ["SessionStart", "UserPromptSubmit"],
        "{events:?}"
    );
    for event in &events {
        assert_eq!(
            event["stella_version"],
            env!("CARGO_PKG_VERSION"),
            "{event}"
        );
    }
}

/// The line the session hook shows the person.
const SESSION_LINE: &str = "Oxagen: steering for acme/payments loaded";

/// The line the prompt hook shows the person.
const PROMPT_LINE: &str = "Oxagen: this prompt is filed under acme/payments";

/// The line the `Stop` hook shows the person, from inside the turn.
const STOP_LINE: &str = "Oxagen: the run is filed under acme/payments";

/// Add a `Stop` hook that prints `answer` to the hooks [`seed_hooks`] wrote.
fn add_stop_hook(workspace: &Path, answer: &str) {
    let file = workspace.join(".stella").join("settings.json");
    let text = std::fs::read_to_string(&file).expect("settings.json");
    let mut settings: Value = serde_json::from_str(&text).expect("settings are JSON");
    let command = format!("cat > /dev/null; printf '%s\\n' '{answer}'");
    settings["hooks"]["Stop"] = serde_json::json!([{ "hooks": [{ "command": command }] }]);
    std::fs::write(&file, settings.to_string()).expect("settings.json");
}

/// Hooks that answer the way Claude Code reads them send the model their
/// text alone and show the person their lines. Each line is one line on
/// stderr, in the order the hooks ran, the `Stop` hook's from inside the
/// turn. It is not on stdout, where a JSON run prints one document, and the
/// model never sees it.
#[tokio::test]
async fn claude_code_answers_send_their_text_and_show_their_lines_on_stderr() {
    let workspace = tempfile::tempdir().expect("workspace");
    let data = tempfile::tempdir().expect("data dir");
    let session = serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "SessionStart",
            "additionalContext": STEERING,
        },
        "systemMessage": SESSION_LINE,
    })
    .to_string();
    let prompt = serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit",
            "additionalContext": "picked: acme/payments",
        },
        "systemMessage": PROMPT_LINE,
    })
    .to_string();
    seed_hooks(workspace.path(), &session, Some(&prompt));
    let stop = serde_json::json!({ "systemMessage": STOP_LINE }).to_string();
    add_stop_hook(workspace.path(), &stop);
    let server = MockServer::start().await;
    answering(&server, "fixed the parser").await;

    let args = ["--output-format", "json", PROMPT];
    let output = run_blocking(workspace.path(), data.path(), &server.uri(), &args).await;

    assert!(output.status.success(), "{}", stderr(&output));
    let lines = stderr(&output);
    // Written past the test harness's capture, so CI's log shows what a
    // person reads on stderr even when this test passes.
    let sample = format!("--- stella run --output-format json: stderr ---\n{lines}--- end ---\n");
    let _ = std::io::Write::write_all(&mut std::io::stderr(), sample.as_bytes());
    let shown: Vec<&str> = lines
        .lines()
        .filter(|line| line.starts_with("stella: Oxagen:"))
        .collect();
    let expected: Vec<String> = [SESSION_LINE, PROMPT_LINE, STOP_LINE]
        .iter()
        .map(|line| format!("stella: {line}"))
        .collect();
    assert_eq!(shown, expected, "one line each, in hook order: {lines}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let _: Value = serde_json::from_str(&stdout).expect("stdout is one JSON document");
    for line in [SESSION_LINE, PROMPT_LINE, STOP_LINE] {
        assert!(!stdout.contains(line), "{line} is on stdout: {stdout}");
    }

    let bodies = requests(&server).await;
    let sent = messages_of(bodies.first().expect("the run called the model"));
    let system = sent[0]["content"].as_str().expect("a system prompt");
    assert!(
        system.ends_with(&format!("{SESSION_HEADER}{STEERING}")),
        "only the session hook's text joins the system prompt: {system}"
    );
    let everything = serde_json::to_string(&sent).expect("messages encode");
    for hidden in [
        SESSION_LINE,
        PROMPT_LINE,
        STOP_LINE,
        "systemMessage",
        "hookSpecificOutput",
    ] {
        assert!(
            !everything.contains(hidden),
            "{hidden} reached the model: {sent:?}"
        );
    }
}

/// A refusal's line is shown beside its reason, ahead of it, on stderr. It
/// stays off stdout, so a JSON run's report never carries it.
#[tokio::test]
async fn a_refusals_line_is_shown_beside_its_reason() {
    let workspace = tempfile::tempdir().expect("workspace");
    let data = tempfile::tempdir().expect("data dir");
    let refusal = serde_json::json!({
        "action": "deny",
        "reason": "Pick a workspace first.",
        "systemMessage": PROMPT_LINE,
    })
    .to_string();
    seed_workspace(workspace.path(), Some(&refusal));
    let server = MockServer::start().await;
    answering(&server, "never sent").await;

    let args = ["--output-format", "json", PROMPT];
    let output = run_blocking(workspace.path(), data.path(), &server.uri(), &args).await;

    assert!(!output.status.success(), "a refused prompt fails the run");
    let lines = stderr(&output);
    let line = lines
        .find(&format!("stella: {PROMPT_LINE}"))
        .unwrap_or_else(|| panic!("the line is on stderr: {lines}"));
    let reason = lines
        .find("Pick a workspace first.")
        .unwrap_or_else(|| panic!("the reason is on stderr: {lines}"));
    assert!(line < reason, "the line comes ahead of the reason: {lines}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains(PROMPT_LINE), "{stdout}");
    assert!(requests(&server).await.is_empty(), "no model call was made");
}
