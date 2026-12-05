//! Deterministic agent-task evals.
//!
//! These are end-to-end scenarios with a scripted provider and a temporary
//! database. They are intentionally separate from unit tests: each one asserts
//! a user-visible agent behavior rather than a helper's return value.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ravenbot_core::{ApprovalRequest, Bot, Message, MessageContent, Run, RunOutcome, Thread};
use ravenbot_models::{
    DeltaCallback, Message as ModelMessage, ModelError, ModelProviderTrait, ModelResponse,
    StreamChunk, ToolCall, ToolDefinition, Usage,
};
use ravenbot_runtime::executor::GraphExecutor;
use ravenbot_runtime::graph::{Blackboard, ConditionOperator, LoopStop, NodeState, TaskGraph};
use ravenbot_runtime::Runtime;

enum Step {
    Response(ModelResponse),
    Truncate(String),
}

struct ScriptedProvider {
    steps: Mutex<VecDeque<Step>>,
    calls: AtomicUsize,
    /// Every model round's `(role, content)` pairs, in call order. Lets an
    /// eval assert what a later round actually saw (e.g. a failed delegation
    /// tool result, or an `ask_user` answer fed back as a tool result)
    /// instead of trusting the scripted reply blindly.
    seen: Mutex<Vec<Vec<(String, String)>>>,
    /// Run synchronously on the first model call only. Used to request a
    /// resumable pause from inside the first round, exactly where a user
    /// pressing pause mid-run would land.
    on_first_call: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl ScriptedProvider {
    fn new(steps: Vec<Step>) -> Self {
        Self {
            steps: Mutex::new(steps.into()),
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
            on_first_call: Mutex::new(None),
        }
    }

    fn with_first_call_hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        *self.on_first_call.lock().expect("hook lock") = Some(hook);
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn response(content: Option<&str>, tool_calls: Vec<ToolCall>) -> Step {
        Step::Response(ModelResponse {
            content: content.map(str::to_string),
            tool_calls,
            usage: Usage {
                input_tokens: 10,
                output_tokens: 5,

                hosted_search_requests: 0,
                hosted_search_cost: None,
            },
            reasoning: None,
            sources: Vec::new(),

            citation_anchors: Vec::new(),
        })
    }
}

#[async_trait::async_trait]
impl ModelProviderTrait for ScriptedProvider {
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
    ) -> Result<ModelResponse, ModelError> {
        unreachable!("the eval path uses complete_stream")
    }

    async fn complete_stream(
        &self,
        messages: &[ModelMessage],
        _tools: &[ToolDefinition],
        _temperature: f32,
        _max_tokens: u32,
        on_delta: DeltaCallback,
        _enable_reasoning: bool,
    ) -> Result<ModelResponse, ModelError> {
        let round = self.calls.fetch_add(1, Ordering::SeqCst);
        if round == 0 {
            let hook = self.on_first_call.lock().expect("hook lock").clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        self.seen.lock().expect("seen lock").push(
            messages
                .iter()
                .map(|message| (message.role.clone(), message.content.clone()))
                .collect(),
        );
        let step = self
            .steps
            .lock()
            .expect("script lock")
            .pop_front()
            .ok_or_else(|| ModelError::Provider("script exhausted".to_string()))?;
        match step {
            Step::Response(response) => {
                if let Some(content) = &response.content {
                    on_delta(StreamChunk::Text(content));
                }
                Ok(response)
            }
            Step::Truncate(partial) => {
                on_delta(StreamChunk::Text(&partial));
                Err(ModelError::IncompleteStream {
                    partial: partial.to_string(),
                    sources: Vec::new(),
                    citation_anchors: Vec::new(),
                })
            }
        }
    }

    async fn health_check(&self) -> Result<bool, ModelError> {
        Ok(true)
    }
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ravenbot-eval-{name}-{}.db", uuid::Uuid::new_v4()))
}

async fn seed(name: &str) -> (ravenbot_db::Database, Bot, Thread) {
    let path = temp_path(name);
    let db = ravenbot_db::Database::new(&path).await.expect("temp db");
    let bot = Bot::new(name, "eval bot");
    ravenbot_db::queries::BotQueries::insert(db.pool(), &bot)
        .await
        .unwrap();
    let thread = Thread::new(bot.id, format!("{name} thread"));
    ravenbot_db::queries::ThreadQueries::create(db.pool(), &thread)
        .await
        .unwrap();
    let message = Message::user(thread.id, "remember this");
    ravenbot_db::queries::MessageQueries::insert(db.pool(), &message)
        .await
        .unwrap();
    (db, bot, thread)
}

async fn run_with_provider(
    db: &ravenbot_db::Database,
    bot: &Bot,
    thread: &Thread,
    steps: Vec<Step>,
) -> (Run, Result<(), ravenbot_runtime::RuntimeError>) {
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(
            Arc::new(ScriptedProvider::new(steps)) as Arc<dyn ModelProviderTrait>
        ))
        .await;
    runtime.set_auto_allow_approvals(true);
    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .unwrap();
    let result = runtime.execute_run(&mut run).await;
    (run, result)
}

