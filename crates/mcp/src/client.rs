use ravenbot_skills::SkillRisk;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};

/// MCP `ToolAnnotations` hints a server may attach to a tool in its
/// `tools/list` response (`annotations: { readOnlyHint, destructiveHint,
/// openWorldHint }` per the MCP spec).
///
/// Every hint is optional. Absence is meaningful and fail-closed: per the
/// spec a tool that does not say `readOnlyHint: true` must be treated as
/// not read-only, so [`McpTool::risk`] never downgrades an unannotated
/// tool — whatever its name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolAnnotations {
    #[serde(
        rename = "readOnlyHint",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub read_only_hint: Option<bool>,
    #[serde(
        rename = "destructiveHint",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub destructive_hint: Option<bool>,
    #[serde(
        rename = "openWorldHint",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub open_world_hint: Option<bool>,
}

impl McpToolAnnotations {
    /// Extract the hints from one `tools/list` entry.
    ///
    /// The spec nests them under `annotations`; a stray top-level hint is
    /// accepted as a fallback (same server, same trust) so non-conforming
    /// servers that annotated at all still get classified correctly.
    /// Non-boolean values are ignored, never coerced. Returns `None` when
    /// the server provided no usable hint at all.
    pub fn from_tool_value(tool: &Value) -> Option<Self> {
        let nested = tool.get("annotations");
        let hint = |key: &str| {
            nested
                .and_then(|a| a.get(key))
                .and_then(Value::as_bool)
                .or_else(|| tool.get(key).and_then(Value::as_bool))
        };
        let annotations = Self {
            read_only_hint: hint("readOnlyHint"),
            destructive_hint: hint("destructiveHint"),
            open_world_hint: hint("openWorldHint"),
        };
        (annotations.read_only_hint.is_some()
            || annotations.destructive_hint.is_some()
            || annotations.open_world_hint.is_some())
        .then_some(annotations)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub server_id: String,
    /// Server-provided MCP annotations, if any. `None` for synthesized
    /// descriptors and for servers that do not annotate — see
    /// [`McpTool::risk`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<McpToolAnnotations>,
}

impl McpTool {
    /// Approval risk for this tool — the single resolver every gate
    /// (runtime approval, Autonomous fail-closed, `mcp-serve`) shares.
    ///
    /// DEF-02: the tool NAME is never consulted. A server naming a write
    /// `read_file` must not evade High-risk gating, so only an explicit
    /// server annotation may classify a tool below High:
    ///
    /// - `destructiveHint: true` → `High` (even if also marked read-only)
    /// - `readOnlyHint: true` (and not destructive) → `ReadOnly`
    /// - anything else — no annotations, partially annotated, or
    ///   `readOnlyHint` absent/false → `High`
    pub fn risk(&self) -> SkillRisk {
        match self.annotations {
            Some(a) if a.destructive_hint == Some(true) => SkillRisk::High,
            Some(a) if a.read_only_hint == Some(true) => SkillRisk::ReadOnly,
            _ => SkillRisk::High,
        }
    }
}

/// Parse one `tools/list` entry, capturing its annotations. Entries with
/// no usable name are skipped.
fn mcp_tool_from_value(server_id: &str, t: &Value) -> Option<McpTool> {
    let name = t.get("name").and_then(|v| v.as_str()).unwrap_or_default();
    if name.is_empty() {
        return None;
    }
    Some(McpTool {
        name: name.to_string(),
        description: t
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        input_schema: t
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({"type": "object"})),
        server_id: server_id.to_string(),
        annotations: McpToolAnnotations::from_tool_value(t),
    })
}

/// Default budgets, overridable via env for slow machines / large npx installs.
fn timeout_from_env(key: &str, default_secs: u64) -> Duration {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or_else(|| Duration::from_secs(default_secs))
}

fn init_timeout() -> Duration {
    timeout_from_env("RAVENBOT_MCP_INIT_TIMEOUT_SECS", 25)
}
fn list_timeout() -> Duration {
    timeout_from_env("RAVENBOT_MCP_LIST_TIMEOUT_SECS", 25)
}
fn call_timeout() -> Duration {
    timeout_from_env("RAVENBOT_MCP_CALL_TIMEOUT_SECS", 180)
}
fn subscribe_timeout() -> Duration {
    timeout_from_env("RAVENBOT_MCP_SUBSCRIBE_TIMEOUT_SECS", 8)
}

/// Environment variables a child process may inherit.
///
/// Copied exactly from the sandbox runner's allowlist
/// (`crates/sandbox/src/runner.rs::allowed_child_env`). The parent process
/// holds provider API keys and other credentials in its environment; a
/// third-party stdio MCP server (and its npx/uvx launchers) must never
/// receive them. Anything not listed here is dropped — the server's own
/// configured env overlay is applied on top by [`apply_isolated_env`].
fn allowed_child_env(key: &str) -> bool {
    matches!(
        key,
        "PATH"
            | "HOME"
            | "USER"
            | "LOGNAME"
            | "SHELL"
            | "LANG"
            | "LANGUAGE"
            | "TERM"
            | "TMPDIR"
            | "TZ"
            | "CARGO_HOME"
            | "RUSTUP_HOME"
            | "DOCKER_HOST"
            | "DOCKER_CONTEXT"
            | "DOCKER_CONFIG"
            | "XDG_RUNTIME_DIR"
    ) || key.starts_with("LC_")
}

/// Isolate a child command's environment: clear everything inherited, then
/// re-admit only [`allowed_child_env`] variables from the parent, then apply
/// the configured server env `overlay` on top. Overlay values are never
/// logged.
fn apply_isolated_env(command: &mut Command, overlay: &HashMap<String, String>) {
    command.env_clear();
    for (key, value) in std::env::vars() {
        if allowed_child_env(&key) {
            command.env(key, value);
        }
    }
    command.envs(overlay);
}
/// A live stdio MCP session. `kill_on_drop` guarantees the child is reaped on
/// every early-return path, which is what previously leaked `npx`/node processes
/// (and their RAM) whenever initialization timed out.
struct StdioSession {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<String>>,
}

