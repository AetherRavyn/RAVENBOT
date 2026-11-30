//! Skill trait and types

use async_trait::async_trait;
use ravenbot_core::Permission;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;
use uuid::Uuid;

/// Errors from skill execution
#[derive(Error, Debug)]
pub enum SkillError {
    #[error("Permission denied: {0}")]
    PermissionDenied(String),
    #[error("Execution error: {0}")]
    Execution(String),
    #[error("Invalid arguments: {0}")]
    InvalidArguments(String),
    #[error("Network error: {0}")]
    Network(String),
    #[error("IO error: {0}")]
    Io(String),
}

/// Result of a skill execution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillResult {
    /// Whether the execution was successful
    pub success: bool,
    /// Output or result data
    pub output: serde_json::Value,
    /// Optional error message
    pub error: Option<String>,
}

impl SkillResult {
    /// Create a successful result
    pub fn success(output: serde_json::Value) -> Self {
        Self {
            success: true,
            output,
            error: None,
        }
    }

    /// Create a failure result
    pub fn failure(error: impl Into<String>) -> Self {
        let error = error.into();
        Self {
            success: false,
            output: serde_json::json!({ "error": &error }),
            error: Some(error),
        }
    }
}

/// A resolved project task, bound to the manifest/recipe snapshot that was
/// classified before execution. The runner re-resolves and compares this value
/// so a card can never authorize a different script after a concurrent edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPreview {
    pub command: String,
    pub cwd: std::path::PathBuf,
    pub fingerprint: String,
    pub definition: String,
    pub ambiguous: Option<String>,
    pub unverifiable: Option<String>,
}

/// Context for skill execution
pub struct SkillContext {
    /// Bot ID executing the skill
    pub bot_id: Uuid,
    /// Run ID for this execution
    pub run_id: Uuid,
    /// Thread ID for conversation context
    pub thread_id: Uuid,
    /// Isolation tier the bot runs under (drives shell/process sandboxing).
    pub sandbox_tier: ravenbot_core::SandboxTier,
    /// Project folders this run is allowed to work in. The first is the cwd.
    pub working_dirs: Vec<std::path::PathBuf>,
    /// Whether paths must stay inside `working_dirs`.
    ///
    /// True whenever folders are configured, so an office run is confined even
    /// if every root has since been deleted. It can also be set with no roots
    /// at all, which denies every path — the fail-closed answer to "this run
    /// should be confined but nobody worked out where".
    pub confined: bool,
    /// Per-agent network grant. None means unrestricted (the legacy default);
    /// Some(list) means only those domains/subdomains. Some(empty) denies all.
    pub network_domains: Option<Vec<String>>,
    /// Whether unrestricted agents may reach localhost/private hosts. Explicit
    /// domain grants always win.
    pub allow_private_network: bool,
    /// OpenAI credential resolved from the owner's provider settings.
    ///
    /// Skills that call an OpenAI endpoint (Whisper transcription, image
    /// generation) receive it here instead of reaching into process env. Never
    /// serialized or logged; `None` keeps the environment fallback.
    pub openai_api_key: Option<String>,
    /// The application database, for tools that need to persist a row.
    ///
    /// `None` is the default for tests and for callers that deliberately do
    /// not attach storage; such tools fail with a clear message instead of
    /// reaching for a global path. The production runtime attaches its pool.
    pub db: Option<sqlx::SqlitePool>,
    /// This exact tool call received critical human approval. It permits one
    /// scoped destructive shell/task operation; forbidden machine/root actions
    /// remain blocked. Never inherit this flag into another call.
    pub critical_approved: bool,
    /// Resolved task command for this exact `task_runner` call, if any.
    pub task_preview: Option<TaskPreview>,
    /// Whether this exact call runs under the office Autonomous policy.
    pub autonomous: bool,
}

impl SkillContext {
    /// Context for a bot with an explicit sandbox tier.
    pub fn new(
        bot_id: Uuid,
        run_id: Uuid,
        thread_id: Uuid,
        sandbox_tier: ravenbot_core::SandboxTier,
    ) -> Self {
        Self {
            bot_id,
            run_id,
            thread_id,
            sandbox_tier,
            working_dirs: Vec::new(),
            confined: false,
            network_domains: None,
            allow_private_network: false,
            openai_api_key: None,
            db: None,
            critical_approved: false,
            task_preview: None,
            autonomous: false,
        }
    }

