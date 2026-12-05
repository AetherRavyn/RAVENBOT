//! Deterministic tests for the external CLI agent runtime path.
//!
//! These tests use fake executable scripts (no real opencode/claude/codex/pi).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ravenbot_core::{
    ApprovalMode, ApprovalRequest, Bot, BotEngine, CliAgentConfig, CliAgentKind, Message,
    MessageContent, MessageRole, PermissionRule, PermissionRuleEffect, Run, RunOutcome, RunState,
    Thread,
};
use ravenbot_runtime::{RunApprovalPolicy, Runtime};

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "ravenbot-cli-agent-{name}-{}",
        uuid::Uuid::new_v4()
    ))
}

fn write_fake_cli_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).expect("write fake cli script");
    let mut perms = std::fs::metadata(&path)
        .expect("script metadata")
        .permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).expect("chmod script");
    path
}

async fn seed_db(name: &str) -> (ravenbot_db::Database, Bot, Thread) {
    let db_path = temp_path(name);
    let db = ravenbot_db::Database::new(&db_path).await.expect("temp db");

    let mut bot = Bot::new(name, "cli test bot");
    bot.engine = BotEngine::Cli;
    ravenbot_db::queries::BotQueries::insert(db.pool(), &bot)
        .await
        .expect("insert bot");

    let thread = Thread::new(bot.id, format!("{name} thread"));
    ravenbot_db::queries::ThreadQueries::create(db.pool(), &thread)
        .await
        .expect("create thread");

    (db, bot, thread)
}

async fn last_assistant_text(db: &ravenbot_db::Database, thread_id: uuid::Uuid) -> String {
    let messages = ravenbot_db::queries::MessageQueries::list_by_thread(db.pool(), thread_id)
        .await
        .expect("list messages");
    messages
        .iter()
        .rev()
        .find(|message| message.role == MessageRole::Assistant)
        .and_then(|message| match &message.content {
            MessageContent::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn permission_rule(tool: &str, pattern: &str, effect: PermissionRuleEffect) -> PermissionRule {
    PermissionRule {
        tool: tool.to_string(),
        pattern: pattern.to_string(),
        effect,
    }
}

/// Seed a custom-kind CLI bot whose fake script drops a marker file in
/// its working dir (so a test can prove whether the script ever ran),
/// then execute one run. Returns the db, the finished run, the
/// `execute_run` result as an error string, the thread id, and the
/// working dir.
async fn seed_and_run_custom_cli_with_rules(
    name: &str,
    rules: Vec<PermissionRule>,
    user_text: &str,
) -> (
    ravenbot_db::Database,
    Run,
    Result<(), String>,
    uuid::Uuid,
    PathBuf,
) {
    let (db, mut bot, thread) = seed_db(name).await;
    let work_dir = temp_path(&format!("{name}-work"));
    std::fs::create_dir_all(&work_dir).expect("create work dir");

    let script = write_fake_cli_script(
        &work_dir,
        "fake-cli.sh",
        "#!/bin/sh\nprintf 'FAKE_CLI_REPLY:%s\\n' \"$1\"\ntouch cli-ran.marker\n",
    );

    bot.engine = BotEngine::Cli;
    bot.config.permission_rules = rules;
    bot.cli_config = Some(CliAgentConfig {
        kind: CliAgentKind::Custom,
        command: script.display().to_string(),
        args: vec!["{prompt}".to_string()],
        working_dir: Some(work_dir.display().to_string()),
        env: std::collections::BTreeMap::new(),
        timeout_secs: 30,
        // Trusted fixture script (see the success test below).
        trusted_host: true,
    });
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .expect("update bot");

    let user_msg = Message::user(thread.id, user_text);
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &user_msg)
        .await
        .expect("insert user message");

    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .expect("insert run");

    let runtime = Arc::new(Runtime::new(db.clone()));
    let result = runtime
        .execute_run(&mut run)
        .await
        .map_err(|err| err.to_string());
    let thread_id = thread.id;
    (db, run, result, thread_id, work_dir)
}

async fn cli_blocked_audit_count(db: &ravenbot_db::Database, thread_id: uuid::Uuid) -> i64 {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_log WHERE thread_id = ? AND event_kind = 'ToolCall' \
         AND json_extract(event, '$.ToolCall.tool_name') = 'cli_agent' \
         AND json_extract(event, '$.ToolCall.arguments.blocked') = 1",
    )
    .bind(thread_id.to_string())
    .fetch_one(db.pool())
    .await
    .expect("count blocked cli audit rows")
}

#[tokio::test]
async fn cli_custom_script_runs_through_runtime_and_returns_output() {
    let (db, mut bot, thread) = seed_db("custom-ok").await;
    let work_dir = temp_path("custom-ok-work");
    std::fs::create_dir_all(&work_dir).expect("create work dir");

    // Fake CLI: prints a deterministic marker that includes the prompt argument.
    let script = write_fake_cli_script(
        &work_dir,
        "fake-cli.sh",
        "#!/bin/sh\nprintf 'FAKE_CLI_REPLY:%s\\n' \"$1\"\n",
    );

    bot.engine = BotEngine::Cli;
    bot.cli_config = Some(CliAgentConfig {
        kind: CliAgentKind::Custom,
        command: script.display().to_string(),
        args: vec!["{prompt}".to_string()],
        working_dir: Some(work_dir.display().to_string()),
        env: std::collections::BTreeMap::new(),
        timeout_secs: 30,
        // The fake script is a trusted test fixture in a temp dir outside
        // the bot's confined working dirs, so opt into host execution.
        trusted_host: true,
    });
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .expect("update bot");

    let user_msg = Message::user(thread.id, "hello from test");
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &user_msg)
        .await
        .expect("insert user message");

    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .expect("insert run");

    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .execute_run(&mut run)
        .await
        .expect("cli run should succeed");

    assert!(
        matches!(run.outcome, Some(RunOutcome::Success { .. })),
        "expected success outcome, got {:?}",
        run.outcome
    );
    assert!(
        run.tokens_consumed > 0,
        "CLI run should record estimated usage, got {}",
        run.tokens_consumed
    );

    let assistant = last_assistant_text(&db, thread.id).await;
    assert!(
        assistant.contains("FAKE_CLI_REPLY:") && assistant.contains("hello from test"),
        "assistant message should contain script output and prompt, got: {assistant:?}"
    );
}