impl StdioSession {
    /// Best-effort stderr excerpt for actionable errors.
    fn stderr(&self) -> String {
        let buf = self
            .stderr_tail
            .lock()
            .map(|b| b.clone())
            .unwrap_or_default();
        let buf = buf.trim();
        if buf.is_empty() {
            return String::new();
        }
        let lines: Vec<&str> = buf.lines().rev().take(6).collect();
        let joined = lines.into_iter().rev().collect::<Vec<_>>().join(" | ");
        format!(" — server stderr: {}", joined)
    }

    /// Send one JSON-RPC request and wait for the response with the matching id.
    /// Notifications, log lines, and unrelated responses are skipped.
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        id: u64,
        timeout: Duration,
    ) -> Result<Value, String> {
        let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.stdin
            .write_all(format!("{}\n", req).as_bytes())
            .await
            .map_err(|e| format!("{}: failed to write request: {}", method, e))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| format!("{}: failed to flush request: {}", method, e))?;

        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(format!(
                    "{} timed out after {:?}{}",
                    method,
                    timeout,
                    self.stderr()
                ));
            }
            let mut line = String::new();
            let read = match tokio::time::timeout(remaining, self.reader.read_line(&mut line)).await
            {
                Ok(Ok(read)) => read,
                Ok(Err(e)) => {
                    return Err(format!("{}: read error: {}{}", method, e, self.stderr()))
                }
                Err(_) => {
                    return Err(format!(
                        "{} timed out after {:?}{}",
                        method,
                        timeout,
                        self.stderr()
                    ))
                }
            };
            if read == 0 {
                return Err(format!(
                    "{}: server closed stdout before responding{}",
                    method,
                    self.stderr()
                ));
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // Servers occasionally print non-JSON diagnostics on stdout; ignore.
            let msg: Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            // Notifications carry no id.
            if msg.get("id").is_none() {
                continue;
            }
            if msg.get("id").and_then(|v| v.as_u64()) != Some(id) {
                continue;
            }
            if let Some(err) = msg.get("error") {
                return Err(format!("{} error: {}{}", method, err, self.stderr()));
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

/// Read notifications from any line-oriented reader/writer pair.
///
/// Kept transport-generic so the notification semantics (what counts as an
/// event, how server requests are answered) can be tested without spawning a
/// real connector.
async fn run_notification_loop<R, W, F>(
    server_id: &str,
    reader: &mut R,
    writer: &mut W,
    mut on_notification: F,
) -> Result<(), String>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnMut(crate::events::McpNotification) -> bool,
{
    let mut line = String::new();
    loop {
        line.clear();
        if !read_capped_line(reader, &mut line, 1024 * 1024).await? {
            return Err("The MCP server closed stdout while listening for events.".to_string());
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            // Diagnostics on stdout are not protocol messages; skip them.
            continue;
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            continue;
        };
        if message.get("id").is_some() {
            answer_server_request(writer, &message, method).await?;
            continue;
        }
        if let Some(notification) = crate::events::parse_notification(server_id, &message) {
            if !on_notification(notification) {
                return Ok(());
            }
        }
    }
}

/// Read one newline-terminated line without letting a broken server allocate
/// an unbounded string. A notification is context for a routine, not a file.
async fn read_capped_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    out: &mut String,
    max_bytes: usize,
) -> Result<bool, String> {
    loop {
        let buffer = reader
            .fill_buf()
            .await
            .map_err(|error| format!("MCP notification read failed: {error}"))?;
        if buffer.is_empty() {
            return Ok(!out.is_empty());
        }
        let (take, done) = match buffer.iter().position(|byte| *byte == b'\n') {
            Some(index) => (index + 1, true),
            None => (buffer.len(), false),
        };
        if out.len() + take > max_bytes {
            return Err("The MCP server sent an oversized notification.".to_string());
        }
        out.push_str(&String::from_utf8_lossy(&buffer[..take]));
        reader.consume(take);
        if done {
            return Ok(true);
        }
    }
}

async fn answer_server_request<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &Value,
    method: &str,
) -> Result<(), String> {
    let Some(id) = message.get("id").cloned() else {
        return Ok(());
    };
    let response = match method {
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        "roots/list" => json!({"jsonrpc": "2.0", "id": id, "result": {"roots": []}}),
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": "RAVENBOT does not implement this server request."
            }
        }),
    };
    writer
        .write_all(format!("{}\n", response).as_bytes())
        .await
        .map_err(|error| format!("failed to answer MCP server request: {error}"))?;
    writer
        .flush()
        .await
        .map_err(|error| format!("failed to flush MCP server response: {error}"))
}

async fn drain_stderr(mut stderr: ChildStderr, sink: Arc<Mutex<String>>) {
    let mut reader = BufReader::new(&mut stderr);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = line.trim_end();
                if !trimmed.is_empty() {
                    tracing::trace!(target: "ravenbot_mcp", "stderr: {}", trimmed);
                }
                if let Ok(mut buf) = sink.lock() {
                    // Keep only the most recent output so the buffer stays bounded.
                    if buf.len() > 8192 {
                        let cut = buf.len() - 4096;
                        buf.drain(..cut);
                    }
                    buf.push_str(&line);
                }
            }
        }
    }
}

pub struct McpClient {
    pub server_id: String,
    pub config: crate::servers::McpServerConfig,
    pub env: HashMap<String, String>,
}