    /// Mark this exact call as running under the office Autonomous policy.
    pub fn with_autonomous(mut self, autonomous: bool) -> Self {
        self.autonomous = autonomous;
        self
    }

    /// Attach the preflight snapshot for one task-runner call.
    pub fn with_task_preview(mut self, preview: Option<TaskPreview>) -> Self {
        self.task_preview = preview;
        self
    }

    /// Mark this per-call context as carrying explicit critical approval.
    pub fn with_critical_approval(mut self, approved: bool) -> Self {
        self.critical_approved = approved;
        self
    }

    /// Attach the saved OpenAI key for skills that call an OpenAI endpoint.
    pub fn with_openai_api_key(mut self, key: Option<String>) -> Self {
        self.openai_api_key = key.filter(|value| !value.trim().is_empty());
        self
    }

    /// Attach the application database to this run.
    pub fn with_db(mut self, pool: sqlx::SqlitePool) -> Self {
        self.db = Some(pool);
        self
    }

    /// The database, or an error naming what is missing.
    ///
    /// Tools that need storage fail closed: there is no fallback to a global
    /// database path, because a test or headless caller that forgot to attach
    /// one should not silently write to the live app.
    pub fn db_pool(&self) -> Result<&sqlx::SqlitePool, SkillError> {
        self.db.as_ref().ok_or_else(|| {
            SkillError::Execution(
                "This tool needs the RAVENBOT database, but this run did not attach one."
                    .to_string(),
            )
        })
    }

    /// Attach the project folders this run may work in.
    ///
    /// Configuring folders turns on confinement. A caller that wants an
    /// explicitly confined run with *no* folders uses [`confined_without_roots`]
    /// instead, because the empty list is ambiguous on its own.
    pub fn with_working_dirs(mut self, dirs: Vec<std::path::PathBuf>) -> Self {
        if !dirs.is_empty() {
            self.confined = true;
        }
        self.working_dirs = dirs;
        self
    }

    /// Apply the agent's narrowed network grant. `None` is unrestricted.
    pub fn with_network_domains(mut self, domains: Option<Vec<String>>) -> Self {
        self.network_domains = domains;
        self
    }

    pub fn with_private_network(mut self, allow: bool) -> Self {
        self.allow_private_network = allow;
        self
    }

    /// Validate a URL and check it against this agent's network grant.
    pub fn ensure_network_allowed(&self, raw: &str) -> Result<url::Url, String> {
        let url = ravenbot_core::net::validate_http_url(raw)?;
        let host = url
            .host_str()
            .ok_or_else(|| "The URL has no host.".to_string())?;
        let mut explicitly_granted = false;
        if let Some(domains) = &self.network_domains {
            explicitly_granted = domains
                .iter()
                .any(|domain| ravenbot_core::capability::domain_covers(domain, host));
            if !explicitly_granted {
                return Err(format!(
                    "This agent's network grant does not allow {host}. Update its network domains in the agent settings."
                ));
            }
        }
        let private_host = ravenbot_core::net::is_private_host(host)
            || url.host().is_some_and(|host| {
                matches!(
                    host,
                    url::Host::Ipv4(ip) if ravenbot_core::net::is_private_ip(std::net::IpAddr::V4(ip))
                ) || matches!(
                    host,
                    url::Host::Ipv6(ip) if ravenbot_core::net::is_private_ip(std::net::IpAddr::V6(ip))
                )
            });
        if private_host && !self.allow_private_network && !explicitly_granted {
            return Err(format!(
                "The default policy blocks local/private tool networks. Enable it in Settings → Local or grant {host} to this agent explicitly."
            ));
        }
        Ok(url)
    }

    /// A run that may not touch any path, because no workspace was resolved.
    ///
    /// Every path is denied rather than falling through to the process
    /// directory. A missing workspace is a bug worth surfacing; silently
    /// reading the working directory of whatever launched the app is worse.
    pub fn confined_without_roots(
        bot_id: Uuid,
        run_id: Uuid,
        thread_id: Uuid,
        sandbox_tier: ravenbot_core::SandboxTier,
    ) -> Self {
        Self {
            bot_id,
            run_id,
            thread_id,
            sandbox_tier,
            working_dirs: Vec::new(),
            confined: true,
            network_domains: None,
            allow_private_network: false,
            openai_api_key: None,
            db: None,
            critical_approved: false,
            task_preview: None,
            autonomous: false,
        }
    }