#[tokio::test]
async fn cli_custom_script_timeout_is_reported() {
    let (db, mut bot, thread) = seed_db("custom-timeout").await;
    let work_dir = temp_path("custom-timeout-work");
    std::fs::create_dir_all(&work_dir).expect("create work dir");

    // Sleeps longer than the clamped minimum runtime timeout (5s).
    let script = write_fake_cli_script(&work_dir, "fake-slow-cli.sh", "#!/bin/sh\nsleep 30\n");

    bot.engine = BotEngine::Cli;
    bot.cli_config = Some(CliAgentConfig {
        kind: CliAgentKind::Custom,
        command: script.display().to_string(),
        args: vec!["{prompt}".to_string()],
        working_dir: Some(work_dir.display().to_string()),
        env: std::collections::BTreeMap::new(),
        timeout_secs: 1, // clamped to minimum (5s) by runtime
        // Trusted fixture script (see first test).
        trusted_host: true,
    });
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .expect("update bot");

    let user_msg = Message::user(thread.id, "trigger timeout");
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &user_msg)
        .await
        .expect("insert user message");

    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .expect("insert run");

    let runtime = Arc::new(Runtime::new(db.clone()));
    let err = runtime
        .execute_run(&mut run)
        .await
        .expect_err("slow cli should time out");

    let msg = err.to_string();
    assert!(
        msg.to_lowercase().contains("timed out"),
        "expected timeout error, got: {msg}"
    );
}

