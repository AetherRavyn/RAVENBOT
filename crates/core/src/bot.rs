use crate::approval::{ApprovalMode, PermissionRule};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use uuid::Uuid;

/// Bot status in the system
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BotStatus {
    /// Bot is idle, waiting for work
    #[serde(alias = "Idle")]
    Idle,
    /// Bot is currently thinking (processing a message)
    #[serde(alias = "Thinking")]
    Thinking,
    /// Bot is executing a tool
    #[serde(alias = "RunningTool")]
    RunningTool,
    /// Bot is waiting for user input
    #[serde(alias = "WaitingOnUser")]
    WaitingOnUser,
    /// Bot has been paused by the user
    #[serde(alias = "Paused")]
    Paused,
}

/// Sandbox tier for bot execution isolation
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SandboxTier {
    /// OS-level sandbox (default, safest)
    #[serde(alias = "OsLevel")]
    OsLevel,
    /// Docker container isolation
    #[serde(alias = "Docker")]
    Docker,
    /// Host execution (explicitly opt-in, off by default)
    #[serde(alias = "Host")]
    Host,
}

/// How a bot executes work.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BotEngine {
    /// RAVENBOT's native LLM + tool runtime.
    #[default]
    Native,
    /// An external CLI coding agent (OpenCode, Claude Code, Codex, Pi, Grok Build, etc.).
    Cli,
}

impl BotEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Cli => "cli",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cli" | "external" | "external_cli" => Self::Cli,
            _ => Self::Native,
        }
    }
}

/// Supported CLI agent adapter ids.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CliAgentKind {
    #[serde(rename = "opencode", alias = "open_code")]
    OpenCode,
    ClaudeCode,
    Codex,
    Pi,
    #[serde(rename = "grok_build", alias = "grok")]
    GrokBuild,
    Custom,
}

impl CliAgentKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::Pi => "pi",
            Self::GrokBuild => "grok_build",
            Self::Custom => "custom",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "opencode" | "open_code" | "open-code" => Self::OpenCode,
            "claude" | "claude_code" | "claude-code" | "claudecode" => Self::ClaudeCode,
            "codex" | "codex_cli" | "codex-cli" => Self::Codex,
            "pi" | "pi_agent" | "pi-agent" => Self::Pi,
            "grok" | "grok_build" | "grok-build" => Self::GrokBuild,
            _ => Self::Custom,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex CLI",
            Self::Pi => "Pi",
            Self::GrokBuild => "Grok Build",
            Self::Custom => "Custom CLI",
        }
    }

    pub fn default_command(&self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::Pi => "pi",
            Self::GrokBuild => "grok",
            Self::Custom => "",
        }
    }
}

/// Configuration for an external CLI-backed agent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CliAgentConfig {
    pub kind: CliAgentKind,
    /// Executable name/path. Empty means adapter default.
    #[serde(default)]
    pub command: String,
    /// Extra args inserted before adapter-managed args.
    #[serde(default)]
    pub args: Vec<String>,
    /// Optional working directory override; normally the run/project workspace is used.
    #[serde(default)]
    pub working_dir: Option<String>,
    /// Environment variables to pass (names only allowed by policy; values stored as provided).
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Timeout in seconds for a single CLI invocation.
    #[serde(default = "default_cli_timeout_secs")]
    pub timeout_secs: u64,
    /// If true, allow running without sandbox isolation (owner opt-in only).
    #[serde(default)]
    pub trusted_host: bool,
}

fn default_cli_timeout_secs() -> u64 {
    300
}

impl Default for CliAgentConfig {
    fn default() -> Self {
        Self {
            kind: CliAgentKind::OpenCode,
            command: String::new(),
            args: Vec::new(),
            working_dir: None,
            env: std::collections::BTreeMap::new(),
            timeout_secs: default_cli_timeout_secs(),
            trusted_host: false,
        }
    }
}

impl CliAgentConfig {
    pub fn resolved_command(&self) -> String {
        let cmd = self.command.trim();
        if cmd.is_empty() {
            self.kind.default_command().to_string()
        } else {
            cmd.to_string()
        }
    }
}