    /// Mark this run as confined, whether or not any roots resolved.
    ///
    /// Distinct from [`with_working_dirs`], which only turns confinement on
    /// when the list is non-empty. A caller that has decided the run must not
    /// leave its workspace says so here, so "the roots came back empty"
    /// resolves to denying every path rather than to no boundary.
    pub fn confined(mut self) -> Self {
        self.confined = true;
        self
    }

    /// Context with the default (OS-level) tier — for tests and headless paths.
    pub fn with_default_tier(bot_id: Uuid, run_id: Uuid, thread_id: Uuid) -> Self {
        Self::new(
            bot_id,
            run_id,
            thread_id,
            ravenbot_core::SandboxTier::OsLevel,
        )
    }

    /// The primary working directory (first configured project folder).
    pub fn primary_dir(&self) -> Option<&std::path::Path> {
        self.working_dirs.first().map(|p| p.as_path())
    }

    /// Whether `path` is inside one of the configured roots.
    ///
    /// The comparison is lexical on already-normalized inputs: canonicalize
    /// first, then `starts_with`, which is component-wise. That is why
    /// `/home/u/office-evil` is *not* inside `/home/u/office`.
    pub fn contains(&self, path: &std::path::Path) -> bool {
        self.working_dirs.iter().any(|root| path.starts_with(root))
    }

    /// Resolve a tool-supplied path against the project folders.
    ///
    /// Three steps, in order, because each closes a hole the previous one
    /// leaves:
    ///
    /// 1. Resolve `..` and `.` **lexically**. This is what stops
    ///    `../../etc/passwd` — as a relative path it skips the absolute check
    ///    entirely, is joined onto the project root, and used unverified.
    /// 2. Canonicalize the deepest part of the path that exists, so a symlink
    ///    inside the workspace cannot point out of it. For a path that does not
    ///    exist yet — a file about to be written — the symlinked *parent* is
    ///    resolved instead, or `link_to_etc/newfile` would slip through.
    /// 3. Re-check containment on the real path, not the one we were handed.
    ///
    /// Returns the resolved path, which is what the skill should use. Callers
    /// that ignore it and touch `raw` directly have not been confined.
    pub fn resolve_path(&self, raw: &str) -> Result<std::path::PathBuf, SkillError> {
        let requested = std::path::Path::new(raw);

        if !self.confined {
            // Unconfined: the process directory is the base, as documented.
            return Ok(match self.primary_dir() {
                Some(root) => root.join(requested),
                None => std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(requested),
            });
        }

        if self.working_dirs.is_empty() {
            return Err(SkillError::PermissionDenied(format!(
                "Cannot access '{}': this run has no workspace, so every path is denied.",
                raw
            )));
        }

        // Absolute paths are taken as given (then normalized); relative ones
        // are anchored to the primary root, which is always inside it.
        let candidate = if requested.is_absolute() {
            requested.to_path_buf()
        } else {
            match self.primary_dir() {
                Some(root) => root.join(requested),
                None => requested.to_path_buf(),
            }
        };

        let resolved = resolve_real_path(&candidate);

        if self.contains(&resolved) {
            Ok(resolved)
        } else {
            Err(SkillError::PermissionDenied(format!(
                "Path '{}' resolves to '{}', which is outside this office's workspace ({}). \
                 Work inside the office folder, or ask the client for a different workspace.",
                raw,
                resolved.display(),
                self.roots_joined()
            )))
        }
    }

    /// A copy of this context for a skill that delegates to another skill.
    ///
    /// Carries confinement and credentials, but deliberately drops the
    /// per-call critical approval. An approval belongs to one exact tool call;
    /// a delegated child must classify and request its own approval.
    pub fn clone_for_delegation(&self) -> SkillContext {
        SkillContext {
            bot_id: self.bot_id,
            run_id: self.run_id,
            thread_id: self.thread_id,
            sandbox_tier: self.sandbox_tier.clone(),
            working_dirs: self.working_dirs.clone(),
            confined: self.confined,
            network_domains: self.network_domains.clone(),
            allow_private_network: self.allow_private_network,
            openai_api_key: self.openai_api_key.clone(),
            db: self.db.clone(),
            critical_approved: false,
            task_preview: None,
            autonomous: false,
        }
    }