async fn last_assistant(db: &ravenbot_db::Database, thread: Thread) -> String {
    let messages = ravenbot_db::queries::MessageQueries::list_by_thread(db.pool(), thread.id)
        .await
        .unwrap();
    messages
        .iter()
        .rev()
        .find(|message| message.role == ravenbot_core::MessageRole::Assistant)
        .and_then(|message| match &message.content {
            MessageContent::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// `(user, assistant)` message counts on a thread. Resume/park evals assert
/// on these to prove a continued run neither drops nor duplicates turns.
async fn role_counts(db: &ravenbot_db::Database, thread_id: uuid::Uuid) -> (usize, usize) {
    let messages = ravenbot_db::queries::MessageQueries::list_by_thread(db.pool(), thread_id)
        .await
        .unwrap();
    let user = messages
        .iter()
        .filter(|message| message.role == ravenbot_core::MessageRole::User)
        .count();
    let assistant = messages
        .iter()
        .filter(|message| message.role == ravenbot_core::MessageRole::Assistant)
        .count();
    (user, assistant)
}

async fn persisted_run(db: &ravenbot_db::Database, run_id: uuid::Uuid) -> Run {
    ravenbot_db::queries::RunQueries::get(db.pool(), run_id)
        .await
        .unwrap()
        .expect("the run row must be persisted")
}

/// Whether model round `round` (0-based, in provider call order) saw a
/// `tool`-role message containing `needle`.
fn seen_tool_result(provider: &ScriptedProvider, round: usize, needle: &str) -> bool {
    provider
        .seen
        .lock()
        .expect("seen lock")
        .get(round)
        .is_some_and(|messages| {
            messages
                .iter()
                .any(|(role, content)| role == "tool" && content.contains(needle))
        })
}

#[tokio::test]
async fn eval_tool_loop_runs_a_tool_and_answers() {
    let (db, bot, thread) = seed("tool-loop").await;
    let steps = vec![
        ScriptedProvider::response(
            None,
            vec![ToolCall {
                name: "memory_save".to_string(),
                arguments: serde_json::json!({
                    "content": "Rust is memory-safe",
                    "importance": 0.6
                }),
                id: "call-1".to_string(),
            }],
        ),
        ScriptedProvider::response(Some("Saved that fact."), Vec::new()),
    ];
    let (run, result) = run_with_provider(&db, &bot, &thread, steps).await;
    result.expect("run succeeds");
    assert!(matches!(run.outcome, Some(RunOutcome::Success { .. })));
    assert!(last_assistant(&db, thread.clone())
        .await
        .contains("Saved that fact"));
    let messages = ravenbot_db::queries::MessageQueries::list_by_thread(db.pool(), thread.id)
        .await
        .unwrap();
    let traced = messages.iter().any(|message| match &message.content {
        MessageContent::Text { tools, .. } => tools.iter().any(|tool| tool.name == "memory_save"),
        _ => false,
    });
    assert!(traced, "the tool trace must be present");
}

#[tokio::test]
async fn eval_truncated_stream_is_partial_success() {
    let (db, bot, thread) = seed("truncated").await;
    let steps = vec![Step::Truncate("half an answer".to_string())];
    let (run, result) = run_with_provider(&db, &bot, &thread, steps).await;
    result.expect("a partial stream is a recovered result");
    assert!(matches!(
        run.outcome,
        Some(RunOutcome::PartialSuccess { .. })
    ));
    assert!(last_assistant(&db, thread.clone())
        .await
        .contains("half an answer"));
    assert!(last_assistant(&db, thread)
        .await
        .contains("ended before completion"));
}

#[tokio::test]
async fn eval_workflow_group_loops_until_approved() {
    let path = temp_path("group");
    let db = ravenbot_db::Database::new(&path).await.expect("temp db");
    let bot = Bot::new("Group Eval", "group eval");
    ravenbot_db::queries::BotQueries::insert(db.pool(), &bot)
        .await
        .unwrap();
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(Arc::new(ScriptedProvider::new(vec![
            ScriptedProvider::response(Some("draft one"), Vec::new()),
            ScriptedProvider::response(Some("REVISE"), Vec::new()),
            ScriptedProvider::response(Some("draft two"), Vec::new()),
            ScriptedProvider::response(Some("APPROVED"), Vec::new()),
        ])) as Arc<dyn ModelProviderTrait>))
        .await;
    runtime.set_auto_allow_approvals(true);

    let mut graph = TaskGraph::new("group eval");
    let first = graph.add_node(bot.id, "draft");
    let terminal = graph.add_node(bot.id, "review");
    graph.add_edge(first, terminal);
    graph
        .add_loop_group(
            "review-loop",
            vec![first, terminal],
            terminal,
            3,
            Some(LoopStop {
                operator: ConditionOperator::Contains,
                value: "APPROVED".to_string(),
            }),
        )
        .unwrap();
    let graph = Arc::new(tokio::sync::Mutex::new(graph));
    let blackboard = GraphExecutor::new(runtime, db.clone())
        .execute(graph.clone())
        .await
        .expect("graph runs");
    assert_eq!(blackboard.get(&terminal.to_string()), Some("APPROVED"));
    let snapshot = graph.lock().await.clone();
    assert_eq!(snapshot.loop_groups[0].iterations, 2);
    assert!(snapshot.loop_groups[0].finished);
    assert!(matches!(snapshot.nodes[&first].state, NodeState::Done(_)));
}

#[tokio::test]
async fn eval_destructive_shell_is_blocked_without_an_approval_card() {
    let (db, bot, thread) = seed("blocked-shell").await;
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(Arc::new(ScriptedProvider::new(vec![
            ScriptedProvider::response(
                None,
                vec![ToolCall {
                    name: "shell_exec".to_string(),
                    arguments: serde_json::json!({"command": "rm -rf /"}),
                    id: "call-destructive".to_string(),
                }],
            ),
            ScriptedProvider::response(Some("Blocked by the safety policy."), Vec::new()),
        ])) as Arc<dyn ModelProviderTrait>))
        .await;
    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .unwrap();

    let result = runtime.execute_run(&mut run).await;
    result.expect("the run continues after a blocked tool");
    assert_eq!(run.tool_cost, 0.0, "a blocked call must not be charged");
    let pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE status = 'pending'")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(
        pending, 0,
        "a blocked command must not create an approval card"
    );
    assert!(last_assistant(&db, thread)
        .await
        .contains("Blocked by the safety policy"));
}