#[tokio::test]
async fn cli_working_dir_outside_confined_root_is_refused_when_not_trusted() {
    let (db, mut bot, thread) = seed_db("custom-confined").await;
    let confined_root = temp_path("custom-confined-root");
    std::fs::create_dir_all(&confined_root).expect("create confined root");
    let outside_dir = temp_path("custom-outside-work");
    std::fs::create_dir_all(&outside_dir).expect("create outside work dir");

    let script = write_fake_cli_script(
        &outside_dir,
        "fake-cli.sh",
        "#!/bin/sh\nprintf 'SHOULD_NOT_RUN\\n'\n",
    );

    bot.engine = BotEngine::Cli;
    bot.config.working_folder = Some(confined_root.display().to_string());
    bot.cli_config = Some(CliAgentConfig {
        kind: CliAgentKind::Custom,
        command: script.display().to_string(),
        args: vec!["{prompt}".to_string()],
        working_dir: Some(outside_dir.display().to_string()),
        env: std::collections::BTreeMap::new(),
        timeout_secs: 30,
        trusted_host: false,
    });
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .expect("update bot");

    let user_msg = Message::user(thread.id, "should be refused");
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &user_msg)
        .await
        .expect("insert user message");

    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .expect("insert run");

    let runtime = Arc::new(Runtime::new(db.clone()));
    let err = runtime
        .execute_run(&mut run)
        .await
        .expect_err("working_dir outside the confined root should be refused");

    let msg = err.to_string();
    assert!(
        msg.contains("outside"),
        "expected confinement error, got: {msg}"
    );
    let assistant = last_assistant_text(&db, thread.id).await;
    assert!(
        !assistant.contains("SHOULD_NOT_RUN"),
        "script must not have run, got: {assistant:?}"
    );
}