    /// The configured roots, for an error message that tells the agent where it
    /// *is* allowed to go.
    fn roots_joined(&self) -> String {
        self.working_dirs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Collapse `.` and `..` without touching the filesystem.
///
/// `..` is resolved against the accumulated components, so `a/b/../c` becomes
/// `a/c` and `../../x` at the top becomes `x` rather than escaping above the
/// root. An absolute path keeps its prefix and root; a relative path with more
/// `..` than components keeps the leading `..` so the caller's join still lands
/// somewhere real and the containment check decides.
fn lexically_normalize(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                // A relative path that walks above its own start keeps the
                // `..`; there is nothing to pop.
                _ => out.push(component),
            },
            other => out.push(other),
        }
    }
    if out.is_empty() {
        return PathBuf::from(".");
    }
    out.iter().collect()
}

/// Resolve symlinks as far as the filesystem allows, then re-attach the parts
/// that do not exist yet.
///
/// Canonicalizing a whole path fails when a leaf is missing, which is the
/// normal case for a file about to be written. Walking up to the deepest
/// existing ancestor, canonicalizing that, and rejoining the tail resolves a
/// symlinked parent while still working for a new file.
fn resolve_real_path(path: &std::path::Path) -> PathBuf {
    let normalized = lexically_normalize(path);
    if let Ok(real) = normalized.canonicalize() {
        return real;
    }

    let mut base = normalized.as_path();
    let mut tail: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        let Some(parent) = base.parent() else {
            break;
        };
        let Some(name) = base.file_name() else {
            break;
        };
        tail.push(name);
        base = parent;
        if base.as_os_str().is_empty() {
            break;
        }
        if let Ok(real) = base.canonicalize() {
            let mut out = real;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
    }
    // Nothing along the path exists. The lexical form is all we have; the
    // containment check still runs on it.
    normalized
}

/// Category distinguishing how a skill is consumed by the model.
///
/// - `Tool`: A function-calling tool. Emitted in the tool definitions list,
///   counted toward the tool cap, and invoked via the model's tool-call mechanism.
/// - `Workflow`: A prompt-based workflow guide. Its instructions are injected
///   into the system prompt so the LLM follows it as a multi-turn process.
///   NOT counted toward the tool cap and NOT exposed as a function call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillKind {
    Tool,
    Workflow,
}

/// Risk level of a skill — drives the approval gate ("bots ask before they
/// act"). Read-only skills run silently in `ask` mode; anything that
/// mutates state, touches the network beyond search, or shells out pauses
/// for an Allow/Deny decision first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillRisk {
    /// Read-only: file_read, search, recall, analysis — never gated.
    ReadOnly,
    /// Low-stakes writes: memory_save, notes, todos — gated in `ask` mode.
    Low,
    /// High-stakes: shell, file writes/edits, git, docker, deploy-ish MCP —
    /// always gated unless the bot is in `full` mode.
    High,
}

impl SkillRisk {
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillRisk::ReadOnly => "read_only",
            SkillRisk::Low => "low",
            SkillRisk::High => "high",
        }
    }
}

/// Replace characters a provider will not accept in a function name.
///
/// OpenAI-shaped gateways reject a `tools[].function.name` that does not match
/// `^[a-zA-Z0-9_-]+$`. Awesome/plugin skill ids are allowed to contain `/` and
/// `.`, so the callable name and the stored id cannot always be the same thing.
pub fn sanitize_tool_name(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for c in id.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "tool".to_string()
    } else {
        out
    }
}
#[async_trait]
pub trait Skill: Send + Sync {
    /// Unique identifier for the skill
    fn id(&self) -> &str;

    /// Human-readable name
    fn name(&self) -> &str;

    /// Description of what the skill does
    fn description(&self) -> &str;

    /// Version of the skill
    fn version(&self) -> &str;

    /// Permissions required by this skill
    fn required_permissions(&self) -> Vec<Permission>;

