//! RAVENBOT as an MCP server over stdio
//!
//! Exposes every built-in RAVENBOT skill as an MCP tool so **external**
//! agents (Claude Code, GROK, anything MCP-speaking) can drive RAVENBOT's
//! fleet: web search, shell, files, git, image generation, memory, offices.
//!
//! Protocol: JSON-RPC 2.0, line-delimited JSON on stdin/stdout (MCP stdio).

use ravenbot_db::Database;
use ravenbot_skills::{SkillContext, SkillRegistry, SkillRisk};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

pub use ravenbot_core::APP_IDENTIFIER;

/// Where the headless MCP server / CLI looks for the RAVENBOT database.
///
/// Delegates to `ravenbot_core::default_db_path` so every process resolves the
/// same file the desktop app uses (`<os-data-dir>/<APP_IDENTIFIER>/ravenbot.db`,
/// matching Tauri's `app_data_dir().join("ravenbot.db")`). `RAVENBOT_DB`
/// overrides everything.
pub fn default_db_path() -> PathBuf {
    ravenbot_core::default_db_path()
}

/// Run the MCP server loop over stdio. Returns when stdin closes.
pub async fn run_stdio() -> Result<(), String> {
    let db_path = default_db_path();
    if let Some(parent) = db_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Failed to create data dir: {}", e))?;
    }
    let db = Database::new(&db_path)
        .await
        .map_err(|e| format!("Failed to open database at {:?}: {}", db_path, e))?;
    let registry = Arc::new(SkillRegistry::new_builtin());

    tracing::info!(db = %db_path.display(), tools = registry.list().len(), "MCP server ready");

    let stdin = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();

    let mut lines = stdin.lines();
    while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(req) = serde_json::from_str::<serde_json::Value>(line).ok() else {
            continue;
        };

        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = req.get("id").cloned();

        // Notifications (no id) get no response
        let response = match handle(&db, &registry, method, &req).await {
            Some(result) if id.is_some() => serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            }),
            None if id.is_some() => serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": "Method not found" }
            }),
            _ => continue,
        };

        stdout
            .write_all(format!("{}\n", response).as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stdout.flush().await.map_err(|e| e.to_string())?;
    }

    Ok(())
}

/// Handle a request. Returns `Some(result)` for known methods,
/// `None` for unknown methods, and `None` without an id for notifications.
async fn handle(
    db: &Database,
    registry: &SkillRegistry,
    method: &str,
    req: &serde_json::Value,
) -> Option<serde_json::Value> {
    match method {
        "initialize" => Some(serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "ravenbot",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "RAVENBOT sovereign agent fleet: web search, shell, files, git, image generation, memory, computer control"
            }
        })),
        "notifications/initialized" | "initialized" => None,
        "ping" => Some(serde_json::json!({})),
        "tools/list" => Some(serde_json::json!({
            "tools": registry.list().iter().map(|skill| serde_json::json!({
                "name": skill.id(),
                "description": skill.description(),
                "inputSchema": skill.input_schema(),
                // Advertise the same risk the dangerous-tool gate below
                // enforces, in the MCP annotation vocabulary downstream
                // clients use for their own gating (DEF-02). Derived from
                // `skill.risk()` only — never from the tool name.
                "annotations": tool_annotations(skill.risk())
            })).chain(crate::team::tool_definitions()).collect::<Vec<_>>()
        })),
        "tools/call" => Some(call_tool(db, registry, req).await),
        _ => None,
    }
}

/// MCP annotations for a built-in skill, derived solely from its
/// [`SkillRisk`] — the same value the `tools/call` dangerous-tool gate
/// checks. `ReadOnly` is the only tier advertised as read-only; `High`
/// tools are advertised as destructive so a downstream client applying
/// DEF-02-style fail-closed gating treats them as High too.
fn tool_annotations(risk: SkillRisk) -> serde_json::Value {
    match risk {
        SkillRisk::ReadOnly => {
            serde_json::json!({ "readOnlyHint": true, "destructiveHint": false })
        }
        SkillRisk::Low => {
            serde_json::json!({ "readOnlyHint": false, "destructiveHint": false })
        }
        SkillRisk::High => {
            serde_json::json!({ "readOnlyHint": false, "destructiveHint": true })
        }
    }
}

fn danger_refused(name: &str) -> serde_json::Value {
    serde_json::json!({
        "content": [{
            "type": "text",
            "text": format!(
                "RAVENBOT refused '{name}': this tool can execute commands, write files, or reach the network. Start the server with RAVENBOT_MCP_ALLOW_DANGEROUS=1 if you intend to grant that access."
            )
        }],
        "isError": true
    })
}