#[tokio::test]
async fn eval_denied_approval_does_not_run_the_tool() {
    let _ = std::fs::remove_file("/tmp/ravenbot-eval-denied");
    let (db, mut bot, thread) = seed("denied-approval").await;
    // This eval is about an explicit Ask bot; the product default is Full.
    bot.approval_mode = ravenbot_core::ApprovalMode::Ask;
    ravenbot_db::queries::BotQueries::update(db.pool(), &bot)
        .await
        .unwrap();
    ravenbot_db::queries::AppSettingsQueries::set(
        db.pool(),
        "tool_prices",
        r#"{"shell_exec":1.0}"#,
    )
    .await
    .unwrap();
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(Arc::new(ScriptedProvider::new(vec![
            ScriptedProvider::response(
                None,
                vec![ToolCall {
                    name: "shell_exec".to_string(),
                    arguments: serde_json::json!({"command": "touch /tmp/ravenbot-eval-denied"}),
                    id: "call-shell".to_string(),
                }],
            ),
            ScriptedProvider::response(Some("I stopped at the approval."), Vec::new()),
        ])) as Arc<dyn ModelProviderTrait>))
        .await;
    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .unwrap();
    let task_runtime = runtime.clone();
    let handle = tokio::spawn(async move {
        let result = task_runtime.execute_run(&mut run).await;
        (result, run)
    });

    let approval_id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Ok(Some((id,))) = sqlx::query_as::<_, (String,)>(
                "SELECT id FROM approvals WHERE status = 'pending' LIMIT 1",
            )
            .fetch_optional(db.pool())
            .await
            {
                return id;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("approval card");
    let approval_id = uuid::Uuid::parse_str(&approval_id).unwrap();
    assert!(ravenbot_db::queries::ApprovalQueries::decide(
        db.pool(),
        approval_id,
        false,
        Some("denied by eval"),
    )
    .await
    .unwrap());
    let (result, run) = handle.await.expect("task joins");
    result.expect("run finishes after denial");
    assert!(matches!(run.outcome, Some(RunOutcome::Success { .. })));
    assert!(!std::path::Path::new("/tmp/ravenbot-eval-denied").exists());
    assert_eq!(run.tool_cost, 0.0, "a denied call must not be charged");
    assert!(last_assistant(&db, thread)
        .await
        .contains("stopped at the approval"));
}

struct GraphEval {
    db: ravenbot_db::Database,
    runtime: Arc<Runtime>,
    graph: Arc<tokio::sync::Mutex<TaskGraph>>,
    node: uuid::Uuid,
    workspace: PathBuf,
    roots: Vec<PathBuf>,
    office: uuid::Uuid,
}

async fn graph_eval(name: &str, tool: &str, arguments: serde_json::Value) -> GraphEval {
    let workspace =
        std::env::temp_dir().join(format!("ravenbot-eval-{name}-{}", uuid::Uuid::new_v4()));
    graph_eval_with_workspace(name, tool, arguments, workspace).await
}

async fn graph_eval_with_workspace(
    name: &str,
    tool: &str,
    arguments: serde_json::Value,
    workspace: PathBuf,
) -> GraphEval {
    let db_path = temp_path(name);
    let db = ravenbot_db::Database::new(&db_path).await.expect("temp db");
    let mut bot = Bot::new(name, "office approval eval");
    // Full is the product default. Ask makes an accidental policy removal
    // visible instead of letting a no-card test pass by default.
    bot.approval_mode = ravenbot_core::ApprovalMode::Ask;
    ravenbot_db::queries::BotQueries::insert(db.pool(), &bot)
        .await
        .unwrap();
    std::fs::create_dir_all(&workspace).unwrap();
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(Arc::new(ScriptedProvider::new(vec![
            ScriptedProvider::response(
                None,
                vec![ToolCall {
                    name: tool.to_string(),
                    arguments,
                    id: "graph-tool-call".to_string(),
                }],
            ),
            ScriptedProvider::response(Some("Finished after the tool."), Vec::new()),
        ])) as Arc<dyn ModelProviderTrait>))
        .await;
    // Per-run Review/Autonomous must override process-global headless mode.
    runtime.set_auto_allow_approvals(true);

    let mut graph = TaskGraph::new(name);
    let node = graph.add_node(bot.id, "Complete the eval task");
    GraphEval {
        db,
        runtime,
        graph: Arc::new(tokio::sync::Mutex::new(graph)),
        node,
        roots: vec![workspace.clone()],
        workspace,
        office: uuid::Uuid::new_v4(),
    }
}

fn spawn_graph(
    eval: &GraphEval,
    office: bool,
) -> tokio::task::JoinHandle<Result<Blackboard, String>> {
    let executor = GraphExecutor::new(eval.runtime.clone(), eval.db.clone()).with_working_dirs(
        eval.roots
            .iter()
            .map(|root| root.to_string_lossy().to_string())
            .collect(),
    );
    let executor = if office {
        executor.with_office(eval.office)
    } else {
        executor
    };
    let graph = eval.graph.clone();
    tokio::spawn(async move { executor.execute(graph).await })
}

async fn finish_graph(
    eval: &GraphEval,
    handle: tokio::task::JoinHandle<Result<Blackboard, String>>,
) -> Result<Blackboard, String> {
    match tokio::time::timeout(std::time::Duration::from_secs(15), handle).await {
        Ok(result) => result.expect("graph task joins"),
        Err(_) => {
            let snapshot = eval.graph.lock().await.clone();
            let approvals: Vec<(String, String, String, String)> =
                sqlx::query_as("SELECT tool_name, risk, status, arguments FROM approvals")
                    .fetch_all(eval.db.pool())
                    .await
                    .unwrap_or_default();
            panic!(
                "graph must not park unexpectedly; node={:?}, approvals={approvals:?}",
                snapshot.nodes[&eval.node].state
            );
        }
    }
}

