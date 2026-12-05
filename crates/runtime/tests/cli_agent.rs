//! Deterministic tests for the external CLI agent runtime path.
//!
//! These tests use fake executable scripts (no real opencode/claude/codex/pi).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ravenbot_core::{
    Bot, BotEngine, CliAgentConfig, CliAgentKind, Message, MessageContent, MessageRole,
    PermissionRule, PermissionRuleEffect, Run, RunOutcome, RunState, Thread,
};
use ravenbot_runtime::Runtime;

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