/// Permission that a bot skill can request
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Permission {
    /// Access to the file system
    FileSystem { paths: Vec<String> },
    /// Network access to specific domains
    Network { domains: Vec<String> },
    /// Shell command execution
    Shell,
    /// Screenshot/screen capture for vision
    Screenshot,
    /// Mouse/keyboard control
    InputControl,
    /// Audio capture
    AudioCapture,
    /// Audio playback (TTS)
    AudioPlayback,
    /// Clipboard access
    Clipboard,
    /// Inter-bot delegation
    Delegation,
}

/// Configuration for a bot
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotConfig {
    /// The model provider to use
    pub model_provider: String,
    /// The specific model identifier
    pub model_id: String,
    /// Fallback provider (optional)
    pub fallback_provider: Option<String>,
    /// Fallback model (optional)
    pub fallback_model: Option<String>,
    /// Sandbox tier
    pub sandbox_tier: SandboxTier,
    /// Maximum tokens per response
    pub max_tokens: Option<u32>,
    /// Temperature setting
    pub temperature: Option<f32>,
    /// Custom system prompt (if any, overrides default)
    pub custom_prompt: Option<String>,
    /// Maximum model↔tool rounds per run (None = runtime default of 12)
    #[serde(default)]
    pub max_tool_rounds: Option<u32>,
    /// Preferred text-to-speech voice id for this bot (None = engine default).
    #[serde(default)]
    pub voice_id: Option<String>,
    /// Read this bot's replies aloud automatically as they land.
    #[serde(default)]
    pub auto_read: bool,
    /// Allow this agent to control the host computer (mouse/keyboard).
    /// Off by default; blocked entirely on Wayland unless explicitly allowed.
    #[serde(default)]
    pub host_control: bool,
    /// Explicitly allow provider-hosted web search for this agent.
    /// Omitted when false so existing signed bundles keep their canonical shape.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hosted_web_search: bool,
    /// Hard read-only Plan mode for *native* bot runs: only tools whose
    /// resolved `SkillRisk` is `ReadOnly` may execute; everything else is
    /// refused before execution (see the runtime's native tool gate).
    /// Config-only — no tool can toggle it, so the model cannot escape it.
    /// CLI-engine bots are not gated by this flag (the external CLI has its
    /// own modes). Omitted when false so existing signed bundles keep their
    /// canonical shape, like `hosted_web_search` above.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan_mode: bool,
    /// Project folder this agent works in (None = inherit the office/channel).
    #[serde(default)]
    pub working_folder: Option<String>,
    /// Job-library template this agent was installed from, if any.
    ///
    /// It is stored in the config JSON so an installed agent stays traceable to
    /// the template without a new column, and so installing the same job again
    /// is visible rather than silently producing an identical stranger.
    #[serde(default)]
    pub job_id: Option<String>,
    /// Resource-pattern permission rules evaluated before the approval-mode
    /// ladder. Empty (the default, omitted from serialized config so legacy
    /// config JSON round-trips unchanged) means no rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permission_rules: Vec<PermissionRule>,
}

impl Default for BotConfig {
    fn default() -> Self {
        Self {
            model_provider: "openrouter".to_string(),
            model_id: "anthropic/claude-3-5-sonnet".to_string(),
            fallback_provider: None,
            fallback_model: None,
            sandbox_tier: SandboxTier::OsLevel,
            max_tokens: Some(4096),
            temperature: Some(0.7),
            custom_prompt: None,
            max_tool_rounds: None,
            voice_id: None,
            auto_read: false,
            host_control: false,
            hosted_web_search: false,
            plan_mode: false,
            working_folder: None,
            job_id: None,
            permission_rules: Vec::new(),
        }
    }
}

