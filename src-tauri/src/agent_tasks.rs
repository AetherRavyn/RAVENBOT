//! Host-side agent-task scheduler.
//!
//! The runtime owns the tools and the database owns the transition rules. This
//! module is the only thing that turns a queued task into a real run: it claims
//! under dependencies/resources, creates the run on the task's thread, applies
//! the stored approval policy, and writes the result and event back.
//!
//! The loop is spawned by both the desktop shell and the headless daemon. The
//! database claim/fire rules make a second loop or a duplicate event harmless;
//! the fleet lock still means only one process owns the fleet at a time.

use std::sync::Arc;

use chrono::Utc;
use ravenbot_core::agent_task::{AgentTask, AgentTaskState};
use ravenbot_core::{Run, RunOutcome};
use ravenbot_db::agent_tasks::{AgentTaskQueries, AgentWaitQueries, ClaimBatch, NewAgentTask};
use ravenbot_db::Database;
use ravenbot_runtime::Runtime;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::HostEvents;

/// How many task runs this process will keep in flight. The explicit resource
/// locks remain the real serialization; this is only a cost/CPU cap.
const MAX_CONCURRENT_TASKS: u64 = 4;
/// Deterministic queued-start window for the human-facing Undo action.
pub(crate) const USER_TASK_START_GRACE_SECS: u64 = 8;

/// The signed-in user behind a task started from the Tasks view.
#[derive(Clone, Copy)]
pub(crate) struct UserTaskActor<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub role: &'a str,
    pub workspace_id: &'a str,
}

fn user_task_fingerprint(
    target_bot_id: uuid::Uuid,
    title: &str,
    instruction: &str,
    expected_result: &str,
    resources: &[String],
    hosted_web_search: bool,
) -> String {
    let request = json!({
        "target_bot_id": target_bot_id,
        "title": title,
        "instruction": instruction,
        "expected_result": expected_result,
        "resources": resources,
        "hosted_web_search": hosted_web_search,
    });
    format!("{:x}", Sha256::digest(request.to_string().as_bytes()))
}

fn idempotent_task_response(
    existing: AgentTask,
    actor: UserTaskActor<'_>,
    target_bot_id: uuid::Uuid,
    fingerprint: &str,
) -> Result<AgentTask, String> {
    let same_request = existing.target_bot_id == target_bot_id
        && existing.actor_id.as_deref() == Some(actor.id)
        && existing.actor_workspace_id.as_deref() == Some(actor.workspace_id)
        && existing.request_fingerprint.as_deref() == Some(fingerprint);
    if same_request {
        Ok(existing)
    } else {
        Err("That task id belongs to a different request.".to_string())
    }
}