async fn pending_approval(eval: &GraphEval) -> ApprovalRequest {
    let db = &eval.db;
    let waited = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let Ok(Some((id,))) = sqlx::query_as::<_, (String,)>(
                "SELECT id FROM approvals WHERE status = 'pending' LIMIT 1",
            )
            .fetch_optional(db.pool())
            .await
            {
                return id;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await;
    let id = match waited {
        Ok(id) => id,
        Err(_) => {
            let snapshot = eval.graph.lock().await.clone();
            let audits: Vec<(String, String)> =
                sqlx::query_as("SELECT event_kind, event FROM audit_log WHERE thread_id = ?")
                    .bind(snapshot.nodes[&eval.node].thread_id.unwrap().to_string())
                    .fetch_all(db.pool())
                    .await
                    .unwrap_or_default();
            panic!(
                "an approval card must appear; node={:?}, audits={audits:?}",
                snapshot.nodes[&eval.node].state
            );
        }
    };
    let id = uuid::Uuid::parse_str(&id).unwrap();
    ravenbot_db::queries::ApprovalQueries::get(db.pool(), id)
        .await
        .unwrap()
        .unwrap()
}

async fn decide(
    runtime: &Runtime,
    db: &ravenbot_db::Database,
    request: &ApprovalRequest,
    allowed: bool,
) {
    assert!(ravenbot_db::queries::ApprovalQueries::decide(
        db.pool(),
        request.id,
        allowed,
        Some("graph approval eval"),
    )
    .await
    .unwrap());
    runtime
        .audit_approval_decision(request, allowed, "eval", Some("graph approval eval"))
        .await;
}

async fn approval_count(db: &ravenbot_db::Database) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM approvals")
        .fetch_one(db.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn eval_office_file_write_runs_without_an_approval_card() {
    let eval = graph_eval(
        "office-file-write",
        "file_write",
        serde_json::json!({"path": "office.txt", "content": "office output"}),
    )
    .await;
    finish_graph(&eval, spawn_graph(&eval, true))
        .await
        .expect("office graph");
    assert_eq!(
        std::fs::read_to_string(eval.workspace.join("office.txt")).unwrap(),
        "office output"
    );
    assert_eq!(approval_count(&eval.db).await, 0);
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
    let thread_id = snapshot.nodes[&eval.node].thread_id.unwrap().to_string();
    let audited: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_log WHERE thread_id = ? AND event_kind = 'ToolCall' \
         AND json_extract(event, '$.ToolCall.tool_name') = 'file_write'",
    )
    .bind(thread_id)
    .fetch_one(eval.db.pool())
    .await
    .unwrap();
    assert_eq!(audited, 1, "normal autonomous work must still be audited");
}

#[tokio::test]
async fn eval_office_critical_shell_allow_runs_the_tool() {
    let eval = graph_eval(
        "office-critical-allow",
        "shell_exec",
        serde_json::json!({"command": "rm -rf src"}),
    )
    .await;
    std::fs::create_dir_all(eval.workspace.join("src")).unwrap();
    std::fs::write(eval.workspace.join("src/keep.rs"), "fn keep() {}\n").unwrap();
    let handle = spawn_graph(&eval, true);
    let request = pending_approval(&eval).await;
    assert_eq!(request.risk, "critical");
    assert!(
        eval.workspace.join("src").exists(),
        "approval must precede execution"
    );
    decide(&eval.runtime, &eval.db, &request, true).await;
    finish_graph(&eval, handle).await.expect("office graph");
    assert!(
        !eval.workspace.join("src").exists(),
        "approved scoped delete runs"
    );
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
    let decision: (String,) = sqlx::query_as(
        "SELECT event FROM audit_log WHERE run_id = ? AND event_kind = 'ApprovalDecision'",
    )
    .bind(request.run_id.to_string())
    .fetch_one(eval.db.pool())
    .await
    .unwrap();
    assert!(decision.0.contains("\"allowed\":true"), "{}", decision.0);
}

#[tokio::test]
async fn eval_office_critical_shell_deny_does_not_run_the_tool() {
    let eval = graph_eval(
        "office-critical-deny",
        "shell_exec",
        serde_json::json!({"command": "rm -rf src"}),
    )
    .await;
    std::fs::create_dir_all(eval.workspace.join("src")).unwrap();
    std::fs::write(eval.workspace.join("src/keep.rs"), "fn keep() {}\n").unwrap();
    let handle = spawn_graph(&eval, true);
    let request = pending_approval(&eval).await;
    assert_eq!(request.risk, "critical");
    decide(&eval.runtime, &eval.db, &request, false).await;
    finish_graph(&eval, handle).await.expect("office graph");
    assert!(
        eval.workspace.join("src/keep.rs").exists(),
        "denial must prevent execution"
    );
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
    let decision: (String,) = sqlx::query_as(
        "SELECT event FROM audit_log WHERE run_id = ? AND event_kind = 'ApprovalDecision'",
    )
    .bind(request.run_id.to_string())
    .fetch_one(eval.db.pool())
    .await
    .unwrap();
    assert!(decision.0.contains("\"allowed\":false"), "{}", decision.0);
    assert!(decision.0.contains("\"source\":\"eval\""), "{}", decision.0);
}

#[tokio::test]
async fn eval_office_forbidden_shell_is_blocked_without_an_approval_card() {
    let eval = graph_eval(
        "office-forbidden",
        "shell_exec",
        serde_json::json!({"command": "rm -rf /"}),
    )
    .await;
    finish_graph(&eval, spawn_graph(&eval, true))
        .await
        .expect("office graph");
    assert_eq!(approval_count(&eval.db).await, 0);
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
    let thread_id = snapshot.nodes[&eval.node].thread_id.unwrap().to_string();
    let blocked: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_log WHERE thread_id = ? AND event_kind = 'ToolCall' \
         AND json_extract(event, '$.ToolCall.tool_name') = 'tool_blocked:shell_exec'",
    )
    .bind(thread_id)
    .fetch_one(eval.db.pool())
    .await
    .unwrap();
    assert_eq!(blocked, 1, "a hard refusal must be auditable");
}

#[tokio::test]
async fn eval_office_alias_cannot_bypass_protected_state_checks() {
    let eval = graph_eval(
        "office-protected-alias",
        "write_file",
        serde_json::json!({"path": "ravenbot.db", "content": "overwrite"}),
    )
    .await;
    finish_graph(&eval, spawn_graph(&eval, true))
        .await
        .expect("office graph");
    assert_eq!(approval_count(&eval.db).await, 0);
    assert!(!eval.workspace.join("ravenbot.db").exists());
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
}