/// A bot - a persistent AI agent with identity, skills, and memory
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bot {
    /// Unique identifier
    pub id: Uuid,
    /// Human-readable name
    pub name: String,
    /// Bot description/purpose
    pub description: String,
    /// Avatar color (hex)
    pub avatar_color: String,
    /// Avatar URL (dicebear or custom) — animated via CSS if dicebear
    pub avatar_url: Option<String>,
    /// DiceBear style (avataaars, bottts, personas, lorelei, adventurer, etc.)
    pub avatar_style: Option<String>,
    /// Rank in office (e.g., CTO, Tech Lead)
    pub rank: Option<String>,
    /// Specialty / role lane
    pub specialty: Option<String>,
    /// Current status
    pub status: BotStatus,
    /// Bot configuration
    pub config: BotConfig,
    /// Permissions granted to this bot
    pub permissions: Vec<Permission>,
    /// Whether this bot can orchestrate other bots
    pub is_orchestrator: bool,
    /// IDs of bots this bot can delegate to
    pub delegate_to: Vec<Uuid>,
    /// Enabled skill IDs (empty = all built-ins enabled)
    #[serde(default)]
    pub skills: Vec<String>,
    /// Approval mode: ask (default) / auto / full
    #[serde(default)]
    pub approval_mode: ApprovalMode,
    /// Execution engine (native LLM or external CLI agent).
    #[serde(default)]
    pub engine: BotEngine,
    /// CLI agent configuration when engine is `cli`.
    #[serde(default)]
    pub cli_config: Option<CliAgentConfig>,
    /// Created timestamp
    pub created_at: DateTime<Utc>,
    /// Last updated timestamp
    pub updated_at: DateTime<Utc>,
    /// Last activity timestamp
    pub last_active_at: Option<DateTime<Utc>>,
}

impl Bot {
    /// Create a new bot with the given name
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        let now = Utc::now();
        let name_str: String = name.into();
        let style = Self::style_for_name(&name_str);
        let avatar_url = Self::dicebear_url(&name_str, &style);
        Self {
            id: Uuid::new_v4(),
            name: name_str.clone(),
            description: description.into(),
            avatar_color: "#6366f1".to_string(), // Indigo by default
            avatar_url: Some(avatar_url),
            avatar_style: Some(style),
            rank: None,
            specialty: None,
            status: BotStatus::Idle,
            config: BotConfig::default(),
            permissions: Vec::new(),
            is_orchestrator: false,
            delegate_to: Vec::new(),
            skills: Vec::new(),
            approval_mode: ApprovalMode::default(),
            engine: BotEngine::Native,
            cli_config: None,
            created_at: now,
            updated_at: now,
            last_active_at: None,
        }
    }

    /// Create an orchestrator bot (Chief)
    pub fn new_orchestrator(name: impl Into<String>, description: impl Into<String>) -> Self {
        let mut bot = Self::new(name, description);
        bot.is_orchestrator = true;
        bot.avatar_color = "#8b5cf6".to_string(); // Purple for orchestrators
        bot
    }

    /// Pick a dicebear style deterministically from name hash — ensures animated variety if user doesn't choose
    pub fn style_for_name(name: &str) -> String {
        let styles = [
            "avataaars",
            "bottts",
            "personas",
            "lorelei",
            "adventurer",
            "micah",
            "notionists",
            "fun-emoji",
        ];
        let hash = name
            .bytes()
            .fold(0u32, |a, b| a.wrapping_add(b as u32 * 31));
        styles[(hash as usize) % styles.len()].to_string()
    }

    /// Generate dicebear URL for a seed + style with animated-ready params
    pub fn dicebear_url(seed: &str, style: &str) -> String {
        format!(
            "https://api.dicebear.com/9.x/{}/svg?seed={}&backgroundColor=6366f1,8b5cf6,06b6d4,ec4899,f59e0b,10b981&radius=50",
            style,
            urlencoding::encode(seed)
        )
    }
}

mod urlencoding {
    pub fn encode(s: &str) -> String {
        let mut out = String::new();
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{:02X}", b));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_config_voice_fields_round_trip_with_defaults() {
        // Defaults: no voice override, auto-read off.
        let default: BotConfig =
            serde_json::from_value(serde_json::to_value(BotConfig::default()).unwrap()).unwrap();
        assert!(default.voice_id.is_none());
        assert!(!default.auto_read);

        // Explicit values survive persistence.
        let cfg = BotConfig {
            voice_id: Some("nova".to_string()),
            auto_read: true,
            ..BotConfig::default()
        };
        let back: BotConfig = serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
        assert_eq!(back.voice_id.as_deref(), Some("nova"));
        assert!(back.auto_read);
    }