/// Create a user-started task on the durable ledger.
///
/// The target agent owns the task row (there is no owner run to attach), while
/// the signed-in account/role is copied onto the eventual run so owner-only
/// tools keep the same boundary they have in an interactive chat. Thread,
/// prompt and task row commit atomically. The caller-supplied task id makes an
/// ambiguous IPC retry idempotent instead of creating a second task.
pub(crate) async fn create_user_task(
    db: &Database,
    actor: UserTaskActor<'_>,
    task_id: uuid::Uuid,
    target_bot_id: uuid::Uuid,
    title: &str,
    instruction: &str,
    expected_result: &str,
    resources: &[String],
    hosted_web_search: Option<bool>,
) -> Result<AgentTask, String> {
    let target = ravenbot_db::queries::BotQueries::get(db.pool(), target_bot_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "The target agent no longer exists.".to_string())?;
    let hosted_web_search = hosted_web_search.unwrap_or(target.config.hosted_web_search);
    let title = ravenbot_core::agent_task::validate_task_title(title)?;
    let instruction = ravenbot_core::agent_task::validate_task_instruction(instruction)?;
    let expected_result = ravenbot_core::agent_task::validate_expected_result(expected_result)?;
    let mut resources = ravenbot_core::agent_task::normalize_resources(resources)?;
    let fingerprint = user_task_fingerprint(
        target_bot_id,
        &title,
        &instruction,
        &expected_result,
        &resources,
        hosted_web_search,
    );
    if let Some(existing) = AgentTaskQueries::get(db.pool(), task_id).await? {
        return idempotent_task_response(existing, actor, target_bot_id, &fingerprint);
    }

    let workspace = target
        .config
        .working_folder
        .clone()
        .filter(|folder| !folder.trim().is_empty())
        .unwrap_or_else(|| crate::default_workspace_for_impl(&target.name));
    let workspace_resource =
        ravenbot_core::agent_task::normalize_resource(&format!("workspace:{workspace}"))
            .map_err(|error| format!("The agent workspace cannot be locked: {error}"))?;
    if !resources.contains(&workspace_resource) {
        resources.push(workspace_resource);
        resources.sort();
    }
    if resources.len() > ravenbot_core::agent_task::MAX_TASK_RESOURCES {
        return Err(format!(
            "A task may hold at most {} resources including its automatic workspace lock.",
            ravenbot_core::agent_task::MAX_TASK_RESOURCES
        ));
    }

    let thread = ravenbot_core::Thread::new_task(target.id, format!("Task: {title}"));
    let prompt = ravenbot_core::agent_task::task_prompt(
        task_id,
        actor.name,
        &title,
        &instruction,
        &expected_result,
        &resources,
    );
    let mut message = ravenbot_core::Message::user(thread.id, &prompt);
    message.sender_name = Some(actor.name.to_string());
    let folders = serde_json::to_string(std::slice::from_ref(&workspace))
        .map_err(|error| error.to_string())?;

    let mut transaction = db
        .pool()
        .begin()
        .await
        .map_err(|error| format!("Could not begin task creation: {error}"))?;
    ravenbot_db::queries::ThreadQueries::create_on(&mut transaction, &thread)
        .await
        .map_err(|error| format!("Could not create the task thread: {error}"))?;
    ravenbot_db::queries::MessageQueries::insert_on(&mut transaction, &message)
        .await
        .map_err(|error| format!("Could not write the task prompt: {error}"))?;
    sqlx::query("UPDATE threads SET project_folders = ? WHERE id = ?")
        .bind(folders)
        .bind(thread.id.to_string())
        .execute(&mut *transaction)
        .await
        .map_err(|error| format!("Could not save the task workspace: {error}"))?;
    // Start the grace clock only after the transaction has written its thread
    // and prompt. Database contention before this point must not consume Undo.
    let not_before = Utc::now() + std::time::Duration::from_secs(USER_TASK_START_GRACE_SECS);
    let task = match AgentTaskQueries::create_on(
        &mut transaction,
        NewAgentTask {
            id: task_id,
            owner_bot_id: target.id,
            target_bot_id: target.id,
            owner_thread_id: None,
            owner_run_id: None,
            actor_id: Some(actor.id),
            actor_name: Some(actor.name),
            actor_role: Some(actor.role),
            actor_workspace_id: Some(actor.workspace_id),
            thread_id: Some(thread.id),
            office_id: None,
            title: &title,
            instruction: &instruction,
            expected_result: &expected_result,
            resources: &resources,
            depends_on: &[],
            workspace: Some(&workspace),
            depth: 0,
            auto_allow: false,
            approval_policy: Some("review"),
            hosted_web_search: Some(hosted_web_search),
            request_fingerprint: Some(&fingerprint),
            not_before: Some(not_before),
        },
    )
    .await
    {
        Ok(task) => task,
        Err(error) if error.contains("UNIQUE constraint failed: agent_tasks.id") => {
            // Another retry won after our existence check. Roll back our
            // thread/prompt and return the winning row when it is the same
            // request, so concurrent retries are response-idempotent too.
            transaction.rollback().await.map_err(|rollback| {
                format!("Could not roll back duplicate task creation: {rollback}")
            })?;
            let existing = AgentTaskQueries::get(db.pool(), task_id)
                .await?
                .ok_or_else(|| "The competing task could not be read back.".to_string())?;
            return idempotent_task_response(existing, actor, target_bot_id, &fingerprint);
        }
        Err(error) => return Err(error),
    };
    transaction
        .commit()
        .await
        .map_err(|error| format!("Could not commit task creation: {error}"))?;
    Ok(task)
}