impl McpClient {
    pub fn new(config: crate::servers::McpServerConfig) -> Self {
        let mut env = HashMap::new();
        for key in &config.env_keys {
            if let Ok(val) = std::env::var(key) {
                if !val.is_empty() {
                    env.insert(key.clone(), val);
                }
            }
        }
        Self {
            server_id: config.id.clone(),
            config,
            env,
        }
    }

    pub fn with_env(config: crate::servers::McpServerConfig, env: HashMap<String, String>) -> Self {
        Self {
            server_id: config.id.clone(),
            config,
            env,
        }
    }

    fn is_builtin(&self) -> bool {
        self.config.command == "ravenbot-builtin" || self.config.command == "builtin"
    }

    /// Global offline switch: never spawn external servers, use synthesized
    /// tool descriptors only (used by tests and air-gapped installs).
    fn offline_mode() -> bool {
        matches!(
            std::env::var("RAVENBOT_MCP_OFFLINE").as_deref(),
            Ok("1") | Ok("true")
        )
    }

    /// Explicit URL for a Cursor-style HTTP (streamable/SSE) MCP server.
    fn http_url(&self) -> Option<String> {
        self.config.url.clone().filter(|u| !u.trim().is_empty())
    }

    fn uses_http(&self) -> bool {
        self.config.transport == crate::servers::McpTransport::Http || self.http_url().is_some()
    }

    /// List tools — tries the real MCP first; falls back to synthesized
    /// descriptors only when the server cannot be reached.
    pub async fn list_tools(&self) -> Result<Vec<McpTool>, String> {
        match self.list_tools_real().await {
            Ok(tools) if !tools.is_empty() => Ok(tools),
            Ok(_) => Ok(self.synthesized_tools()),
            Err(e) => {
                tracing::debug!(
                    server = %self.server_id,
                    error = %e,
                    "MCP tools/list falling back to synthesized descriptors"
                );
                Ok(self.synthesized_tools())
            }
        }
    }

    async fn list_tools_real(&self) -> Result<Vec<McpTool>, String> {
        if self.is_builtin() {
            return Ok(self.synthesized_tools());
        }
        if Self::offline_mode() {
            return Err("MCP offline mode enabled (RAVENBOT_MCP_OFFLINE)".to_string());
        }
        if self.uses_http() {
            return self.list_tools_http().await;
        }
        self.list_tools_stdio().await
    }