    #[test]
    fn hosted_web_search_defaults_off_without_changing_legacy_config_json() {
        let legacy = serde_json::json!({
            "model_provider": "openrouter",
            "model_id": "anthropic/claude-3-5-sonnet",
            "fallback_provider": null,
            "fallback_model": null,
            "sandbox_tier": "os_level",
            "max_tokens": 4096,
            "temperature": serde_json::json!(0.7_f32),
            "custom_prompt": null,
            "max_tool_rounds": null,
            "voice_id": null,
            "auto_read": false,
            "host_control": false,
            "working_folder": null,
            "job_id": null
        });
        let decoded: BotConfig = serde_json::from_value(legacy.clone()).expect("legacy config");
        assert!(!decoded.hosted_web_search);
        assert_eq!(
            serde_json::to_value(decoded).expect("serialized legacy config"),
            legacy,
            "the default-off field must not alter signed bundle canonicalization"
        );

        let minimal: BotConfig = serde_json::from_value(serde_json::json!({
            "model_provider": "openrouter",
            "model_id": "anthropic/claude-3-5-sonnet",
            "sandbox_tier": "os_level"
        }))
        .expect("minimal legacy config");
        assert!(!minimal.hosted_web_search);
        assert!(serde_json::to_value(BotConfig::default())
            .expect("default config")
            .get("hosted_web_search")
            .is_none());

        let enabled = BotConfig {
            hosted_web_search: true,
            ..BotConfig::default()
        };
        let value = serde_json::to_value(&enabled).expect("enabled config");
        assert_eq!(value["hosted_web_search"], true);
        let restored: BotConfig = serde_json::from_value(value).expect("enabled round trip");
        assert!(restored.hosted_web_search);
    }

    #[test]
    fn plan_mode_defaults_off_without_changing_legacy_config_json() {
        // Legacy config JSON has no `plan_mode` key: it decodes to false and
        // re-serializes unchanged (the default-off field is omitted).
        let legacy = serde_json::json!({
            "model_provider": "openrouter",
            "model_id": "anthropic/claude-3-5-sonnet",
            "fallback_provider": null,
            "fallback_model": null,
            "sandbox_tier": "os_level",
            "max_tokens": 4096,
            "temperature": serde_json::json!(0.7_f32),
            "custom_prompt": null,
            "max_tool_rounds": null,
            "voice_id": null,
            "auto_read": false,
            "host_control": false,
            "working_folder": null,
            "job_id": null
        });
        let decoded: BotConfig = serde_json::from_value(legacy.clone()).expect("legacy config");
        assert!(!decoded.plan_mode);
        assert_eq!(
            serde_json::to_value(decoded).expect("serialized legacy config"),
            legacy,
            "the default-off field must not alter signed bundle canonicalization"
        );
        assert!(!BotConfig::default().plan_mode);
        assert!(serde_json::to_value(BotConfig::default())
            .expect("default config")
            .get("plan_mode")
            .is_none());

        let enabled = BotConfig {
            plan_mode: true,
            ..BotConfig::default()
        };
        let value = serde_json::to_value(&enabled).expect("enabled config");
        assert_eq!(value["plan_mode"], true);
        let restored: BotConfig = serde_json::from_value(value).expect("enabled round trip");
        assert!(restored.plan_mode);
    }

    #[test]
    fn ipc_enums_use_the_snake_case_the_frontend_switches_on() {
        assert_eq!(
            serde_json::to_string(&BotStatus::RunningTool).unwrap(),
            "\"running_tool\""
        );
        assert_eq!(
            serde_json::to_string(&BotStatus::WaitingOnUser).unwrap(),
            "\"waiting_on_user\""
        );
        assert_eq!(
            serde_json::to_string(&SandboxTier::OsLevel).unwrap(),
            "\"os_level\""
        );
        // Old checkpoints/events used PascalCase; aliases keep them readable.
        assert_eq!(
            serde_json::from_str::<BotStatus>("\"Paused\"").unwrap(),
            BotStatus::Paused
        );
    }
}