/// The background heartbeat. It fires due timers, expires overdue waits, and
/// claims ready tasks until the concurrency cap is reached.
pub(crate) async fn run_loop(db: Database, runtime: Arc<Runtime>, events: HostEvents) {
    // A process that starts with rows left `starting`/`running` is looking at
    // its own previous lifetime. Reconcile before claiming anything new; the
    // startup reconciliation normally does this, but tests and alternate hosts
    // can start the loop directly.
    match AgentTaskQueries::recover_interrupted(
        db.pool(),
        "app quit while the task was running",
        Utc::now(),
    )
    .await
    {
        Ok(tasks) => {
            for task in tasks {
                fire_task(&db, &task).await;
                emit_changed(&events, &task);
            }
        }
        Err(error) => tracing::warn!(%error, "Could not recover interrupted agent tasks"),
    }
    let _ = AgentWaitQueries::recover_interrupted(db.pool(), "app quit while waiting").await;

    loop {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if runtime.is_paused().await {
            continue;
        }
        let now = Utc::now();
        let _ = AgentWaitQueries::fire_timers(db.pool(), now).await;
        let _ = AgentWaitQueries::expire_overdue(db.pool(), now).await;
        if runtime.kill_switch().is_triggered().await {
            continue;
        }
        let active = AgentTaskQueries::active_count(db.pool()).await.unwrap_or(0);
        if active >= MAX_CONCURRENT_TASKS {
            continue;
        }
        for _ in active..MAX_CONCURRENT_TASKS {
            match AgentTaskQueries::claim_next(db.pool(), Utc::now()).await {
                Ok(ClaimBatch { claimed, failed }) => {
                    for task in failed {
                        fire_task(&db, &task).await;
                        emit_changed(&events, &task);
                    }
                    let Some(task) = claimed else {
                        break;
                    };
                    let db = db.clone();
                    let runtime = runtime.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        execute_claimed_task(db, runtime, events, task).await;
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, "Could not claim a background task");
                    break;
                }
            }
        }
    }
}

/// Run one claimed task and finalize it. A failure before the run exists is
/// written back as a failed task, never as a silent no-op.
pub(crate) async fn execute_claimed_task(
    db: Database,
    runtime: Arc<Runtime>,
    events: HostEvents,
    task: AgentTask,
) {
    if let Err(error) = run_claimed_task(&db, &runtime, &events, &task).await {
        let reason = format!("The task could not start: {error}");
        match AgentTaskQueries::finish(
            db.pool(),
            task.id,
            AgentTaskState::Failed,
            None,
            Some(&reason),
            Utc::now(),
        )
        .await
        {
            Ok(Some(finished)) => {
                fire_task(&db, &finished).await;
                emit_changed(&events, &finished);
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "Could not record a task start failure"),
        }
    }
}

async fn run_claimed_task(
    db: &Database,
    runtime: &Arc<Runtime>,
    events: &HostEvents,
    task: &AgentTask,
) -> Result<(), String> {
    let target = ravenbot_db::queries::BotQueries::get(db.pool(), task.target_bot_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "The target agent no longer exists.".to_string())?;
    let Some(thread_id) = task.thread_id else {
        return Err("The task has no thread.".to_string());
    };
    let thread = ravenbot_db::queries::ThreadQueries::get(db.pool(), thread_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "The task thread no longer exists.".to_string())?;

    let mut run = Run::new(target.id, thread.id);
    run.hosted_web_search = task.hosted_web_search;
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .map_err(|error| error.to_string())?;
    if let Some(role) = task.actor_role.as_deref() {
        if let Err(error) = ravenbot_db::queries::RunQueries::set_actor(
            db.pool(),
            run.id,
            task.actor_id.as_deref().unwrap_or("task"),
            task.actor_name.as_deref().unwrap_or("task"),
            role,
            task.actor_workspace_id.as_deref().unwrap_or("workspace"),
        )
        .await
        {
            let reason = format!("Could not bind the task actor: {error}");
            run.complete(RunOutcome::Failure {
                error: reason.clone(),
            });
            let _ = ravenbot_db::queries::RunQueries::update(db.pool(), &run).await;
            return Err(reason);
        }
    }
    let running =
        match AgentTaskQueries::mark_running(db.pool(), task.id, thread.id, run.id, Utc::now())
            .await
        {
            Ok(Some(task)) => task,
            Ok(None) => {
                // The owner closed the task between the claim and the run. Keep the
                // run row honest rather than leaving it in planning forever.
                run.complete(RunOutcome::Cancelled {
                    reason: Some("task closed while starting".to_string()),
                });
                let _ = ravenbot_db::queries::RunQueries::update(db.pool(), &run).await;
                return Ok(());
            }
            Err(error) => {
                let reason = format!("Could not mark the task running: {error}");
                run.complete(RunOutcome::Failure {
                    error: reason.clone(),
                });
                let _ = ravenbot_db::queries::RunQueries::update(db.pool(), &run).await;
                return Err(reason);
            }
        };

    fire_task(db, &running).await;
    emit_changed(events, &running);

    runtime.set_thread_emitter(thread.id, events.stream_emitter());
    runtime.set_delegation_depth(run.id, task.depth);
    if task.auto_allow {
        runtime.allow_approvals_for_run(run.id, true);
    } else if let Some(policy) = task.approval_policy.as_deref() {
        match policy {
            "allow_all" => runtime.allow_approvals_for_run(run.id, true),
            "review" => runtime.review_approvals_for_run(run.id, true),
            "autonomous" => runtime.autonomous_approvals_for_run(run.id, true),
            _ => {}
        }
    }

    let result = runtime.execute_run(&mut run).await;
    runtime.set_run_approval_policy(run.id, None);
    runtime.clear_delegation_depth(run.id);
    runtime.set_thread_emitter(thread.id, None);

    let (state, result_text, error_text) = match (&run.outcome, result) {
        (Some(RunOutcome::Success { result }), _) => {
            (AgentTaskState::Completed, Some(result.clone()), None)
        }
        (Some(RunOutcome::PartialSuccess { result, errors }), _) => {
            let mut text = result.clone();
            if !errors.is_empty() {
                text.push_str("\n\nWarnings:\n");
                for error in errors.iter().take(8) {
                    text.push_str("- ");
                    text.push_str(error);
                    text.push('\n');
                }
            }
            (AgentTaskState::Completed, Some(text), None)
        }
        (Some(RunOutcome::Failure { error }), _) => {
            (AgentTaskState::Failed, None, Some(error.clone()))
        }
        (Some(RunOutcome::Cancelled { reason }), _) => (
            AgentTaskState::Cancelled,
            None,
            reason
                .clone()
                .or_else(|| Some("task run cancelled".to_string())),
        ),
        (None, Err(error)) => (AgentTaskState::Failed, None, Some(error.to_string())),
        (None, Ok(())) => (
            AgentTaskState::Failed,
            None,
            Some("the task run ended without an outcome".to_string()),
        ),
    };
    let result_text = result_text.map(|text| clip(&text, 8_000));
    let error_text = error_text.map(|text| clip(&text, 4_000));
    let finished = AgentTaskQueries::finish(
        db.pool(),
        task.id,
        state,
        result_text.as_deref(),
        error_text.as_deref(),
        Utc::now(),
    )
    .await
    .map_err(|error| error.to_string())?;
    if let Some(finished) = finished {
        fire_task(db, &finished).await;
        emit_changed(events, &finished);
    }
    Ok(())
}