#[tokio::test]
async fn eval_office_normal_task_runs_without_an_approval_card() {
    let eval = graph_eval(
        "office-normal-task",
        "task_runner",
        serde_json::json!({"action": "run", "task": "printf ok > task.txt"}),
    )
    .await;
    finish_graph(&eval, spawn_graph(&eval, true))
        .await
        .expect("office graph");
    assert_eq!(approval_count(&eval.db).await, 0);
    assert_eq!(
        std::fs::read_to_string(eval.workspace.join("task.txt")).unwrap(),
        "ok"
    );
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
}

#[tokio::test]
async fn eval_office_outside_cd_is_forbidden_without_an_approval_card() {
    let eval = graph_eval(
        "office-outside-cd",
        "shell_exec",
        serde_json::json!({"command": "cd /home && rm -rf RAVENBOT"}),
    )
    .await;
    finish_graph(&eval, spawn_graph(&eval, true))
        .await
        .expect("office graph");
    assert_eq!(approval_count(&eval.db).await, 0);
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn eval_office_shell_classification_uses_the_requested_cwd() {
    let first = std::env::temp_dir().join(format!("rb-eval-cwd-first-{}", uuid::Uuid::new_v4()));
    let second = std::env::temp_dir().join(format!("rb-eval-cwd-second-{}", uuid::Uuid::new_v4()));
    let outside =
        std::env::temp_dir().join(format!("rb-eval-cwd-outside-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join(".bashrc"), "keep").unwrap();
    std::os::unix::fs::symlink(&outside, second.join("escape")).unwrap();
    let mut eval = graph_eval_with_workspace(
        "office-shell-cwd",
        "shell_exec",
        serde_json::json!({"command": "rm escape/.bashrc", "cwd": second.to_string_lossy()}),
        second.clone(),
    )
    .await;
    eval.roots = vec![first.clone(), second];
    finish_graph(&eval, spawn_graph(&eval, true))
        .await
        .expect("office graph");
    assert_eq!(approval_count(&eval.db).await, 0);
    assert!(outside.join(".bashrc").exists());
    let _ = std::fs::remove_dir_all(first);
    let _ = std::fs::remove_dir_all(outside);
}

#[tokio::test]
async fn eval_office_task_script_root_delete_is_blocked_without_an_approval_card() {
    let eval = graph_eval(
        "office-task-forbidden",
        "task_runner",
        serde_json::json!({"action": "run", "task": "nuke"}),
    )
    .await;
    std::fs::write(
        eval.workspace.join("package.json"),
        serde_json::json!({"scripts": {"nuke": "rm -rf /"}}).to_string(),
    )
    .unwrap();
    std::fs::write(eval.workspace.join("keep.txt"), "keep").unwrap();
    finish_graph(&eval, spawn_graph(&eval, true))
        .await
        .expect("office graph");
    assert_eq!(approval_count(&eval.db).await, 0);
    assert_eq!(
        std::fs::read_to_string(eval.workspace.join("keep.txt")).unwrap(),
        "keep"
    );
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
    let thread_id = snapshot.nodes[&eval.node].thread_id.unwrap().to_string();
    let blocked: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_log WHERE thread_id = ? AND event_kind = 'ToolCall' \
         AND json_extract(event, '$.ToolCall.tool_name') = 'tool_blocked:task_runner'",
    )
    .bind(thread_id)
    .fetch_one(eval.db.pool())
    .await
    .unwrap();
    assert_eq!(blocked, 1, "resolved script refusal must be auditable");
}

#[tokio::test]
async fn eval_office_task_script_scoped_delete_needs_a_critical_card() {
    let eval = graph_eval(
        "office-task-critical",
        "task_runner",
        serde_json::json!({"action": "run", "task": "clean"}),
    )
    .await;
    std::fs::write(eval.workspace.join("Makefile"), "clean:\n\trm -rf src\n").unwrap();
    std::fs::create_dir_all(eval.workspace.join("src")).unwrap();
    std::fs::write(eval.workspace.join("src/keep.rs"), "fn keep() {}\n").unwrap();
    let handle = spawn_graph(&eval, true);
    let request = pending_approval(&eval).await;
    assert_eq!(request.risk, "critical");
    assert_eq!(request.arguments["resolved_command"], "make 'clean'");
    assert_eq!(
        request.arguments["task_definition"]
            .as_str()
            .unwrap()
            .trim(),
        "rm -rf src"
    );
    assert!(request.arguments["task_fingerprint"].as_str().is_some());
    assert!(eval.workspace.join("src").exists());
    decide(&eval.runtime, &eval.db, &request, true).await;
    finish_graph(&eval, handle).await.expect("office graph");
    assert!(!eval.workspace.join("src").exists());
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
}

#[tokio::test]
async fn eval_office_browser_mutation_needs_a_critical_card() {
    let eval = graph_eval(
        "office-browser-critical",
        "browser_dom",
        serde_json::json!({"action": "click", "selector": "#submit"}),
    )
    .await;
    let handle = spawn_graph(&eval, true);
    let request = pending_approval(&eval).await;
    assert_eq!(request.risk, "critical");
    decide(&eval.runtime, &eval.db, &request, false).await;
    finish_graph(&eval, handle).await.expect("office graph");
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
}

#[tokio::test]
async fn eval_non_office_destructive_call_still_blocks_without_a_card() {
    let eval = graph_eval(
        "non-office-destructive",
        "shell_exec",
        serde_json::json!({"command": "git reset --hard HEAD~1"}),
    )
    .await;
    finish_graph(&eval, spawn_graph(&eval, false))
        .await
        .expect("standalone graph");
    assert_eq!(approval_count(&eval.db).await, 0);
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
}

#[tokio::test]
async fn eval_non_office_graph_keeps_the_review_gate() {
    let eval = graph_eval(
        "non-office-review",
        "file_write",
        serde_json::json!({"path": "office.txt", "content": "must wait"}),
    )
    .await;
    let handle = spawn_graph(&eval, false);
    let request = pending_approval(&eval).await;
    assert_eq!(request.risk, "high");
    assert!(!eval.workspace.join("office.txt").exists());
    decide(&eval.runtime, &eval.db, &request, false).await;
    finish_graph(&eval, handle).await.expect("standalone graph");
    assert!(!eval.workspace.join("office.txt").exists());
    let snapshot = eval.graph.lock().await.clone();
    assert!(matches!(
        snapshot.nodes[&eval.node].state,
        NodeState::Done(_)
    ));
}

/// Budget hard-stop, mid-run: the first model round spends 15 tokens against
/// a 10-token HardStop budget, so the run must refuse the *next* model call
/// rather than spending on a second round — and must fail honestly (Failure
/// outcome, no fabricated final answer) instead of pretending to finish.
#[tokio::test]
async fn eval_budget_hard_stop_halts_mid_run_without_a_second_model_call() {
    let (db, bot, thread) = seed("budget-hard-stop").await;
    // `Budget::new` defaults to HardStop; the first scripted round reports
    // 10 in + 5 out = 15 tokens, over this 10-token ceiling.
    let budgets = ravenbot_governance::BudgetManager::new(db.pool().clone());
    budgets
        .set_budget(&ravenbot_core::Budget::new(
            bot.id,
            ravenbot_core::BudgetLimit::Tokens { max: 10 },
            ravenbot_core::BudgetPeriod::Total,
        ))
        .await
        .unwrap();

    let provider = Arc::new(ScriptedProvider::new(vec![
        ScriptedProvider::response(
            None,
            vec![ToolCall {
                name: "memory_save".to_string(),
                arguments: serde_json::json!({
                    "content": "spends the token budget",
                    "importance": 0.6
                }),
                id: "call-budget".to_string(),
            }],
        ),
        ScriptedProvider::response(Some("must not be reached"), Vec::new()),
    ]));
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(provider.clone() as Arc<dyn ModelProviderTrait>))
        .await;
    runtime.set_auto_allow_approvals(true);
    let mut run = Run::new(bot.id, thread.id);
    let run_id = run.id;
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .unwrap();

    let error = runtime
        .execute_run(&mut run)
        .await
        .expect_err("an exhausted hard-stop budget must fail the run");
    assert!(
        error.to_string().contains("exhausted its budget"),
        "the user must be told why: {error}"
    );
    assert_eq!(
        provider.call_count(),
        1,
        "the budget gate fires before round two, so no second call is spent"
    );
    match &run.outcome {
        Some(RunOutcome::Failure { error }) => {
            assert!(error.contains("exhausted its budget"), "{error}");
        }
        other => panic!("expected a Failure outcome, got {other:?}"),
    }
    assert_eq!(run.state, ravenbot_core::RunState::Failed);
    // Exactly one round was spent and accounted for — in memory, in the
    // persisted run row, and in the budget ledger.
    assert_eq!(run.tokens_consumed, 15);
    assert!(run.model_cost > 0.0, "the spent round must be priced");
    assert!(
        (run.cost_estimate - (run.model_cost + run.tool_cost)).abs() < 1e-9,
        "total must equal model + tool spend"
    );
    let persisted = persisted_run(&db, run_id).await;
    assert_eq!(persisted.tokens_consumed, 15);
    assert_eq!(persisted.state, ravenbot_core::RunState::Failed);
    assert!(
        (persisted.cost_estimate - run.cost_estimate).abs() < 1e-12,
        "persisted cost must match the in-memory run"
    );
    assert_eq!(budgets.get_usage(bot.id).await.unwrap().0, 15);
    // Honest failure: no final answer was invented, and HardStop never
    // parked the run on a question card.
    assert_eq!(role_counts(&db, thread.id).await, (1, 0));
    let questions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM questions WHERE status = 'pending'")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(questions, 0);
}

/// Delegation failure isolation: the parent delegates, the child's provider
/// stream ends empty so the child run fails, and the parent still finishes
/// with its own answer that acknowledges the failure — the child's failure
/// is reported to the parent as the `delegate` tool result, not fatal to it.
#[tokio::test]
async fn eval_delegation_child_failure_does_not_block_the_parent() {
    let db_path = temp_path("delegation-child-failure");
    let db = ravenbot_db::Database::new(&db_path).await.expect("temp db");
    let specialist = Bot::new("Specialist Eval", "does the delegated work");
    ravenbot_db::queries::BotQueries::insert(db.pool(), &specialist)
        .await
        .unwrap();
    let mut lead = Bot::new("Lead Eval", "delegates then answers");
    lead.delegate_to = vec![specialist.id];
    ravenbot_db::queries::BotQueries::insert(db.pool(), &lead)
        .await
        .unwrap();
    let thread = Thread::new(lead.id, "delegation failure thread");
    ravenbot_db::queries::ThreadQueries::create(db.pool(), &thread)
        .await
        .unwrap();
    ravenbot_db::queries::MessageQueries::insert(
        db.pool(),
        &Message::user(thread.id, "ask the specialist for the answer"),
    )
    .await
    .unwrap();

    let provider = Arc::new(ScriptedProvider::new(vec![
        // Parent round 0: hand the work to the specialist.
        ScriptedProvider::response(
            None,
            vec![ToolCall {
                name: "delegate".to_string(),
                arguments: serde_json::json!({
                    "bot_id": specialist.id.to_string(),
                    "instruction": "Report the answer from the logs"
                }),
                id: "call-delegate".to_string(),
            }],
        ),
        // Child round: the stream ends with no text at all, so the child
        // run fails rather than producing an answer. An empty truncation
        // is never retried, which keeps this deterministic.
        Step::Truncate(String::new()),
        // Parent round 1: answer anyway, noting the failure.
        ScriptedProvider::response(
            Some("The specialist failed, so I finished the answer myself."),
            Vec::new(),
        ),
    ]));
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(provider.clone() as Arc<dyn ModelProviderTrait>))
        .await;
    runtime.set_auto_allow_approvals(true);
    let mut run = Run::new(lead.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .unwrap();

    runtime
        .execute_run(&mut run)
        .await
        .expect("the parent run must survive a failed delegation");
    assert!(matches!(run.outcome, Some(RunOutcome::Success { .. })));
    assert!(last_assistant(&db, thread.clone())
        .await
        .contains("specialist failed"));
    // Parent round 0 + child round + parent round 1.
    assert_eq!(provider.call_count(), 3);
    // The failure really reached the parent as the delegate tool result,
    // rather than the parent's script simply being played blind.
    assert!(
        seen_tool_result(&provider, 2, "Delegation to 'Specialist Eval' failed"),
        "round 2 must see the failed delegation: {:?}",
        provider.seen.lock().unwrap().get(2)
    );
    // Two parent rounds of scripted usage (15 tokens each); the child
    // billed nothing because its only call errored.
    assert_eq!(run.tokens_consumed, 30);
    assert!(run.model_cost > 0.0);
    assert!((run.cost_estimate - (run.model_cost + run.tool_cost)).abs() < 1e-9);

    // The child ran in its own thread, produced no answer, and its run row
    // is an honest Failure.
    let child_threads = ravenbot_db::queries::ThreadQueries::list_by_bot(db.pool(), specialist.id)
        .await
        .unwrap();
    assert_eq!(
        child_threads.len(),
        1,
        "delegation creates the child thread"
    );
    assert_eq!(role_counts(&db, child_threads[0].id).await, (1, 0));
    let (state, outcome, tokens): (String, Option<String>, i64) =
        sqlx::query_as("SELECT state, outcome, tokens_consumed FROM runs WHERE bot_id = ?")
            .bind(specialist.id.to_string())
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(state, "failed");
    assert!(
        outcome
            .as_deref()
            .is_some_and(|outcome| outcome.contains("Failure")),
        "child outcome must be a Failure: {outcome:?}"
    );
    assert_eq!(tokens, 0);
}

/// Checkpoint/resume: a pause requested during the first model round parks
/// the run at the tool-round boundary with a checkpoint; calling
/// `execute_run` again on the same run resumes from that checkpoint and
/// completes exactly once — the seeded user turn is not duplicated and only
/// one final assistant answer is persisted.
#[tokio::test]
async fn eval_pause_then_resume_from_checkpoint_completes_once() {
    let (db, bot, thread) = seed("pause-resume").await;
    let runtime = Arc::new(Runtime::new(db.clone()));
    let mut run = Run::new(bot.id, thread.id);
    let run_id = run.id;
    let provider = Arc::new(ScriptedProvider::new(vec![
        ScriptedProvider::response(
            None,
            vec![ToolCall {
                name: "memory_save".to_string(),
                arguments: serde_json::json!({
                    "content": "fact from before the pause",
                    "importance": 0.6
                }),
                id: "call-pause".to_string(),
            }],
        ),
        ScriptedProvider::response(Some("resumed and finished"), Vec::new()),
    ]));
    let pause_runtime = runtime.clone();
    provider.with_first_call_hook(Arc::new(move || {
        pause_runtime.request_pause(run_id);
    }));
    runtime
        .set_provider_override(Some(provider.clone() as Arc<dyn ModelProviderTrait>))
        .await;
    runtime.set_auto_allow_approvals(true);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .unwrap();

    // First execution: parks, it does not fail and does not finish.
    runtime
        .execute_run(&mut run)
        .await
        .expect("a pause is a resumable stop, not an error");
    assert_eq!(run.state, ravenbot_core::RunState::Paused);
    assert!(
        run.checkpoint.is_some(),
        "a resume checkpoint must be written"
    );
    assert_eq!(provider.call_count(), 1);
    assert_eq!(role_counts(&db, thread.id).await, (1, 0));
    let parked = persisted_run(&db, run_id).await;
    assert_eq!(parked.state, ravenbot_core::RunState::Paused);
    assert!(parked.checkpoint.is_some());

    // Resume on the same run row: continues from the checkpoint and ends.
    runtime
        .execute_run(&mut run)
        .await
        .expect("the resumed run completes");
    assert_eq!(run.state, ravenbot_core::RunState::Completed);
    assert!(matches!(run.outcome, Some(RunOutcome::Success { .. })));
    assert!(
        run.checkpoint.is_none(),
        "a terminal outcome clears the checkpoint"
    );
    assert_eq!(provider.call_count(), 2, "one model round per phase");
    // No duplicated user turn on resume, and exactly one final answer.
    assert_eq!(role_counts(&db, thread.id).await, (1, 1));
    assert!(last_assistant(&db, thread)
        .await
        .contains("resumed and finished"));
    // Both phases billed their scripted round (15 tokens each) and the
    // totals survived the pause.
    assert_eq!(run.tokens_consumed, 30);
    assert!(run.model_cost > 0.0);
    assert!((run.cost_estimate - (run.model_cost + run.tool_cost)).abs() < 1e-9);
    let finished = persisted_run(&db, run_id).await;
    assert_eq!(finished.tokens_consumed, 30);
    assert_eq!(finished.state, ravenbot_core::RunState::Completed);
}

/// `ask_user` park/resume: the run pauses on a question card mid-run, the
/// answer is recorded, and the same run continues to completion with the
/// answer fed back as the tool result — again without duplicating the
/// seeded user turn or stacking a second assistant answer.
#[tokio::test]
async fn eval_ask_user_question_parks_then_resumes_without_duplicates() {
    let (db, bot, thread) = seed("ask-user-resume").await;
    let provider = Arc::new(ScriptedProvider::new(vec![
        ScriptedProvider::response(
            None,
            vec![ToolCall {
                name: "ask_user".to_string(),
                arguments: serde_json::json!({
                    "question": "Which database should I use?",
                    "header": "Database",
                    "options": ["Postgres", "SQLite"]
                }),
                id: "call-ask".to_string(),
            }],
        ),
        ScriptedProvider::response(Some("Understood, using Postgres."), Vec::new()),
    ]));
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(provider.clone() as Arc<dyn ModelProviderTrait>))
        .await;
    // Deliberately no auto-allow: the question must actually park.
    let mut run = Run::new(bot.id, thread.id);
    ravenbot_db::queries::RunQueries::insert(db.pool(), &run)
        .await
        .unwrap();
    let task_runtime = runtime.clone();
    let handle = tokio::spawn(async move {
        let result = task_runtime.execute_run(&mut run).await;
        (result, run)
    });

    let question = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let pending = ravenbot_db::queries::QuestionQueries::list_pending_for_thread(
                db.pool(),
                thread.id,
            )
            .await
            .unwrap();
            if let Some(question) = pending.into_iter().next() {
                return question;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("ask_user must park a pending question");
    assert!(question.question.contains("Which database"));
    assert_eq!(question.options, vec!["Postgres", "SQLite"]);
    // Parked means parked: one model round spent, nothing answered yet.
    assert_eq!(provider.call_count(), 1);
    assert_eq!(role_counts(&db, thread.id).await, (1, 0));

    assert!(
        ravenbot_db::queries::QuestionQueries::answer(db.pool(), question.id, "Postgres",)
            .await
            .unwrap()
    );
    let (result, run) = handle.await.expect("run task joins");
    result.expect("the run resumes after the answer");
    assert!(matches!(run.outcome, Some(RunOutcome::Success { .. })));
    assert_eq!(provider.call_count(), 2);
    assert!(
        seen_tool_result(&provider, 1, "Postgres"),
        "the answer must be fed back as the tool result: {:?}",
        provider.seen.lock().unwrap().get(1)
    );
    assert_eq!(role_counts(&db, thread.id).await, (1, 1));
    assert!(last_assistant(&db, thread.clone())
        .await
        .contains("using Postgres"));
    assert_eq!(run.tokens_consumed, 30);
    assert!((run.cost_estimate - (run.model_cost + run.tool_cost)).abs() < 1e-9);
    let saved = ravenbot_db::queries::QuestionQueries::get(db.pool(), question.id)
        .await
        .unwrap()
        .expect("the question row persists");
    assert!(matches!(
        saved.status,
        ravenbot_core::QuestionStatus::Answered
    ));
    assert_eq!(saved.answer.as_deref(), Some("Postgres"));
}

/// Graph failure isolation: two independent nodes run concurrently and one
/// fails (its stream ends empty). The survivor must still complete, its
/// dependent must still run, and only the failed node's dependent is
/// skipped. Which of the two roots fails is a scheduling race, so the
/// assertions are written order-agnostically.
#[tokio::test]
async fn eval_graph_independent_node_failure_skips_only_its_dependent() {
    let path = temp_path("graph-node-failure");
    let db = ravenbot_db::Database::new(&path).await.expect("temp db");
    let bot = Bot::new("Graph Failure Eval", "graph failure isolation eval");
    ravenbot_db::queries::BotQueries::insert(db.pool(), &bot)
        .await
        .unwrap();
    let provider = Arc::new(ScriptedProvider::new(vec![
        Step::Truncate(String::new()),
        ScriptedProvider::response(Some("survivor output"), Vec::new()),
        ScriptedProvider::response(Some("dependent output"), Vec::new()),
    ]));
    let runtime = Arc::new(Runtime::new(db.clone()));
    runtime
        .set_provider_override(Some(provider.clone() as Arc<dyn ModelProviderTrait>))
        .await;
    runtime.set_auto_allow_approvals(true);

    let mut graph = TaskGraph::new("graph failure isolation eval");
    let a = graph.add_node(bot.id, "root a");
    let b = graph.add_node(bot.id, "root b");
    let a_dependent = graph.add_node(bot.id, "dependent a");
    let b_dependent = graph.add_node(bot.id, "dependent b");
    graph.add_edge(a, a_dependent);
    graph.add_edge(b, b_dependent);
    let graph = Arc::new(tokio::sync::Mutex::new(graph));

    let blackboard = GraphExecutor::new(runtime, db.clone())
        .execute(graph.clone())
        .await
        .expect("the graph completes despite one failed node");
    // Root rounds (one failure, one survivor) plus exactly one dependent.
    assert_eq!(provider.call_count(), 3);
    assert!(blackboard
        .data
        .values()
        .any(|value| value == "survivor output"));
    assert!(blackboard
        .data
        .values()
        .any(|value| value == "dependent output"));

    let snapshot = graph.lock().await.clone();
    let done = snapshot
        .nodes
        .values()
        .filter(|node| matches!(node.state, NodeState::Done(_)))
        .count();
    let failed = snapshot
        .nodes
        .values()
        .filter(|node| matches!(node.state, NodeState::Failed(_)))
        .count();
    let skipped = snapshot
        .nodes
        .values()
        .filter(|node| matches!(node.state, NodeState::Skipped))
        .count();
    assert_eq!(
        (done, failed, skipped),
        (2, 1, 1),
        "states: {:?}",
        snapshot
            .nodes
            .iter()
            .map(|(id, node)| (id, &node.state))
            .collect::<Vec<_>>()
    );
    let a_failed = matches!(snapshot.nodes[&a].state, NodeState::Failed(_));
    let b_failed = matches!(snapshot.nodes[&b].state, NodeState::Failed(_));
    let a_dependent_skipped = matches!(snapshot.nodes[&a_dependent].state, NodeState::Skipped);
    let b_dependent_skipped = matches!(snapshot.nodes[&b_dependent].state, NodeState::Skipped);
    assert!(
        (a_failed && a_dependent_skipped && !b_failed && !b_dependent_skipped)
            || (b_failed && b_dependent_skipped && !a_failed && !a_dependent_skipped),
        "only the failed node's dependent may skip; a_failed={a_failed}, \
         b_failed={b_failed}, a_dep_skipped={a_dependent_skipped}, \
         b_dep_skipped={b_dependent_skipped}"
    );
}