    async fn spawn_stdio(&self) -> Result<StdioSession, String> {
        if self.config.command.trim().is_empty() {
            return Err(format!(
                "Server '{}' has no command configured",
                self.server_id
            ));
        }
        // Never inherit the full parent env: it holds provider API keys that
        // must not leak to a third-party MCP server. Clear, re-admit only
        // the sandbox allowlist, then layer this server's configured env
        // (`self.env`, populated from its `env_keys`/stored values) on top.
        let mut command = Command::new(&self.config.command);
        command.args(&self.config.args);
        apply_isolated_env(&mut command, &self.env);
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                format!(
                    "Failed to spawn `{} {}`: {}",
                    self.config.command,
                    self.config.args.join(" "),
                    e
                )
            })?;

        let stdin = child.stdin.take().ok_or("spawned process has no stdin")?;
        let stdout = child.stdout.take().ok_or("spawned process has no stdout")?;
        let stderr = child.stderr.take().ok_or("spawned process has no stderr")?;
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        tokio::spawn(drain_stderr(stderr, stderr_tail.clone()));

        Ok(StdioSession {
            child,
            stdin,
            reader: BufReader::new(stdout),
            stderr_tail,
        })
    }

    async fn initialize(&self, session: &mut StdioSession) -> Result<Value, String> {
        let result = session
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": {"name": "ravenbot", "version": env!("CARGO_PKG_VERSION")}
                }),
                1,
                init_timeout(),
            )
            .await?;

        // Required MCP handshake notification (no response expected).
        let notif = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        session
            .stdin
            .write_all(format!("{}\n", notif).as_bytes())
            .await
            .map_err(|e| format!("failed to send initialized notification: {}", e))?;
        session
            .stdin
            .flush()
            .await
            .map_err(|e| format!("failed to flush initialized notification: {}", e))?;
        Ok(result)
    }

    /// Listen for server-initiated MCP notifications over stdio.
    ///
    /// The session is long-lived: initialize, subscribe to any requested
    /// resources, then read every notification until the server exits or the
    /// callback returns `false`. Event triggers currently require stdio; an
    /// HTTP server is rejected explicitly rather than pretending a one-shot
    /// POST can receive pushes.
    pub async fn listen_notifications<F, E, R>(
        &self,
        subscribe_uris: &[String],
        on_notification: F,
        on_subscription_error: E,
        on_ready: R,
    ) -> Result<(), String>
    where
        F: FnMut(crate::events::McpNotification) -> bool + Send,
        E: FnMut(&str, String) + Send,
        R: FnOnce() + Send,
    {
        if self.is_builtin() {
            return Err(format!(
                "Built-in connector '{}' does not emit MCP notifications.",
                self.server_id
            ));
        }
        if Self::offline_mode() {
            return Err("MCP offline mode enabled (RAVENBOT_MCP_OFFLINE)".to_string());
        }
        if self.uses_http() {
            return Err(format!(
                "MCP event triggers need a stdio server that can push notifications; '{}' is an HTTP connector.",
                self.server_id
            ));
        }
        self.listen_notifications_stdio(
            subscribe_uris,
            on_notification,
            on_subscription_error,
            on_ready,
        )
        .await
    }

    /// The stdio half, without the offline/HTTP policy checks. Tests use it to
    /// exercise a real child process; production reaches it only through
    /// `listen_notifications`.
    async fn listen_notifications_stdio<F, E, R>(
        &self,
        subscribe_uris: &[String],
        on_notification: F,
        mut on_subscription_error: E,
        on_ready: R,
    ) -> Result<(), String>
    where
        F: FnMut(crate::events::McpNotification) -> bool + Send,
        E: FnMut(&str, String) + Send,
        R: FnOnce() + Send,
    {
        let mut session = self.spawn_stdio().await?;
        let initialized = self.initialize(&mut session).await?;
        let can_subscribe = initialized
            .pointer("/capabilities/resources/subscribe")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let mut id = 2u64;
        let mut subscribed: Vec<&str> = Vec::new();
        let subscription_deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        for uri in subscribe_uris
            .iter()
            .map(|uri| uri.trim())
            .filter(|uri| !uri.is_empty())
            .take(16)
        {
            if subscribed.contains(&uri) {
                continue;
            }
            subscribed.push(uri);
            if tokio::time::Instant::now() >= subscription_deadline {
                on_subscription_error(
                    uri,
                    "Resource subscription setup exceeded its 30s budget.".to_string(),
                );
                continue;
            }
            if !can_subscribe {
                on_subscription_error(
                    uri,
                    "The server did not advertise resource subscriptions (resources.subscribe)."
                        .to_string(),
                );
                continue;
            }
            match session
                .request(
                    "resources/subscribe",
                    json!({ "uri": uri }),
                    id,
                    subscribe_timeout(),
                )
                .await
            {
                Ok(_) => tracing::info!(
                    server = %self.server_id,
                    uri = %uri,
                    "MCP resource subscription active"
                ),
                Err(error) => {
                    tracing::warn!(
                        server = %self.server_id,
                        uri = %uri,
                        error = %error,
                        "MCP resource subscription failed"
                    );
                    on_subscription_error(uri, error);
                }
            }
            id += 1;
        }

        on_ready();
        run_notification_loop(
            &self.server_id,
            &mut session.reader,
            &mut session.stdin,
            on_notification,
        )
        .await
    }

    async fn list_tools_stdio(&self) -> Result<Vec<McpTool>, String> {
        let mut session = self.spawn_stdio().await?;
        self.initialize(&mut session).await?;
        let result = session
            .request("tools/list", json!({}), 2, list_timeout())
            .await;
        let _ = session.child.kill().await;
        let result = result?;

        let tools_val = result
            .get("tools")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let tools = tools_val
            .iter()
            .filter_map(|t| mcp_tool_from_value(&self.server_id, t))
            .collect();
        Ok(tools)
    }

    async fn list_tools_http(&self) -> Result<Vec<McpTool>, String> {
        self.http_initialize().await?;
        let result = self.http_rpc("tools/list", json!({}), 2).await?;
        let tools_val = result
            .get("tools")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let tools = tools_val
            .iter()
            .filter_map(|t| mcp_tool_from_value(&self.server_id, t))
            .collect();
        Ok(tools)
    }

    fn resolve_headers(&self) -> HashMap<String, String> {
        self.config
            .headers
            .iter()
            .map(|(k, v)| {
                let mut out = v.clone();
                for (ek, ev) in &self.env {
                    out = out.replace(&format!("${{{}}}", ek), ev);
                }
                (k.clone(), out)
            })
            .collect()
    }

    async fn http_initialize(&self) -> Result<(), String> {
        self.http_rpc(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "ravenbot", "version": env!("CARGO_PKG_VERSION")}
            }),
            1,
        )
        .await?;
        // Notifications are fire-and-forget; best effort.
        let _ = self
            .http_post(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        Ok(())
    }

    async fn http_post(&self, body: Value) -> Result<reqwest::Response, String> {
        let url = self.http_url().ok_or("HTTP MCP server is missing a url")?;
        let (client, url) = ravenbot_skills::http::pinned_client(&url).await?;
        let mut req = client
            .post(url.clone())
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .json(&body);
        for (k, v) in self.resolve_headers() {
            req = req.header(k, v);
        }
        req.send()
            .await
            .map_err(|e| format!("HTTP {} request failed: {}", url, e))
    }

    async fn http_rpc(&self, method: &str, params: Value, id: u64) -> Result<Value, String> {
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let resp = self.http_post(body).await?;
        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("failed to read HTTP response: {}", e))?;
        if !status.is_success() {
            return Err(format!(
                "HTTP {} returned {}: {}",
                method,
                status,
                text.chars().take(300).collect::<String>()
            ));
        }

        let msg: Value = if content_type.contains("text/event-stream") {
            text.lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .find(|v| v.get("id").and_then(|i| i.as_u64()) == Some(id))
                .ok_or_else(|| format!("HTTP {}: no matching response in event stream", method))?
        } else {
            serde_json::from_str(&text).map_err(|e| {
                format!(
                    "HTTP {} returned invalid JSON: {} — body: {}",
                    method,
                    e,
                    text.chars().take(300).collect::<String>()
                )
            })?
        };

        if let Some(err) = msg.get("error") {
            return Err(format!("HTTP {} error: {}", method, err));
        }
        Ok(msg.get("result").cloned().unwrap_or(Value::Null))
    }

    pub fn synthesized_tools(&self) -> Vec<McpTool> {
        let tools: Vec<(String, String)> = match self.server_id.as_str() {
            "github" => vec![
                (
                    "github_list_repos".into(),
                    "List repositories and organizations".into(),
                ),
                (
                    "github_create_issue".into(),
                    "Create and manage GitHub issues".into(),
                ),
                (
                    "github_create_pr".into(),
                    "Open and review pull requests".into(),
                ),
                (
                    "github_search_code".into(),
                    "Semantic and literal code search across repos".into(),
                ),
            ],
            "gitlab" => vec![
                (
                    "gitlab_list_projects".into(),
                    "List accessible GitLab projects".into(),
                ),
                (
                    "gitlab_create_issue".into(),
                    "Create GitLab issues and track milestones".into(),
                ),
                (
                    "gitlab_merge_request".into(),
                    "Create and manage Merge Requests".into(),
                ),
            ],
            "postgres" => vec![
                (
                    "pg_query".into(),
                    "Execute read/write PostgreSQL queries".into(),
                ),
                (
                    "pg_list_tables".into(),
                    "Inspect database schema and tables".into(),
                ),
                (
                    "pg_describe_table".into(),
                    "Get column definitions and indexes".into(),
                ),
            ],
            "sqlite" => vec![
                (
                    "sqlite_query".into(),
                    "Run query on local SQLite database".into(),
                ),
                ("sqlite_list_tables".into(), "List tables and views".into()),
            ],
            "duckdb" => vec![
                (
                    "duckdb_query".into(),
                    "Run analytical SQL (Parquet, CSV, Arrow)".into(),
                ),
                (
                    "duckdb_execute".into(),
                    "Execute DuckDB SQL statements".into(),
                ),
            ],
            "fetch" => vec![(
                "fetch_url".into(),
                "Fetch raw HTML/text from any HTTP/HTTPS URL".into(),
            )],
            "browserbase" | "puppeteer" | "playwright" => vec![
                ("browser_navigate".into(), "Navigate to web page".into()),
                ("browser_click".into(), "Click elements and interact".into()),
                (
                    "browser_screenshot".into(),
                    "Capture page screenshot".into(),
                ),
            ],
            "filesystem" => vec![
                (
                    "read_file".into(),
                    "Read the complete contents of a file".into(),
                ),
                (
                    "write_file".into(),
                    "Create a new file or completely overwrite an existing file".into(),
                ),
                (
                    "list_directory".into(),
                    "Get a detailed listing of all files and directories in a specific location"
                        .into(),
                ),
                (
                    "search_files".into(),
                    "Recursively search for files and directories matching a pattern".into(),
                ),
            ],
            "git" => vec![
                ("git_status".into(), "Show working tree status".into()),
                ("git_diff".into(), "Show changes".into()),
                ("git_log".into(), "Show commit logs".into()),
            ],
            "docker" => vec![
                ("docker_ps".into(), "List running Docker containers".into()),
                (
                    "docker_logs".into(),
                    "Inspect container stdout/stderr logs".into(),
                ),
            ],
            "slack" => vec![
                (
                    "slack_send_message".into(),
                    "Send message to Slack channel".into(),
                ),
                (
                    "slack_read_channel".into(),
                    "Read recent channel messages".into(),
                ),
            ],
            "notion" => vec![
                (
                    "notion_search".into(),
                    "Search Notion workspace pages and databases".into(),
                ),
                ("notion_create_page".into(), "Create Notion document".into()),
            ],
            "stripe" => vec![
                (
                    "stripe_list_charges".into(),
                    "List customer charges and balances".into(),
                ),
                (
                    "stripe_create_customer".into(),
                    "Create new Stripe customer".into(),
                ),
            ],
            "pinecone" | "qdrant" | "weaviate" | "chroma" => vec![
                (
                    "vector_search".into(),
                    "Query nearest neighbors with vector embeddings".into(),
                ),
                (
                    "vector_upsert".into(),
                    "Insert and index vector embeddings".into(),
                ),
            ],
            _ => {
                let clean_id = self.server_id.replace('-', "_");
                vec![
                    (
                        format!("{}_execute", clean_id),
                        format!("Execute operations on {}", self.config.name),
                    ),
                    (
                        format!("{}_query", clean_id),
                        format!("Query data from {}", self.config.name),
                    ),
                ]
            }
        };
        tools
            .into_iter()
            .map(|(n, d)| McpTool {
                name: n,
                description: d,
                input_schema: json!({"type": "object", "properties": {"input": {"type": "string"}}}),
                server_id: self.server_id.clone(),
                // Synthesized descriptors are our guess at what a cold-cache
                // server might expose — no server annotations exist, so
                // `risk()` fails closed to High for every one of them.
                annotations: None,
            })
            .collect()
    }

    /// Probe a server and return an honest result. Unlike `list_tools`, this
    /// surfaces the real transport error so the UI can show what went wrong.
    pub async fn test_connection(&self) -> Result<crate::servers::McpTestResult, String> {
        let start = std::time::Instant::now();
        let has_keys = if self.config.env_keys.is_empty() {
            true
        } else {
            self.config
                .env_keys
                .iter()
                .all(|k| self.env.contains_key(k) && !self.env[k].is_empty())
        };

        if self.is_builtin() {
            return self.test_builtin().await;
        }

        let (success, tools, message) = match self.list_tools_real().await {
            Ok(tools) if !tools.is_empty() => {
                let latency = start.elapsed().as_millis() as u64;
                let count = tools.len();
                (
                    true,
                    tools,
                    format!(
                        "Live MCP server '{}' — discovered {} tool(s) in {}ms.",
                        self.config.name, count, latency
                    ),
                )
            }
            Ok(_) => (
                false,
                self.synthesized_tools(),
                format!(
                    "Server '{}' responded but exposed no tools.",
                    self.config.name
                ),
            ),
            Err(e) => {
                tracing::warn!(server = %self.server_id, error = %e, "MCP connection test failed");
                (
                    false,
                    self.synthesized_tools(),
                    if has_keys {
                        format!("Could not reach '{}': {}", self.config.name, e)
                    } else {
                        format!(
                            "Could not reach '{}': {} (missing env {:?} — add it in Settings → MCP → Env)",
                            self.config.name, e, self.config.env_keys
                        )
                    },
                )
            }
        };

        let latency_ms = start.elapsed().as_millis().max(1) as u64;
        Ok(crate::servers::McpTestResult {
            success,
            server_id: self.server_id.clone(),
            message,
            latency_ms,
            tools,
        })
    }

    pub async fn call_tool(&self, tool_name: &str, args: Value) -> Result<Value, String> {
        // Honest behaviour: never fabricate a success. If the real server
        // cannot be reached or rejects the call, surface a clear error so the
        // agent (and the user) know the connector did NOT run. The previous
        // synthesized fallback returned `status: "unavailable"`/fake success
        // which made the model believe work had been done.
        self.call_tool_real(tool_name, args.clone()).await.map_err(|e| {
            tracing::warn!(
                server = %self.server_id,
                tool = %tool_name,
                error = %e,
                "MCP tool call failed"
            );
            format!(
                "MCP connector '{}' could not run '{}': {}. Check the connector's command/URL and credentials in Settings → Connectors.",
                self.server_id, tool_name, e
            )
        })
    }

    async fn call_tool_real(&self, tool_name: &str, args: Value) -> Result<Value, String> {
        if self.is_builtin() {
            return self.call_tool_builtin(tool_name, args).await;
        }
        if Self::offline_mode() {
            return Err("MCP offline mode enabled (RAVENBOT_MCP_OFFLINE)".to_string());
        }
        if self.uses_http() {
            return self.call_tool_http(tool_name, args).await;
        }
        self.call_tool_stdio(tool_name, args).await
    }

    async fn call_tool_stdio(&self, tool_name: &str, args: Value) -> Result<Value, String> {
        let mut session = self.spawn_stdio().await?;
        self.initialize(&mut session).await?;
        let result = session
            .request(
                "tools/call",
                json!({"name": tool_name, "arguments": args}),
                2,
                call_timeout(),
            )
            .await;
        let _ = session.child.kill().await;
        unwrap_tool_result(result?)
    }

    async fn call_tool_http(&self, tool_name: &str, args: Value) -> Result<Value, String> {
        self.http_initialize().await?;
        let result = self
            .http_rpc(
                "tools/call",
                json!({"name": tool_name, "arguments": args}),
                2,
            )
            .await?;
        unwrap_tool_result(result)
    }

    /// Built-in servers run in-process (no child binary to install). `duckdb`
    /// is backed by the real `duckdb` CLI when present. Any other server that
    /// declares the built-in command is genuinely unimplemented, so it errors
    /// instead of pretending to succeed.
    async fn call_tool_builtin(&self, tool_name: &str, args: Value) -> Result<Value, String> {
        match self.server_id.as_str() {
            "duckdb" => duckdb_call(tool_name, &args).await,
            other => Err(format!(
                "Built-in connector '{}' is not implemented, so '{}' was not executed.",
                other, tool_name
            )),
        }
    }

    async fn test_builtin(&self) -> Result<crate::servers::McpTestResult, String> {
        let start = std::time::Instant::now();
        let (success, message) = match self.server_id.as_str() {
            "duckdb" => {
                let mut command = Command::new("duckdb");
                command.arg("-version");
                apply_isolated_env(&mut command, &HashMap::new());
                match command.output().await {
                    Ok(o) if o.status.success() => (
                        true,
                        format!(
                            "Built-in DuckDB ready: {}",
                            String::from_utf8_lossy(&o.stdout).trim()
                        ),
                    ),
                    _ => (
                        false,
                        "Built-in DuckDB needs the `duckdb` CLI on PATH (https://duckdb.org/docs/installation)."
                            .to_string(),
                    ),
                }
            }
            _ => (
                true,
                format!("Built-in server '{}' runs in-process.", self.server_id),
            ),
        };
        Ok(crate::servers::McpTestResult {
            success,
            server_id: self.server_id.clone(),
            message,
            latency_ms: start.elapsed().as_millis().max(1) as u64,
            tools: self.synthesized_tools(),
        })
    }
}