async fn fire_task(db: &Database, task: &AgentTask) {
    let payload = task.event_payload("state", None);
    if let Err(error) =
        AgentWaitQueries::fire_matching(db.pool(), task.owner_bot_id, "task", &payload, Utc::now())
            .await
    {
        tracing::warn!(%error, task_id = %task.id, "Could not fire task waits");
    }
}

/// Publish a human cancellation to waiting agents and every open Tasks view.
pub(crate) async fn emit_closed(db: &Database, events: &HostEvents, task: &AgentTask) {
    let payload = task.event_payload("closed", None);
    if let Err(error) =
        AgentWaitQueries::fire_matching(db.pool(), task.owner_bot_id, "task", &payload, Utc::now())
            .await
    {
        tracing::warn!(%error, task_id = %task.id, "Could not fire task waits");
    }
    emit_changed(events, task);
}

pub(crate) fn emit_changed(events: &HostEvents, task: &AgentTask) {
    events.emit(
        "agent-task-changed",
        json!({
            "task_id": task.id,
            "thread_id": task.thread_id,
            "owner_bot_id": task.owner_bot_id,
            "target_bot_id": task.target_bot_id,
            "title": task.title,
            "state": task.state.as_str(),
            "result": task.result,
            "error": task.error,
        }),
    );
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str("… [truncated]");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use ravenbot_core::agent_task::{AgentTaskState, AgentWaitState};
    use ravenbot_core::{Bot, Message, Run, Thread};
    use ravenbot_db::agent_tasks::{AgentTaskQueries, AgentWaitQueries, NewAgentWait};
    use ravenbot_db::Database;
    use ravenbot_models::{
        DeltaCallback, Message as ModelMessage, ModelProviderTrait, ModelResponse, StreamChunk,
        ToolDefinition, Usage,
    };
    use serde_json::json;
    use uuid::Uuid;

    struct FixedProvider;

    #[async_trait::async_trait]
    impl ModelProviderTrait for FixedProvider {
        fn provider_type(&self) -> ravenbot_core::ModelProvider {
            ravenbot_core::ModelProvider::OpenRouter
        }
        fn with_model(self: Box<Self>, _model: String) -> Box<dyn ModelProviderTrait> {
            self
        }
        async fn complete(
            &self,
            _messages: &[ModelMessage],
            _tools: &[ToolDefinition],
            _temperature: f32,
            _max_tokens: u32,
        ) -> Result<ModelResponse, ravenbot_models::ModelError> {
            Ok(response())
        }
        async fn complete_stream(
            &self,
            _messages: &[ModelMessage],
            _tools: &[ToolDefinition],
            _temperature: f32,
            _max_tokens: u32,
            on_delta: DeltaCallback,
            _reasoning: bool,
        ) -> Result<ModelResponse, ravenbot_models::ModelError> {
            let response = response();
            if let Some(text) = response.content.as_deref() {
                on_delta(StreamChunk::Text(text));
            }
            Ok(response)
        }
        async fn health_check(&self) -> Result<bool, ravenbot_models::ModelError> {
            Ok(true)
        }
    }

    fn response() -> ModelResponse {
        ModelResponse {
            content: Some("The task finished with a concrete result.".to_string()),
            tool_calls: Vec::new(),
            usage: Usage {
                input_tokens: 5,
                output_tokens: 5,

                hosted_search_requests: 0,
                hosted_search_cost: None,
            },
            reasoning: None,
            sources: Vec::new(),
            citation_anchors: Vec::new(),
        }
    }

    async fn temp_db() -> (Database, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("ravenbot-task-{}.db", Uuid::new_v4()));
        let db = Database::new(&path).await.expect("temp db");
        (db, path)
    }

    #[tokio::test]
    async fn user_started_task_survives_reopen_and_immediate_soft_undo() {
        let (db, path) = temp_db().await;
        let mut target = Bot::new("Target", "runs tasks");
        target.config.hosted_web_search = false;
        ravenbot_db::queries::BotQueries::insert(db.pool(), &target)
            .await
            .unwrap();
        let actor = UserTaskActor {
            id: "operator-1",
            name: "Operator",
            role: "operator",
            workspace_id: "workspace-1",
        };
        let task_id = Uuid::new_v4();
        let task = create_user_task(
            &db,
            actor,
            task_id,
            target.id,
            "Review the migration",
            "Read the migration and report rollback risks.",
            "A verdict with exact failing statements.",
            &[],
            Some(true),
        )
        .await
        .unwrap();
        assert_eq!(task.owner_bot_id, target.id);
        assert_eq!(task.hosted_web_search, Some(true));
        assert_eq!(task.target_bot_id, target.id);
        assert_eq!(task.state, AgentTaskState::Queued);
        assert_eq!(task.actor_role.as_deref(), Some("operator"));
        assert_eq!(task.approval_policy.as_deref(), Some("review"));
        assert!(!task.auto_allow);
        assert!(task
            .resources
            .iter()
            .any(|resource| resource.starts_with("workspace:")));
        assert!(AgentTaskQueries::claim_next(db.pool(), Utc::now())
            .await
            .expect("early claim")
            .claimed
            .is_none());

        drop(db);
        let db = Database::new(&path).await.expect("reopen");
        let loaded = AgentTaskQueries::get(db.pool(), task_id)
            .await
            .expect("read")
            .expect("task");
        assert_eq!(loaded.thread_id, task.thread_id);
        let thread = ravenbot_db::queries::ThreadQueries::get(db.pool(), task.thread_id.unwrap())
            .await
            .expect("thread")
            .expect("thread row");
        assert_eq!(thread.bot_id, target.id);
        let messages = ravenbot_db::queries::MessageQueries::list_by_thread(db.pool(), thread.id)
            .await
            .expect("messages");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender_name.as_deref(), Some("Operator"));

        // An ambiguous IPC retry returns the original task instead of creating
        // a second thread/prompt/ledger row.
        let retry = create_user_task(
            &db,
            actor,
            task_id,
            target.id,
            "Review the migration",
            "Read the migration and report rollback risks.",
            "A verdict with exact failing statements.",
            &[],
            Some(true),
        )
        .await
        .expect("idempotent retry");
        assert_eq!(retry.id, task.id);
        assert_eq!(retry.thread_id, task.thread_id);
        let mismatch = create_user_task(
            &db,
            UserTaskActor {
                id: "operator-2",
                name: "Other operator",
                role: "operator",
                workspace_id: "workspace-1",
            },
            task_id,
            target.id,
            "Review the migration",
            "Read the migration and report rollback risks.",
            "A verdict with exact failing statements.",
            &[],
            None,
        )
        .await
        .expect_err("an idempotency key cannot be reused by another actor");
        assert!(mismatch.contains("different request"), "{mismatch}");
        let edited = create_user_task(
            &db,
            actor,
            task_id,
            target.id,
            "Edited retry",
            "Read the migration and report rollback risks.",
            "A verdict with exact failing statements.",
            &[],
            Some(false),
        )
        .await
        .expect_err("editing a draft must conflict with its idempotency key");
        assert!(edited.contains("different request"), "{edited}");
        let (task_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM agent_tasks")
            .fetch_one(db.pool())
            .await
            .expect("task count");
        let (thread_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM threads")
            .fetch_one(db.pool())
            .await
            .expect("thread count");
        assert_eq!((task_count, thread_count), (1, 1));

        let cancelled = AgentTaskQueries::cancel_queued_by_actor(
            db.pool(),
            task.id,
            "operator-1",
            "workspace-1",
            "start undone from the Tasks view",
            Utc::now(),
        )
        .await
        .expect("undo")
        .expect("cancelled task");
        assert_eq!(cancelled.state, AgentTaskState::Cancelled);
        assert!(AgentTaskQueries::claim_next(
            db.pool(),
            Utc::now() + chrono::Duration::seconds(60),
        )
        .await
        .expect("claim after undo")
        .claimed
        .is_none());
        let (run_count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM runs")
            .fetch_one(db.pool())
            .await
            .expect("run count");
        assert_eq!(run_count, 0);

        drop(db);
        let db = Database::new(&path).await.expect("reopen after undo");
        let stored = AgentTaskQueries::get(db.pool(), task.id)
            .await
            .expect("read")
            .expect("task");
        assert_eq!(stored.state, AgentTaskState::Cancelled);
        assert_eq!(
            stored.error.as_deref(),
            Some("start undone from the Tasks view")
        );
        assert!(
            ravenbot_db::queries::ThreadQueries::get(db.pool(), thread.id)
                .await
                .expect("thread")
                .is_some()
        );
    }

    #[tokio::test]
    async fn concurrent_idempotent_retries_return_one_identical_task() {
        let (db, _path) = temp_db().await;
        let target = Bot::new("Target", "runs tasks");
        ravenbot_db::queries::BotQueries::insert(db.pool(), &target)
            .await
            .unwrap();
        let task_id = Uuid::new_v4();
        let barrier = Arc::new(tokio::sync::Barrier::new(8));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let db = db.clone();
            let barrier = barrier.clone();
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                create_user_task(
                    &db,
                    UserTaskActor {
                        id: "operator-1",
                        name: "Operator",
                        role: "operator",
                        workspace_id: "workspace-1",
                    },
                    task_id,
                    target.id,
                    "Concurrent retry",
                    "Do the work once.",
                    "One result.",
                    &[],
                    None,
                )
                .await
            }));
        }
        let mut returned = Vec::new();
        for handle in handles {
            returned.push(handle.await.expect("join").expect("create"));
        }
        for task in &returned {
            assert_eq!(task.id, task_id);
            assert_eq!(task.thread_id, returned[0].thread_id);
        }
        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM agent_tasks")
            .fetch_one(db.pool())
            .await
            .expect("task count");
        assert_eq!(count.0, 1);
        let threads: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM threads")
            .fetch_one(db.pool())
            .await
            .expect("thread count");
        assert_eq!(threads.0, 1);
    }

    #[tokio::test]
    async fn failed_task_insert_rolls_back_thread_and_prompt() {
        let (db, _path) = temp_db().await;
        let target = Bot::new("Target", "runs tasks");
        ravenbot_db::queries::BotQueries::insert(db.pool(), &target)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TRIGGER fail_task_insert BEFORE INSERT ON agent_tasks \
             BEGIN SELECT RAISE(ABORT, 'forced task insert failure'); END",
        )
        .execute(db.pool())
        .await
        .expect("trigger");

        let error = create_user_task(
            &db,
            UserTaskActor {
                id: "operator-1",
                name: "Operator",
                role: "operator",
                workspace_id: "workspace-1",
            },
            Uuid::new_v4(),
            target.id,
            "Atomic task",
            "Do the work.",
            "A result.",
            &[],
            None,
        )
        .await
        .expect_err("insert must fail");
        assert!(error.contains("forced task insert failure"), "{error}");
        for table in ["agent_tasks", "threads", "messages"] {
            let count: (i64,) =
                sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                    .fetch_one(db.pool())
                    .await
                    .expect("count");
            assert_eq!(count.0, 0, "{table} contains an orphan");
        }
    }

    #[tokio::test]
    async fn resource_cap_includes_the_implicit_workspace_lock() {
        let (db, _path) = temp_db().await;
        let target = Bot::new("Target", "runs tasks");
        ravenbot_db::queries::BotQueries::insert(db.pool(), &target)
            .await
            .unwrap();
        let actor = UserTaskActor {
            id: "operator-1",
            name: "Operator",
            role: "operator",
            workspace_id: "workspace-1",
        };
        let mut resources = vec!["browser".to_string()];
        resources.extend((0..15).map(|index| format!("workspace:/tmp/task-resource-{index}")));
        let error = create_user_task(
            &db,
            actor,
            Uuid::new_v4(),
            target.id,
            "Too many locks",
            "Do the work.",
            "",
            &resources,
            None,
        )
        .await
        .expect_err("17 total resources must fail before writing");
        assert!(
            error.contains("including its automatic workspace lock"),
            "{error}"
        );
        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM threads")
            .fetch_one(db.pool())
            .await
            .expect("thread count");
        assert_eq!(count.0, 0);

        let workspace = ravenbot_core::agent_task::normalize_resource(&format!(
            "workspace:{}",
            crate::default_workspace_for_impl(&target.name)
        ))
        .expect("workspace lock");
        resources.pop();
        resources.push(workspace);
        let task = create_user_task(
            &db,
            actor,
            Uuid::new_v4(),
            target.id,
            "Exactly sixteen locks",
            "Do the work.",
            "",
            &resources,
            None,
        )
        .await
        .expect("16 total resources are valid");
        assert_eq!(task.resources.len(), 16);
    }

    async fn seed_queued_task(db: &Database) -> (AgentTask, Uuid, Uuid, Thread) {
        let owner = Bot::new("Owner", "starts tasks");
        let target = Bot::new("Target", "runs tasks");
        ravenbot_db::queries::BotQueries::insert(db.pool(), &owner)
            .await
            .unwrap();
        ravenbot_db::queries::BotQueries::insert(db.pool(), &target)
            .await
            .unwrap();
        let thread = Thread::new_task(target.id, "Task: check the build");
        ravenbot_db::queries::ThreadQueries::create(db.pool(), &thread)
            .await
            .unwrap();
        let message = Message::user(thread.id, "Do the task.");
        ravenbot_db::queries::MessageQueries::insert(db.pool(), &message)
            .await
            .unwrap();
        let task = AgentTaskQueries::create(
            db.pool(),
            NewAgentTask {
                id: Uuid::new_v4(),
                owner_bot_id: owner.id,
                target_bot_id: target.id,
                owner_thread_id: None,
                owner_run_id: None,
                actor_id: Some("operator-1"),
                actor_name: Some("Operator"),
                actor_role: Some("operator"),
                actor_workspace_id: Some("workspace-1"),
                thread_id: Some(thread.id),
                office_id: None,
                title: "Check the build",
                instruction: "Do the task.",
                expected_result: "A result.",
                resources: &[],
                depends_on: &[],
                workspace: None,
                depth: 1,
                auto_allow: true,
                approval_policy: Some("allow_all"),
                hosted_web_search: None,
                request_fingerprint: None,
                not_before: None,
            },
        )
        .await
        .expect("task");
        (task, owner.id, target.id, thread)
    }

    #[tokio::test]
    async fn a_claimed_task_runs_to_completion_and_fires_its_wait() {
        let (db, path) = temp_db().await;
        let runtime = Arc::new(Runtime::new(db.clone()));
        runtime
            .set_provider_override(Some(Arc::new(FixedProvider) as Arc<dyn ModelProviderTrait>))
            .await;
        let (task, owner_id, _target_id, _thread) = seed_queued_task(&db).await;
        let wait = AgentWaitQueries::create(
            db.pool(),
            NewAgentWait {
                bot_id: owner_id,
                run_id: Uuid::new_v4(),
                thread_id: Uuid::new_v4(),
                event_kind: "task",
                filter: json!({"task_id": task.id.to_string()}),
                deadline: Utc::now() + chrono::Duration::seconds(30),
            },
        )
        .await
        .expect("wait");
        let claimed = AgentTaskQueries::claim_next(db.pool(), Utc::now())
            .await
            .unwrap()
            .claimed
            .expect("claimed");
        execute_claimed_task(db.clone(), runtime.clone(), HostEvents::Headless, claimed).await;

        let stored = AgentTaskQueries::get(db.pool(), task.id)
            .await
            .unwrap()
            .expect("task");
        assert_eq!(stored.state, AgentTaskState::Completed, "{stored:?}");
        assert!(
            stored
                .result
                .as_deref()
                .is_some_and(|result| !result.is_empty()),
            "{stored:?}"
        );
        assert!(stored.run_id.is_some());
        let run = ravenbot_db::queries::RunQueries::get(db.pool(), stored.run_id.unwrap())
            .await
            .unwrap()
            .expect("run");
        assert_eq!(run.state, ravenbot_core::RunState::Completed);
        let actor = ravenbot_db::queries::RunQueries::actor_for(db.pool(), run.id)
            .await
            .unwrap()
            .expect("task run actor");
        assert_eq!(actor.role, "operator");
        assert_eq!(actor.workspace_id, "workspace-1");
        let fired = AgentWaitQueries::get(db.pool(), wait.id)
            .await
            .unwrap()
            .expect("wait");
        assert_eq!(fired.state, AgentWaitState::Fired);
        assert_eq!(fired.payload.as_ref().unwrap()["state"], "completed");

        drop(runtime);
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[tokio::test]
    async fn actor_write_failure_prevents_task_execution_and_closes_the_run() {
        let (db, _path) = temp_db().await;
        let (task, _owner, _target, _thread) = seed_queued_task(&db).await;
        let claimed = AgentTaskQueries::claim_next(db.pool(), Utc::now())
            .await
            .expect("claim")
            .claimed
            .expect("claimed task");
        sqlx::query(
            "CREATE TRIGGER fail_task_actor BEFORE INSERT ON run_actors \
             BEGIN SELECT RAISE(ABORT, 'forced actor failure'); END",
        )
        .execute(db.pool())
        .await
        .expect("trigger");
        let runtime = Arc::new(Runtime::new(db.clone()));

        execute_claimed_task(db.clone(), runtime, HostEvents::Headless, claimed).await;

        let stored = AgentTaskQueries::get(db.pool(), task.id)
            .await
            .expect("read")
            .expect("task");
        assert_eq!(stored.state, AgentTaskState::Failed);
        assert!(
            stored
                .error
                .as_deref()
                .is_some_and(|error| error.contains("bind the task actor")),
            "{stored:?}"
        );
        let run_id: (String,) = sqlx::query_as("SELECT id FROM runs WHERE thread_id = ?")
            .bind(task.thread_id.unwrap().to_string())
            .fetch_one(db.pool())
            .await
            .expect("run id");
        let run = ravenbot_db::queries::RunQueries::get(
            db.pool(),
            uuid::Uuid::parse_str(&run_id.0).expect("run uuid"),
        )
        .await
        .expect("read run")
        .expect("run");
        assert_eq!(run.state, ravenbot_core::RunState::Failed);
    }

    #[tokio::test]
    async fn startup_reconciliation_fails_background_tasks_and_expires_waits() {
        let (db, path) = temp_db().await;
        let (task, owner_id, _target_id, thread) = seed_queued_task(&db).await;
        let claimed = AgentTaskQueries::claim_next(db.pool(), Utc::now())
            .await
            .unwrap()
            .claimed
            .expect("claimed");
        let run = Run::new(task.target_bot_id, thread.id);
        ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
            .await
            .unwrap();
        AgentTaskQueries::mark_running(db.pool(), claimed.id, thread.id, run.id, Utc::now())
            .await
            .unwrap();
        let wait = AgentWaitQueries::create(
            db.pool(),
            NewAgentWait {
                bot_id: owner_id,
                run_id: Uuid::new_v4(),
                thread_id: Uuid::new_v4(),
                event_kind: "task",
                filter: json!({"task_id": task.id.to_string()}),
                deadline: Utc::now() + chrono::Duration::seconds(30),
            },
        )
        .await
        .expect("wait");

        let state = crate::reconcile_startup_state(db.pool())
            .await
            .expect("reconcile");
        assert!(state.interrupted_tasks >= 1);
        assert!(state.expired_waits >= 1);
        let stored = AgentTaskQueries::get(db.pool(), task.id)
            .await
            .unwrap()
            .expect("task");
        assert_eq!(stored.state, AgentTaskState::Failed);
        assert!(stored
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("app quit"));
        let stored_wait = AgentWaitQueries::get(db.pool(), wait.id)
            .await
            .unwrap()
            .expect("wait");
        assert_eq!(stored_wait.state, AgentWaitState::Expired);
        let stored_run = ravenbot_db::queries::RunQueries::get(db.pool(), run.id)
            .await
            .unwrap()
            .expect("run");
        assert_eq!(stored_run.state, ravenbot_core::RunState::Failed);

        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }
}