/// Execute a skill as an MCP tool call.
async fn call_tool(
    db: &Database,
    registry: &SkillRegistry,
    req: &serde_json::Value,
) -> serde_json::Value {
    let name = req
        .pointer("/params/name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let args = req
        .pointer("/params/arguments")
        .cloned()
        .unwrap_or(serde_json::json!({}));

    let allow_dangerous = std::env::var("RAVENBOT_MCP_ALLOW_DANGEROUS")
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    // Team control plane first: bounded fleet operations (`ravenbot_*`).
    // Sending a task can run any bot, including its shell tools, so it is not
    // safe by default for an unauthenticated local MCP client.
    if crate::team::is_team_tool(name) {
        if !allow_dangerous {
            return danger_refused(name);
        }
        if let Some(result) = crate::team::call(db, name, &args).await {
            return result;
        }
    }

    let Some(skill) = registry.get(name) else {
        return serde_json::json!({
            "content": [{ "type": "text", "text": format!("Unknown tool: {}", name) }],
            "isError": true
        });
    };

    // `mcp-serve` is a stdio server for other agents, with no approval card and
    // no operator watching. A `High` risk tool (shell, docker, ssh, file write,
    // http egress, computer control) is opt-in, not the default. This gate
    // reads the shared `skill.risk()` resolver only — for MCP-client tools
    // that is `McpTool::risk` (annotations-or-High, DEF-02); there is no
    // name-based classification here to evade. (`db_query` below is an
    // additional, stricter name exception because raw SQL can write.)
    if !allow_dangerous && matches!(skill.risk(), SkillRisk::High) {
        return danger_refused(name);
    }
    if name == "db_query" && !allow_dangerous {
        return danger_refused(name);
    }

    // Honor the headless kill switch env so operators can pause remote drives
    if std::env::var("RAVENBOT_KILL_SWITCH")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
    {
        return serde_json::json!({
            "content": [{ "type": "text", "text": "RAVENBOT kill switch active: tool calls paused" }],
            "isError": true
        });
    }

    // Confine file tools to a dedicated MCP workspace. Without roots the
    // context is unconfined and `file_read` can open /etc/passwd.
    let workspace = ravenbot_core::raven_root().join("projects").join("mcp");
    let _ = std::fs::create_dir_all(&workspace);
    let context = SkillContext::with_default_tier(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4())
        .with_working_dirs(vec![workspace]);

    tracing::info!(tool = %name, "MCP tool call");
    let _ = db; // database opened for parity with the desktop app; tools use env/keychain

    let result = skill.execute(&context, args).await;
    let (ok, payload) = match result {
        Ok(r) => (r.success, r.output),
        Err(e) => (false, serde_json::json!({ "error": e.to_string() })),
    };

    serde_json::json!({
        "content": [{ "type": "text", "text": serde_json::to_string(&payload).unwrap_or_default() }],
        "isError": !ok
    })
}

#[cfg(test)]
mod db_path_tests {
    use super::*;

    #[test]
    fn advertised_annotations_follow_the_gate_risk() {
        assert_eq!(
            tool_annotations(SkillRisk::ReadOnly),
            serde_json::json!({ "readOnlyHint": true, "destructiveHint": false })
        );
        assert_eq!(
            tool_annotations(SkillRisk::Low),
            serde_json::json!({ "readOnlyHint": false, "destructiveHint": false })
        );
        // High must never be advertised as read-only (DEF-02): a
        // downstream fail-closed client will gate it exactly as the
        // `tools/call` dangerous-tool gate below does.
        assert_eq!(
            tool_annotations(SkillRisk::High),
            serde_json::json!({ "readOnlyHint": false, "destructiveHint": true })
        );
    }

    /// The CLI/MCP server must point at the same file the desktop app uses.
    ///
    /// Both resolve through `ravenbot_core::default_db_path`, so this asserts
    /// the delegation rather than restating the path — a hardcoded expectation
    /// here would fail every time the layout moved, which is exactly what it
    /// did when the root changed from the OS app-data dir to `~/RAVENBOT`.
    ///
    /// One test, and it takes the env lock, because `set_var` is
    /// process-global and parallel tests would race.
    #[test]
    fn default_db_path_is_the_shared_one() {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());

        std::env::set_var("RAVENBOT_DB", "/tmp/custom-ravenbot.db");
        assert_eq!(default_db_path(), PathBuf::from("/tmp/custom-ravenbot.db"));
        std::env::remove_var("RAVENBOT_DB");

        assert_eq!(default_db_path(), ravenbot_core::default_db_path());
        assert!(
            default_db_path().ends_with("ravenbot.db"),
            "expected a ravenbot.db filename, got: {}",
            default_db_path().display()
        );
    }
}