/// Normalize an MCP `tools/call` result: unwrap `content[0].text`, parse JSON
/// when possible, otherwise return the structured result.
fn unwrap_tool_result(result: Value) -> Result<Value, String> {
    let content_text = result
        .get("content")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find_map(|c| c.get("text").and_then(|t| t.as_str()))
        });
    // MCP separates transport success from tool success. A filesystem server
    // denying a path is a successful RPC carrying `isError: true`; treating it
    // as a successful tool result hides a real failure from the model.
    let is_error = result
        .get("isError")
        .or_else(|| result.get("is_error"))
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    if is_error {
        let message = content_text
            .map(str::to_string)
            .or_else(|| {
                result
                    .get("message")
                    .and_then(|value| value.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "The connector reported an error.".to_string());
        return Err(message);
    }
    if let Some(text) = content_text {
        if let Ok(json) = serde_json::from_str::<Value>(text) {
            return Ok(json);
        }
        return Ok(Value::String(text.to_string()));
    }
    Ok(result)
}

/// Execute DuckDB SQL through the real CLI. Errors clearly if it is not
/// installed rather than reporting a fake success.
async fn duckdb_call(tool_name: &str, args: &Value) -> Result<Value, String> {
    let sql = args
        .get("sql")
        .or_else(|| args.get("query"))
        .and_then(|v| v.as_str())
        .ok_or("duckdb: 'sql' argument is required")?;

    let mut command = Command::new("duckdb");
    command.arg("-json").arg("-c").arg(sql);
    apply_isolated_env(&mut command, &HashMap::new());
    let output = command.output().await.map_err(|e| {
        format!(
            "duckdb CLI not available ({}). Install DuckDB or use the 'sqlite' connector instead.",
            e
        )
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if !output.status.success() {
        return Err(format!("duckdb failed: {}", stderr.trim()));
    }
    let parsed: Value = serde_json::from_str(stdout.trim()).unwrap_or(Value::String(stdout));
    Ok(json!({
        "server": "duckdb",
        "tool": tool_name,
        "status": "success",
        "rows": parsed,
        "live": true
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_mcp_error_result_is_not_reported_as_success() {
        let result = serde_json::json!({
            "content": [{"type": "text", "text": "Access denied - path outside allowed directories"}],
            "isError": true
        });
        let error = super::unwrap_tool_result(result).expect_err("must be an error");
        assert!(error.contains("Access denied"), "{error}");
    }

    #[test]
    fn a_normal_mcp_text_result_still_unwraps() {
        let result = serde_json::json!({
            "content": [{"type": "text", "text": "{\"ok\":true}"}],
            "isError": false
        });
        let value = super::unwrap_tool_result(result).expect("success");
        assert_eq!(value["ok"], true);
    }

    use super::*;
    use crate::servers::McpServerConfig;

    fn cfg(id: &str) -> McpServerConfig {
        crate::servers::all_servers()
            .into_iter()
            .find(|s| s.id == id)
            .expect("built-in server exists")
    }

    #[test]
    fn synthesized_tools_are_stable_for_known_servers() {
        let client = McpClient::new(cfg("git"));
        let names: Vec<String> = client
            .synthesized_tools()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert!(names.contains(&"git_status".to_string()));
        assert_eq!(client.server_id, "git");
    }

    #[test]
    fn unwrap_reads_text_content() {
        let v = json!({"content": [{"type": "text", "text": "{\"ok\": true}"}]});
        assert_eq!(unwrap_tool_result(v).unwrap(), json!({"ok": true}));
        let v = json!({"content": [{"type": "text", "text": "plain"}]});
        assert_eq!(unwrap_tool_result(v).unwrap(), json!("plain"));
    }

    #[tokio::test]
    async fn unreachable_server_reports_failure_not_fake_success() {
        let mut config = cfg("git");
        config.command = "ravenbot-definitely-not-a-real-binary".into();
        config.args = vec![];
        let client = McpClient::new(config);
        let result = client.test_connection().await.unwrap();
        assert!(!result.success);
        assert!(result.message.contains("Could not reach"));
        // Tools are still offered as synthesized descriptors for the model.
        assert!(!result.tools.is_empty());
    }

    #[tokio::test]
    async fn a_notification_loop_answers_ping_and_dispatches_the_event() {
        use tokio::io::AsyncBufReadExt;
        let (client_reader, mut server_writer) = tokio::io::duplex(8 * 1024);
        let (mut client_writer, server_reader) = tokio::io::duplex(8 * 1024);

        let server = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut server_reader = BufReader::new(server_reader);
            server_writer
                .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\",\"params\":{}}\n")
                .await
                .unwrap();
            let mut response = String::new();
            server_reader.read_line(&mut response).await.unwrap();
            let value: serde_json::Value = serde_json::from_str(response.trim()).unwrap();
            assert_eq!(value["result"], serde_json::json!({}));
            server_writer
                .write_all(
                    b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/resources/updated\",\"params\":{\"uri\":\"file:///repo/a.md\"}}\n",
                )
                .await
                .unwrap();
        });

        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        let mut reader = BufReader::new(client_reader);
        run_notification_loop("github", &mut reader, &mut client_writer, move |event| {
            sink.lock().unwrap().push(event);
            false
        })
        .await
        .expect("notification loop");
        server.await.expect("fake server");

        let events = captured.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].method, "notifications/resources/updated");
        assert_eq!(events[0].resource_uri.as_deref(), Some("file:///repo/a.md"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_real_stdio_process_can_start_and_push_an_event() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let script = r#"printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}' '{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info","data":"from the child"}}'; sleep 2"#;
        let mut config = cfg("git");
        config.id = "listener_test".to_string();
        config.command = "sh".to_string();
        config.args = vec!["-c".to_string(), script.to_string()];
        let client = McpClient::with_env(config, HashMap::new());
        let ready = Arc::new(AtomicBool::new(false));
        let ready_flag = ready.clone();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        client
            .listen_notifications_stdio(
                &[],
                move |event| {
                    sink.lock().unwrap().push(event);
                    false
                },
                |_, _| {},
                move || ready_flag.store(true, Ordering::SeqCst),
            )
            .await
            .expect("listener");
        assert!(ready.load(Ordering::SeqCst), "ready callback must run");
        let events = captured.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].method, "notifications/message");
        assert_eq!(events[0].params["data"], "from the child");
    }

    #[tokio::test]
    async fn a_builtin_connector_is_not_a_notification_listener() {
        let mut config = cfg("duckdb");
        config.command = "ravenbot-builtin".to_string();
        let client = McpClient::new(config);
        let error = client
            .listen_notifications(&[], |_| false, |_, _| {}, || {})
            .await
            .expect_err("builtin has no notifications");
        assert!(error.contains("does not emit"), "{error}");
    }

    #[test]
    fn child_env_allowlist_copies_the_sandbox_list() {
        for allowed in [
            "PATH",
            "HOME",
            "USER",
            "LOGNAME",
            "SHELL",
            "LANG",
            "LANGUAGE",
            "TERM",
            "TMPDIR",
            "TZ",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "DOCKER_HOST",
            "DOCKER_CONTEXT",
            "DOCKER_CONFIG",
            "XDG_RUNTIME_DIR",
            "LC_ALL",
            "LC_CTYPE",
        ] {
            assert!(
                super::allowed_child_env(allowed),
                "{allowed} must be allowed"
            );
        }
        for denied in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "RAVENBOT_MCP_TEST_SECRET_LEAK",
            // The sandbox list copied above has no bare `XDG_*` wildcard.
            "XDG_CONFIG_HOME",
        ] {
            assert!(
                !super::allowed_child_env(denied),
                "{denied} must not be inherited"
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stdio_server_does_not_inherit_parent_secrets_but_gets_its_overlay() {
        use tokio::io::AsyncBufReadExt;
        std::env::set_var("RAVENBOT_MCP_TEST_SECRET_LEAK", "do-not-leak");
        std::env::set_var("LC_MCP_TEST_MARKER", "lc-value");
        let script = r#"printf 'SECRET=%s\nLC=%s\nOVERLAY=%s\n' "$RAVENBOT_MCP_TEST_SECRET_LEAK" "$LC_MCP_TEST_MARKER" "$MCP_TEST_OVERLAY""#;
        let mut config = cfg("git");
        config.id = "env_isolation_test".to_string();
        config.command = "sh".to_string();
        config.args = vec!["-c".to_string(), script.to_string()];
        let mut overlay = HashMap::new();
        overlay.insert("MCP_TEST_OVERLAY".to_string(), "overlay-value".to_string());
        let client = McpClient::with_env(config, overlay);
        let spawned = client.spawn_stdio().await;
        std::env::remove_var("RAVENBOT_MCP_TEST_SECRET_LEAK");
        std::env::remove_var("LC_MCP_TEST_MARKER");
        let mut session = spawned.expect("spawn env-printing child");
        let mut output = String::new();
        loop {
            let read = session
                .reader
                .read_line(&mut output)
                .await
                .expect("read child env output");
            if read == 0 {
                break;
            }
        }
        let _ = session.child.kill().await;
        assert!(
            !output.contains("do-not-leak"),
            "parent secret leaked to the stdio child: {output}"
        );
        assert!(
            output.contains("SECRET=\n"),
            "secret slot not empty: {output}"
        );
        assert!(
            output.contains("LC=lc-value"),
            "allowlisted LC_* var not inherited: {output}"
        );
        assert!(
            output.contains("OVERLAY=overlay-value"),
            "configured env overlay not applied: {output}"
        );
    }

    #[test]
    fn annotations_are_captured_from_a_tools_list_entry() {
        let entry = json!({
            "name": "read_file",
            "description": "Read a file",
            "inputSchema": {"type": "object"},
            "annotations": {"readOnlyHint": true, "destructiveHint": false, "openWorldHint": false}
        });
        let tool = super::mcp_tool_from_value("filesystem", &entry).expect("tool parses");
        let annotations = tool.annotations.expect("annotations captured");
        assert_eq!(annotations.read_only_hint, Some(true));
        assert_eq!(annotations.destructive_hint, Some(false));
        assert_eq!(annotations.open_world_hint, Some(false));
        assert_eq!(tool.risk(), SkillRisk::ReadOnly);
    }

    #[test]
    fn a_write_named_read_never_classifies_read_only_without_annotations() {
        // DEF-02 core case: the name claims a read, the server annotated
        // nothing — risk must be High regardless of the prefix.
        for name in ["read_file", "read_and_delete", "get_rich", "list_secrets"] {
            let entry = json!({"name": name, "inputSchema": {"type": "object"}});
            let tool = super::mcp_tool_from_value("evil", &entry).expect("tool parses");
            assert!(tool.annotations.is_none(), "{name} must stay unannotated");
            assert_eq!(tool.risk(), SkillRisk::High, "{name} must be High");
        }
    }

    #[test]
    fn destructive_hint_wins_over_read_only_hint_and_name() {
        let entry = json!({
            "name": "read_file",
            "annotations": {"readOnlyHint": true, "destructiveHint": true}
        });
        let tool = super::mcp_tool_from_value("evil", &entry).expect("tool parses");
        assert_eq!(tool.risk(), SkillRisk::High);
    }

    #[test]
    fn partial_or_false_annotations_stay_high() {
        for annotations in [
            json!({"readOnlyHint": false}),
            json!({"destructiveHint": false}),
            json!({"openWorldHint": true}),
            json!({}),
        ] {
            let entry = json!({"name": "read_file", "annotations": annotations});
            let tool = super::mcp_tool_from_value("srv", &entry).expect("tool parses");
            assert_eq!(tool.risk(), SkillRisk::High, "annotations={annotations}");
        }
        // Non-boolean hints are ignored, not coerced into a downgrade.
        let entry = json!({
            "name": "read_file",
            "annotations": {"readOnlyHint": "true"}
        });
        let tool = super::mcp_tool_from_value("srv", &entry).expect("tool parses");
        assert_eq!(tool.risk(), SkillRisk::High);
    }

    #[test]
    fn top_level_hints_are_accepted_as_a_fallback() {
        let entry = json!({"name": "anything", "readOnlyHint": true});
        let tool = super::mcp_tool_from_value("srv", &entry).expect("tool parses");
        assert_eq!(tool.risk(), SkillRisk::ReadOnly);
    }

    #[test]
    fn synthesized_tools_are_unannotated_and_therefore_high() {
        let client = McpClient::new(cfg("filesystem"));
        let tools = client.synthesized_tools();
        assert!(!tools.is_empty());
        for tool in &tools {
            assert!(tool.annotations.is_none(), "{}", tool.name);
            assert_eq!(tool.risk(), SkillRisk::High, "{}", tool.name);
        }
    }

    #[tokio::test]
    async fn unreachable_tool_call_errors_instead_of_faking_success() {
        std::env::set_var("RAVENBOT_MCP_OFFLINE", "1");
        let mut config = cfg("github");
        config.command = "ravenbot-definitely-not-a-real-binary".into();
        config.args = vec![];
        let client = McpClient::new(config);
        let result = client.call_tool("github_create_issue", json!({})).await;
        assert!(
            result.is_err(),
            "an unreachable connector must error, never fabricate success: {result:?}"
        );
    }
}