#[tokio::test]
async fn cli_pause_during_run_parks_run() {
    let (db, mut bot, thread) = seed_db("custom-pause").await;
    let work_dir = temp_path("custom-pause-work");
    std::fs::create_dir_all(&work_dir).expect("create work dir");

    let script = write_fake_cli_script(&work_dir, "fake-slow-cli.sh", "#!/bin/sh\nsleep 30\n");

    bot.engine = BotEngine::Cli;
    bot.cli_config = Some(CliAgentConfig {
        kind: CliAgentKind::Custom,
        command: script.display().to_string(),
        args: vec!["{prompt}".to_string()],
        working_dir: Some(work_dir.display().to_string()),
        env: std::collections::BTreeMap::new(),
        timeout_secs: 30,
        trusted_host: true,
    });
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .expect("update bot");

    let user_msg = Message::user(thread.id, "trigger pause");
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &user_msg)
        .await
        .expect("insert user message");

    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .expect("insert run");

    let runtime = Arc::new(Runtime::new(db.clone()));
    let run_id = run.id;
    let task_runtime = runtime.clone();
    let task = tokio::spawn(async move {
        let result = task_runtime.execute_run(&mut run).await;
        (result, run)
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    runtime.request_pause(run_id);

    let (result, run) = task.await.expect("run task should finish");
    result.expect("pause should be a resumable Ok exit, not a failure");
    assert_eq!(
        run.state,
        RunState::Paused,
        "paused CLI run should be parked as Paused, got {:?}",
        run.state
    );
}

#[tokio::test]
async fn cli_kill_switch_during_run_fails_run() {
    let (db, mut bot, thread) = seed_db("custom-kill").await;
    let work_dir = temp_path("custom-kill-work");
    std::fs::create_dir_all(&work_dir).expect("create work dir");

    let script = write_fake_cli_script(&work_dir, "fake-slow-cli.sh", "#!/bin/sh\nsleep 30\n");

    bot.engine = BotEngine::Cli;
    bot.cli_config = Some(CliAgentConfig {
        kind: CliAgentKind::Custom,
        command: script.display().to_string(),
        args: vec!["{prompt}".to_string()],
        working_dir: Some(work_dir.display().to_string()),
        env: std::collections::BTreeMap::new(),
        timeout_secs: 30,
        trusted_host: true,
    });
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .expect("update bot");

    let user_msg = Message::user(thread.id, "trigger kill switch");
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &user_msg)
        .await
        .expect("insert user message");

    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .expect("insert run");

    let runtime = Arc::new(Runtime::new(db.clone()));
    let task_runtime = runtime.clone();
    let task = tokio::spawn(async move {
        let result = task_runtime.execute_run(&mut run).await;
        (result, run)
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    runtime.trigger_kill_switch("cli test").await;

    let (result, run) = task.await.expect("run task should finish");
    let err = result.expect_err("kill switch should fail the run");
    assert!(
        err.to_string().contains("Kill switch"),
        "expected kill-switch error, got: {err}"
    );
    assert_eq!(
        run.state,
        RunState::Failed,
        "kill-switched CLI run should be Failed, got {:?}",
        run.state
    );
}

#[tokio::test]
async fn cli_permission_deny_wildcard_blocks_custom_script_before_spawn() {
    let (db, run, result, thread_id, work_dir) = seed_and_run_custom_cli_with_rules(
        "custom-perm-wildcard-deny",
        vec![permission_rule(
            "*",
            "secret-token",
            PermissionRuleEffect::Deny,
        )],
        "please deploy the secret-token now",
    )
    .await;

    let err = result.expect_err("a matching Deny rule should refuse the CLI run");
    assert!(
        err.contains("permission rule denied") && err.contains("secret-token"),
        "error should name the deny rule, got: {err}"
    );
    assert!(
        matches!(
            &run.outcome,
            Some(RunOutcome::Failure { error }) if error.contains("permission rule denied")
        ),
        "denied CLI run should complete as Failure, got {:?}",
        run.outcome
    );
    assert_eq!(run.state, RunState::Failed);
    assert!(
        !work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script must never run when a Deny rule matches"
    );

    let assistant = last_assistant_text(&db, thread_id).await;
    assert!(
        assistant.contains("permission rule denied")
            && assistant.contains("*")
            && assistant.contains("secret-token"),
        "assistant message should explain the deny rule (tool/pattern), got: {assistant:?}"
    );
    assert!(
        !assistant.contains("FAKE_CLI_REPLY"),
        "script output must not appear when blocked, got: {assistant:?}"
    );
    assert_eq!(
        cli_blocked_audit_count(&db, thread_id).await,
        1,
        "the blocked CLI invocation should be audited once (cli_agent, blocked)"
    );
}

#[tokio::test]
async fn cli_permission_deny_nonmatching_pattern_runs_custom_script() {
    let (db, run, result, thread_id, work_dir) = seed_and_run_custom_cli_with_rules(
        "custom-perm-deny-nomatch",
        vec![permission_rule(
            "*",
            "never-matches-this-prompt",
            PermissionRuleEffect::Deny,
        )],
        "hello from test",
    )
    .await;

    result.expect("a non-matching Deny rule should not block the CLI run");
    assert!(
        matches!(run.outcome, Some(RunOutcome::Success { .. })),
        "expected success outcome, got {:?}",
        run.outcome
    );
    assert!(
        work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script should have run when no Deny rule matches"
    );
    let assistant = last_assistant_text(&db, thread_id).await;
    assert!(
        assistant.contains("FAKE_CLI_REPLY:") && assistant.contains("hello from test"),
        "assistant message should contain script output, got: {assistant:?}"
    );
}

#[tokio::test]
async fn cli_permission_deny_by_kind_blocks_custom_script() {
    let (db, run, result, thread_id, work_dir) = seed_and_run_custom_cli_with_rules(
        "custom-perm-kind-deny",
        vec![permission_rule(
            "custom",
            "deploy",
            PermissionRuleEffect::Deny,
        )],
        "deploy the thing",
    )
    .await;

    let err = result.expect_err("a Deny rule for the CLI kind should refuse the run");
    assert!(
        err.contains("permission rule denied") && err.contains("custom"),
        "error should name the kind deny rule, got: {err}"
    );
    assert!(
        matches!(
            &run.outcome,
            Some(RunOutcome::Failure { error }) if error.contains("permission rule denied")
        ),
        "denied CLI run should complete as Failure, got {:?}",
        run.outcome
    );
    assert!(
        !work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script must never run when its kind is denied"
    );
    let assistant = last_assistant_text(&db, thread_id).await;
    assert!(
        assistant.contains("permission rule denied") && assistant.contains("deploy"),
        "assistant message should explain the deny rule, got: {assistant:?}"
    );
    assert!(!assistant.contains("FAKE_CLI_REPLY"));
    assert_eq!(
        cli_blocked_audit_count(&db, thread_id).await,
        1,
        "the blocked CLI invocation should be audited once (cli_agent, blocked)"
    );
}

// ── Ask-rule parking ────────────────────────────────────────────────────
//
// A matching Ask rule parks CLI startup on the native approval machinery:
// the run (spawned as a task) creates a pending `cli_agent` approval row,
// a deciding surface answers it via `ApprovalQueries::decide` (plus the
// `audit_approval_decision` every real surface logs), and the run then
// proceeds or fails. This is the same spawn/poll/decide pattern the
// native approval tests in lib.rs / agent_evals.rs use.

/// Seed (but do not run) a custom-kind CLI bot with permission rules and
/// `ApprovalMode::Full`, so an Ask test proves the rule forces a card
/// even in Full mode. Returns everything a test needs to set a run
/// policy and spawn `execute_run`.
async fn seed_custom_cli_run_for_ask(
    name: &str,
    rules: Vec<PermissionRule>,
    user_text: &str,
) -> (
    ravenbot_db::Database,
    Bot,
    Thread,
    Run,
    Arc<Runtime>,
    PathBuf,
) {
    let (db, mut bot, thread) = seed_db(name).await;
    let work_dir = temp_path(&format!("{name}-work"));
    std::fs::create_dir_all(&work_dir).expect("create work dir");

    let script = write_fake_cli_script(
        &work_dir,
        "fake-cli.sh",
        "#!/bin/sh\nprintf 'FAKE_CLI_REPLY:%s\\n' \"$1\"\ntouch cli-ran.marker\n",
    );

    bot.engine = BotEngine::Cli;
    bot.approval_mode = ApprovalMode::Full;
    bot.config.permission_rules = rules;
    bot.cli_config = Some(CliAgentConfig {
        kind: CliAgentKind::Custom,
        command: script.display().to_string(),
        args: vec!["{prompt}".to_string()],
        working_dir: Some(work_dir.display().to_string()),
        env: std::collections::BTreeMap::new(),
        timeout_secs: 30,
        trusted_host: true,
    });
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .expect("update bot");

    let user_msg = Message::user(thread.id, user_text);
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &user_msg)
        .await
        .expect("insert user message");

    let run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .expect("insert run");

    let runtime = Arc::new(Runtime::new(db.clone()));
    (db, bot, thread, run, runtime, work_dir)
}

type RunTaskResult = (Result<(), ravenbot_runtime::RuntimeError>, Run);

fn spawn_cli_run(runtime: Arc<Runtime>, mut run: Run) -> tokio::task::JoinHandle<RunTaskResult> {
    tokio::spawn(async move {
        let result = runtime.execute_run(&mut run).await;
        (result, run)
    })
}

async fn join_cli_run(handle: tokio::task::JoinHandle<RunTaskResult>) -> RunTaskResult {
    tokio::time::timeout(std::time::Duration::from_secs(20), handle)
        .await
        .expect("cli run task should finish promptly")
        .expect("run task should not panic")
}

/// Poll for the pending `cli_agent` approval a parked Ask run created.
async fn pending_cli_approval(db: &ravenbot_db::Database, run_id: uuid::Uuid) -> ApprovalRequest {
    let id = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let Ok(Some((id,))) = sqlx::query_as::<_, (String,)>(
                "SELECT id FROM approvals WHERE run_id = ? AND tool_name = 'cli_agent' \
                 AND status = 'pending' LIMIT 1",
            )
            .bind(run_id.to_string())
            .fetch_optional(db.pool())
            .await
            {
                return id;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("an Ask rule must park CLI startup on a pending approval");
    let id = uuid::Uuid::parse_str(&id).expect("approval id");
    ravenbot_db::queries::ApprovalQueries::get(db.pool(), id)
        .await
        .expect("get approval")
        .expect("approval row exists")
}

/// Decide a parked approval the way a real surface does: flip the row,
/// then log the ApprovalDecision audit entry.
async fn decide_cli_approval(
    runtime: &Runtime,
    db: &ravenbot_db::Database,
    request: &ApprovalRequest,
    allowed: bool,
) {
    assert!(
        ravenbot_db::queries::ApprovalQueries::decide(
            db.pool(),
            request.id,
            allowed,
            Some("cli ask test decision"),
        )
        .await
        .expect("decide approval"),
        "approval should still have been pending"
    );
    runtime
        .audit_approval_decision(request, allowed, "test", Some("cli ask test decision"))
        .await;
}

async fn cli_approval_rows(
    db: &ravenbot_db::Database,
    run_id: uuid::Uuid,
) -> Vec<(String, String)> {
    sqlx::query_as("SELECT status, COALESCE(note, '') FROM approvals WHERE run_id = ?")
        .bind(run_id.to_string())
        .fetch_all(db.pool())
        .await
        .expect("list approvals for run")
}

async fn cli_approval_decision_audits(
    db: &ravenbot_db::Database,
    run_id: uuid::Uuid,
) -> Vec<String> {
    sqlx::query_as::<_, (String,)>(
        "SELECT event FROM audit_log WHERE run_id = ? AND event_kind = 'ApprovalDecision'",
    )
    .bind(run_id.to_string())
    .fetch_all(db.pool())
    .await
    .expect("list approval decision audits")
    .into_iter()
    .map(|(event,)| event)
    .collect()
}

#[tokio::test]
async fn cli_permission_ask_allow_decision_runs_custom_script() {
    let (db, _bot, thread, run, runtime, work_dir) = seed_custom_cli_run_for_ask(
        "custom-perm-ask-allow",
        vec![permission_rule(
            "cli_agent",
            "deploy",
            PermissionRuleEffect::Ask,
        )],
        "deploy the thing",
    )
    .await;
    let run_id = run.id;

    let handle = spawn_cli_run(runtime.clone(), run);
    let request = pending_cli_approval(&db, run_id).await;

    // The card summarises the startup only: kind/program/cwd, never
    // the prompt text or env.
    assert_eq!(request.tool_name, "cli_agent");
    assert_eq!(request.risk, "high");
    let args_text = request.arguments.to_string();
    assert!(
        args_text.contains("\"kind\":\"custom\""),
        "approval args should carry the kind, got: {args_text}"
    );
    assert!(
        args_text.contains("fake-cli.sh"),
        "approval args should carry the program, got: {args_text}"
    );
    assert!(
        args_text.contains(&work_dir.display().to_string()),
        "approval args should carry the cwd, got: {args_text}"
    );
    assert!(
        !args_text.contains("deploy the thing"),
        "approval args must not contain the prompt text, got: {args_text}"
    );
    assert!(
        !work_dir.join("cli-ran.marker").exists(),
        "the script must not run before the approval decision"
    );

    decide_cli_approval(&runtime, &db, &request, true).await;
    let (result, run) = join_cli_run(handle).await;

    result.expect("an allowed Ask should let the CLI run proceed");
    assert!(
        matches!(run.outcome, Some(RunOutcome::Success { .. })),
        "expected success outcome, got {:?}",
        run.outcome
    );
    assert!(
        work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script should run after approval"
    );
    let assistant = last_assistant_text(&db, thread.id).await;
    assert!(
        assistant.contains("FAKE_CLI_REPLY:") && assistant.contains("deploy the thing"),
        "assistant message should contain script output, got: {assistant:?}"
    );
    let rows = cli_approval_rows(&db, run_id).await;
    assert_eq!(rows.len(), 1, "exactly one approval row, got: {rows:?}");
    assert_eq!(rows[0].0, "allowed");
}

#[tokio::test]
async fn cli_permission_ask_deny_decision_blocks_custom_script() {
    let (db, _bot, thread, run, runtime, work_dir) = seed_custom_cli_run_for_ask(
        "custom-perm-ask-deny",
        vec![permission_rule(
            "cli_agent",
            "deploy",
            PermissionRuleEffect::Ask,
        )],
        "deploy the thing",
    )
    .await;
    let run_id = run.id;

    let handle = spawn_cli_run(runtime.clone(), run);
    let request = pending_cli_approval(&db, run_id).await;
    decide_cli_approval(&runtime, &db, &request, false).await;
    let (result, run) = join_cli_run(handle).await;

    let err = result.expect_err("a denied Ask approval should refuse the CLI run");
    assert!(
        err.to_string().contains("approval denied"),
        "error should explain the approval denial, got: {err}"
    );
    assert!(
        matches!(
            &run.outcome,
            Some(RunOutcome::Failure { error }) if error.contains("approval denied")
        ),
        "denied CLI run should complete as Failure, got {:?}",
        run.outcome
    );
    assert_eq!(run.state, RunState::Failed);
    assert!(
        !work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script must never run when the Ask approval is denied"
    );

    let assistant = last_assistant_text(&db, thread.id).await;
    assert!(
        assistant.contains("approval denied")
            && assistant.contains("cli_agent")
            && assistant.contains("deploy"),
        "assistant message should explain the denied approval (tool/pattern), got: {assistant:?}"
    );
    assert!(
        !assistant.contains("FAKE_CLI_REPLY"),
        "script output must not appear when blocked, got: {assistant:?}"
    );
    assert_eq!(
        cli_blocked_audit_count(&db, thread.id).await,
        1,
        "the blocked CLI invocation should be audited once (cli_agent, blocked)"
    );
    let rows = cli_approval_rows(&db, run_id).await;
    assert_eq!(rows.len(), 1, "exactly one approval row, got: {rows:?}");
    assert_eq!(rows[0].0, "denied");
}

#[tokio::test]
async fn cli_permission_ask_allow_all_policy_auto_allows_and_records_decision() {
    let (db, _bot, thread, mut run, runtime, work_dir) = seed_custom_cli_run_for_ask(
        "custom-perm-ask-allowall",
        vec![permission_rule(
            "cli_agent",
            "deploy",
            PermissionRuleEffect::Ask,
        )],
        "deploy the thing",
    )
    .await;
    let run_id = run.id;
    runtime.set_run_approval_policy(run_id, Some(RunApprovalPolicy::AllowAll));

    runtime
        .execute_run(&mut run)
        .await
        .expect("AllowAll auto-allow should let the CLI run proceed");

    assert!(
        matches!(run.outcome, Some(RunOutcome::Success { .. })),
        "expected success outcome, got {:?}",
        run.outcome
    );
    assert!(
        work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script should run under AllowAll"
    );
    let assistant = last_assistant_text(&db, thread.id).await;
    assert!(assistant.contains("FAKE_CLI_REPLY:"));

    // Auto-allow is recorded, not silent: one row decided allowed with
    // an auto note, and one ApprovalDecision audit entry.
    let rows = cli_approval_rows(&db, run_id).await;
    assert_eq!(rows.len(), 1, "exactly one approval row, got: {rows:?}");
    assert_eq!(rows[0].0, "allowed");
    assert!(
        rows[0].1.contains("auto-allowed"),
        "the auto-allow note should be recorded, got: {:?}",
        rows[0].1
    );
    let audits = cli_approval_decision_audits(&db, run_id).await;
    assert_eq!(
        audits.len(),
        1,
        "one approval decision audit, got: {audits:?}"
    );
    assert!(
        audits[0].contains("\"allowed\":true") && audits[0].contains("\"source\":\"headless\""),
        "auto-allow should audit allowed/headless via the native path, got: {}",
        audits[0]
    );
}

#[tokio::test]
async fn cli_permission_ask_autonomous_policy_auto_allows_and_records_decision() {
    let (db, _bot, _thread, mut run, runtime, work_dir) = seed_custom_cli_run_for_ask(
        "custom-perm-ask-autonomous",
        vec![permission_rule(
            "cli_agent",
            "deploy",
            PermissionRuleEffect::Ask,
        )],
        "deploy the thing",
    )
    .await;
    let run_id = run.id;
    runtime.autonomous_approvals_for_run(run_id, true);

    runtime
        .execute_run(&mut run)
        .await
        .expect("Autonomous auto-allow should let the CLI run proceed");

    assert!(
        matches!(run.outcome, Some(RunOutcome::Success { .. })),
        "expected success outcome, got {:?}",
        run.outcome
    );
    assert!(
        work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script should run under the Autonomous policy"
    );
    let rows = cli_approval_rows(&db, run_id).await;
    assert_eq!(rows.len(), 1, "exactly one approval row, got: {rows:?}");
    assert_eq!(rows[0].0, "allowed");
    assert!(
        rows[0].1.contains("auto-allowed: autonomous office policy"),
        "the autonomous auto-allow note should be recorded, got: {:?}",
        rows[0].1
    );
    let audits = cli_approval_decision_audits(&db, run_id).await;
    assert_eq!(
        audits.len(),
        1,
        "one approval decision audit, got: {audits:?}"
    );
    assert!(
        audits[0].contains("\"allowed\":true") && audits[0].contains("\"source\":\"autonomous\""),
        "autonomous auto-allow should audit allowed/autonomous, got: {}",
        audits[0]
    );
}

#[tokio::test]
async fn cli_permission_ask_nonmatching_pattern_runs_without_approval() {
    let (db, run, result, _thread_id, work_dir) = seed_and_run_custom_cli_with_rules(
        "custom-perm-ask-nomatch",
        vec![permission_rule(
            "*",
            "never-matches-this-prompt",
            PermissionRuleEffect::Ask,
        )],
        "hello from test",
    )
    .await;

    result.expect("a non-matching Ask rule should not gate the CLI run");
    assert!(
        matches!(run.outcome, Some(RunOutcome::Success { .. })),
        "expected success outcome, got {:?}",
        run.outcome
    );
    assert!(
        work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script should have run when no Ask rule matches"
    );
    assert_eq!(
        cli_approval_rows(&db, run.id).await.len(),
        0,
        "no approval row should be created for a non-matching Ask rule"
    );
}

#[tokio::test]
async fn cli_permission_ask_pause_while_parked_parks_run_without_running_script() {
    let (db, _bot, _thread, run, runtime, work_dir) = seed_custom_cli_run_for_ask(
        "custom-perm-ask-pause",
        vec![permission_rule(
            "cli_agent",
            "deploy",
            PermissionRuleEffect::Ask,
        )],
        "deploy the thing",
    )
    .await;
    let run_id = run.id;

    let handle = spawn_cli_run(runtime.clone(), run);
    let _request = pending_cli_approval(&db, run_id).await;
    runtime.request_pause(run_id);
    let (result, run) = join_cli_run(handle).await;

    result.expect("pause while parked should be a resumable Ok exit, not a failure");
    assert_eq!(
        run.state,
        RunState::Paused,
        "paused-while-parked CLI run should be parked as Paused, got {:?}",
        run.state
    );
    assert!(
        !work_dir.join("cli-ran.marker").exists(),
        "the fake CLI script must not run when the run pauses on the approval"
    );
    let rows = cli_approval_rows(&db, run_id).await;
    assert_eq!(rows.len(), 1, "exactly one approval row, got: {rows:?}");
    assert_eq!(
        rows[0].0, "denied",
        "pausing denies the parked row rather than leaving it pending, got: {rows:?}"
    );
    assert_eq!(rows[0].1, "run paused");
}