    /// JSON schema for the skill's input arguments
    fn input_schema(&self) -> serde_json::Value;

    /// Whether this skill is a function-calling tool or a workflow guide.
    /// Default is `Tool`. Prompt-based skills override this to `Workflow`.
    fn kind(&self) -> SkillKind {
        SkillKind::Tool
    }

    /// The name exposed to a model as a function-calling tool.
    ///
    /// A skill id is an internal identifier and may contain characters a
    /// provider rejects (`anthropics/pdf`). The callable name is sanitized and,
    /// when sanitization occurred, carries a short stable hash so two ids that
    /// collapse to the same string cannot collide. Execution resolves this
    /// name back to the skill.
    fn tool_name(&self) -> String {
        let id = self.id();
        if id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return id.to_string();
        }
        let safe = sanitize_tool_name(id);
        let hash = id.bytes().fold(2_166_136_261u32, |h, b| {
            (h ^ b as u32).wrapping_mul(16_777_619)
        });
        format!("{safe}_{hash:08x}")
    }

    /// Risk level for the approval gate. Defaults to `High` (fail-closed:
    /// unknown skills ask, they don't run silent). Read-only skills override
    /// to `ReadOnly`.
    fn risk(&self) -> SkillRisk {
        SkillRisk::High
    }

    /// For workflow skills: return the full prompt/instructions that should
    /// be injected into the system prompt. Default returns None.
    fn prompt(&self) -> Option<&str> {
        None
    }

    /// Execute the skill with the given arguments
    async fn execute(
        &self,
        context: &SkillContext,
        arguments: serde_json::Value,
    ) -> Result<SkillResult, SkillError>;

    /// Validate arguments without executing
    fn validate_arguments(&self, arguments: &serde_json::Value) -> Result<(), SkillError> {
        let schema = self.input_schema();
        // Basic validation - check required fields exist
        if let Some(required) = schema.get("required") {
            if let Some(fields) = required.as_array() {
                for field in fields {
                    if let Some(field_name) = field.as_str() {
                        if arguments.get(field_name).is_none() {
                            return Err(SkillError::InvalidArguments(format!(
                                "Missing required field: {}",
                                field_name
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real directory tree, because the symlink and `..` cases cannot be
    /// tested against paths that do not exist.
    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("rb-confine-{}", Uuid::new_v4()));
            let office = root.join("office");
            for d in [
                office.join("deliverables"),
                office.join("Shared"),
                root.join("outside"),
            ] {
                std::fs::create_dir_all(&d).unwrap();
            }
            std::fs::write(office.join("deliverables/ok.txt"), "fine").unwrap();
            std::fs::write(root.join("outside/secret.txt"), "hunter2").unwrap();
            Self { root }
        }

        fn office(&self) -> PathBuf {
            self.root.join("office")
        }

        fn ctx(&self) -> SkillContext {
            SkillContext::with_default_tier(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4())
                .with_working_dirs(vec![self.office()])
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn per_call_autonomy_and_critical_approval_do_not_delegate() {
        let ctx = SkillContext::with_default_tier(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4())
            .with_autonomous(true)
            .with_critical_approval(true);
        let child = ctx.clone_for_delegation();
        assert!(!child.autonomous);
        assert!(!child.critical_approved);
        assert!(child.task_preview.is_none());
    }

    #[test]
    fn a_saved_openai_key_survives_delegation() {
        let ctx = SkillContext::with_default_tier(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4())
            .with_openai_api_key(Some("saved-provider-key".to_string()));
        assert_eq!(ctx.openai_api_key.as_deref(), Some("saved-provider-key"));
        assert_eq!(
            ctx.clone_for_delegation().openai_api_key.as_deref(),
            Some("saved-provider-key")
        );

        let empty = SkillContext::with_default_tier(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4())
            .with_openai_api_key(Some("   ".to_string()));
        assert_eq!(empty.openai_api_key, None);
    }

    #[test]
    fn relative_paths_resolve_into_the_project_folder() {
        let s = Sandbox::new();
        let ctx = s.ctx();
        let resolved = ctx.resolve_path("deliverables/ok.txt").unwrap();
        assert!(
            resolved.ends_with("office/deliverables/ok.txt"),
            "{}",
            resolved.display()
        );
        // It comes back real, not as a bare join, so a skill can use it.
        assert!(resolved.exists());
    }

    #[test]
    fn absolute_paths_inside_the_office_are_allowed() {
        let s = Sandbox::new();
        let target = s.office().join("deliverables/ok.txt");
        assert_eq!(
            s.ctx().resolve_path(target.to_str().unwrap()).unwrap(),
            target
        );
    }

    #[test]
    fn absolute_paths_outside_the_office_are_rejected() {
        let s = Sandbox::new();
        let ctx = s.ctx();
        let secret = s.root.join("outside/secret.txt");
        let err = ctx.resolve_path(secret.to_str().unwrap()).unwrap_err();
        assert!(
            err.to_string().contains("outside this office's workspace"),
            "{err}"
        );
        // The message names where the agent *can* work, so it can correct itself.
        assert!(err.to_string().contains("office"), "{err}");
    }

    #[test]
    fn a_relative_dotdot_cannot_climb_out() {
        // The hole this closes: a relative path skips the absolute check, is
        // joined onto the root, and used unverified.
        let s = Sandbox::new();
        let ctx = s.ctx();
        let secret = s.root.join("outside/secret.txt");
        let relative = format!("../outside/secret.txt");
        assert!(
            ctx.resolve_path(&relative).is_err(),
            "escaped via {relative}"
        );

        let deeper = format!("deliverables/../../../outside/secret.txt");
        assert!(ctx.resolve_path(&deeper).is_err(), "escaped via {deeper}");
        assert!(secret.exists(), "the file must still be there");
    }

    #[test]
    fn an_absolute_dotdot_cannot_climb_out() {
        let s = Sandbox::new();
        let ctx = s.ctx();
        let sneaky = format!("{}/../outside/secret.txt", s.office().display());
        assert!(ctx.resolve_path(&sneaky).is_err(), "escaped via {sneaky}");
    }

    #[test]
    fn a_dotdot_that_stays_inside_still_works() {
        let s = Sandbox::new();
        let ctx = s.ctx();
        let inside = "deliverables/../Shared/scratch.md";
        let resolved = ctx.resolve_path(inside).unwrap();
        assert!(
            resolved.ends_with("office/Shared/scratch.md"),
            "{}",
            resolved.display()
        );
    }

    #[test]
    fn a_symlink_out_of_the_office_is_followed_then_rejected() {
        let s = Sandbox::new();
        let link = s.office().join("escape");
        std::os::unix::fs::symlink(s.root.join("outside"), &link).unwrap();
        let ctx = s.ctx();

        assert!(
            ctx.resolve_path("escape/secret.txt").is_err(),
            "symlinked dir escaped"
        );
        assert!(ctx
            .resolve_path(link.join("secret.txt").to_str().unwrap())
            .is_err());
    }

    #[test]
    fn a_symlinked_parent_is_rejected_for_a_file_that_does_not_exist_yet() {
        // The subtle one: the leaf does not exist, so a plain canonicalize
        // fails and the symlinked parent would be used unverified.
        let s = Sandbox::new();
        let link = s.office().join("escape");
        std::os::unix::fs::symlink(s.root.join("outside"), &link).unwrap();
        let ctx = s.ctx();

        assert!(
            ctx.resolve_path("escape/brand-new.txt").is_err(),
            "a new file under a symlinked parent escaped"
        );
        assert!(!s.root.join("outside/brand-new.txt").exists());
    }

    #[test]
    fn a_symlink_that_stays_inside_is_allowed() {
        let s = Sandbox::new();
        let link = s.office().join("shortcut");
        std::os::unix::fs::symlink(s.office().join("deliverables"), &link).unwrap();
        let resolved = s.ctx().resolve_path("shortcut/ok.txt").unwrap();
        assert!(resolved.exists(), "{}", resolved.display());
    }

    #[test]
    fn a_sibling_with_a_shared_prefix_is_not_inside() {
        // `starts_with` on a Path is component-wise, so this must not pass.
        let s = Sandbox::new();
        let evil = s.root.join("office-evil");
        std::fs::create_dir_all(&evil).unwrap();
        assert!(s
            .ctx()
            .resolve_path(evil.join("x").to_str().unwrap())
            .is_err());
    }

    #[test]
    fn a_confined_run_with_no_workspace_denies_everything() {
        let ctx = SkillContext::confined_without_roots(
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            ravenbot_core::SandboxTier::OsLevel,
        );
        let err = ctx.resolve_path("/etc/passwd").unwrap_err();
        assert!(err.to_string().contains("no workspace"), "{err}");
        assert!(ctx.resolve_path("anything").is_err());
    }

    #[test]
    fn an_unconfined_run_still_allows_absolute_paths() {
        // The escape hatch kept for tests and the CLI: no folders, no boundary.
        let ctx = SkillContext::with_default_tier(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        assert!(ctx.resolve_path("/etc/hosts").is_ok());
        assert!(ctx.primary_dir().is_none());
        assert!(!ctx.confined);
    }

    #[test]
    fn several_roots_are_all_reachable_and_the_first_is_the_cwd() {
        let s = Sandbox::new();
        let shared = s.office().join("Shared");
        let ctx = s.ctx().with_working_dirs(vec![s.office(), shared.clone()]);
        assert_eq!(ctx.primary_dir(), Some(s.office().as_path()));
        assert!(ctx.resolve_path("deliverables/ok.txt").is_ok());
        // The second root is a valid target even though it is not the cwd.
        let scratch = format!("{}/note.md", shared.display());
        assert!(ctx.resolve_path(&scratch).is_ok());
    }

    #[test]
    fn lexical_normalization_is_itself_correct() {
        use std::path::Path;
        assert_eq!(
            lexically_normalize(Path::new("/a/b/../c")),
            PathBuf::from("/a/c")
        );
        assert_eq!(
            lexically_normalize(Path::new("/a/./b/")),
            PathBuf::from("/a/b")
        );
        // Cannot climb above an absolute root.
        assert_eq!(
            lexically_normalize(Path::new("/../etc")),
            PathBuf::from("/etc")
        );
        assert_eq!(
            lexically_normalize(Path::new("/a/b/../..")),
            PathBuf::from("/")
        );
        // A relative path that walks above its start keeps the `..`.
        assert_eq!(
            lexically_normalize(Path::new("../x")),
            PathBuf::from("../x")
        );
        assert_eq!(lexically_normalize(Path::new("")), PathBuf::from("."));
    }

    #[test]
    fn network_grant_restricts_actual_urls() {
        let base = || {
            SkillContext::new(
                Uuid::new_v4(),
                Uuid::new_v4(),
                Uuid::new_v4(),
                ravenbot_core::SandboxTier::Host,
            )
        };
        assert!(base()
            .ensure_network_allowed("https://anywhere.example/path")
            .is_ok());
        assert!(base()
            .ensure_network_allowed("http://localhost:3000/api")
            .is_err());
        assert!(base()
            .with_private_network(true)
            .ensure_network_allowed("http://localhost:3000/api")
            .is_ok());
        assert!(base()
            .ensure_network_allowed("http://192.168.1.20/")
            .is_err());
        assert!(base()
            .with_network_domains(Some(vec!["localhost".into()]))
            .ensure_network_allowed("http://localhost:3000/api")
            .is_ok());

        let granted = base().with_network_domains(Some(vec!["example.com".into()]));
        assert!(granted
            .ensure_network_allowed("https://api.example.com/v1")
            .is_ok());
        assert!(granted
            .ensure_network_allowed("https://evil.example.net/")
            .is_err());

        let denied = base().with_network_domains(Some(Vec::new()));
        assert!(denied
            .ensure_network_allowed("https://example.com/")
            .is_err());
        assert!(base()
            .ensure_network_allowed("http://169.254.169.254/latest/meta-data")
            .is_err());
    }

    #[test]
    fn resolve_real_path_handles_a_path_that_does_not_exist() {
        let s = Sandbox::new();
        let missing = s.office().join("deliverables/not/created/yet.txt");
        let resolved = resolve_real_path(&missing);
        assert!(
            resolved.ends_with("deliverables/not/created/yet.txt"),
            "{}",
            resolved.display()
        );
        assert!(!resolved.exists());
        // The existing prefix is still real, not a string join.
        assert!(resolved.starts_with(&s.office()));
    }
}
