//! Database model types that map to SQL tables

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Bot as stored in the database
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct BotRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub avatar_color: String,
    pub avatar_url: Option<String>,
    pub avatar_style: Option<String>,
    pub rank: Option<String>,
    pub specialty: Option<String>,
    pub status: String,
    pub config: String,      // JSON
    pub permissions: String, // JSON array
    pub is_orchestrator: bool,
    pub delegate_to: String, // JSON array
    /// Per-bot enabled skill ids as JSON (migration 009; may be absent on old DBs)
    pub skills: Option<String>,
    /// Approval mode string (migration 010; may be absent on old DBs)
    pub approval_mode: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub last_active_at: Option<String>,
    /// Manual sidebar order (migration 020; 0 = never dragged)
    pub sort_order: Option<i64>,
    /// Execution engine (migration 087; absent on old DBs)
    #[sqlx(default)]
    pub engine: Option<String>,
    /// CLI agent config JSON (migration 087; absent on old DBs)
    #[sqlx(default)]
    pub cli_config: Option<String>,
}

impl BotRow {
    /// Convert to domain type
    pub fn to_domain(&self) -> Result<ravenbot_core::Bot, serde_json::Error> {
        let config: ravenbot_core::BotConfig = serde_json::from_str(&self.config)?;
        let permissions: Vec<ravenbot_core::Permission> = serde_json::from_str(&self.permissions)?;
        let delegate_to: Vec<Uuid> = serde_json::from_str(&self.delegate_to)?;
        let status = bot_status_from_db(Some(self.status.as_str()));
        let engine = self
            .engine
            .as_deref()
            .map(ravenbot_core::BotEngine::parse)
            .unwrap_or_default();
        // A CLI bot whose stored config cannot be parsed must fail loudly:
        // silently dropping it to None would make the runtime fall back to its
        // default CLI agent, running a different agent than the one configured.
        // A NULL column stays None, and a native bot's (unused) config column
        // keeps the previous lenient behaviour.
        let cli_config = match (
            engine == ravenbot_core::BotEngine::Cli,
            self.cli_config.as_deref(),
        ) {
            (_, None) => None,
            (true, Some(raw)) => Some(serde_json::from_str::<ravenbot_core::CliAgentConfig>(raw)?),
            (false, Some(raw)) => serde_json::from_str(raw).ok(),
        };

        Ok(ravenbot_core::Bot {
            id: Uuid::parse_str(&self.id).unwrap_or_default(),
            name: self.name.clone(),
            description: self.description.clone(),
            avatar_color: self.avatar_color.clone(),
            avatar_url: self.avatar_url.clone(),
            avatar_style: self.avatar_style.clone(),
            rank: self.rank.clone(),
            specialty: self.specialty.clone(),
            status,
            config,
            permissions,
            is_orchestrator: self.is_orchestrator,
            delegate_to,
            skills: self
                .skills
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default(),
            approval_mode: self
                .approval_mode
                .as_deref()
                .map(ravenbot_core::ApprovalMode::parse)
                .unwrap_or_default(),
            engine,
            cli_config,
            created_at: DateTime::parse_from_rfc3339(&self.created_at)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
            updated_at: DateTime::parse_from_rfc3339(&self.updated_at)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
            last_active_at: self.last_active_at.as_ref().and_then(|s| {
                DateTime::parse_from_rfc3339(s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .ok()
            }),
        })
    }

    /// Convert from domain type
    pub fn from_domain(bot: &ravenbot_core::Bot) -> Result<Self, serde_json::Error> {
        Ok(Self {
            id: bot.id.to_string(),
            name: bot.name.clone(),
            description: bot.description.clone(),
            avatar_color: bot.avatar_color.clone(),
            avatar_url: bot.avatar_url.clone(),
            avatar_style: bot.avatar_style.clone(),
            rank: bot.rank.clone(),
            specialty: bot.specialty.clone(),
            status: bot_status_to_db(bot.status.clone()).to_string(),
            config: serde_json::to_string(&bot.config)?,
            permissions: serde_json::to_string(&bot.permissions)?,
            is_orchestrator: bot.is_orchestrator,
            delegate_to: serde_json::to_string(&bot.delegate_to)?,
            skills: Some(serde_json::to_string(&bot.skills)?),
            approval_mode: Some(bot.approval_mode.as_str().to_string()),
            created_at: bot.created_at.to_rfc3339(),
            updated_at: bot.updated_at.to_rfc3339(),
            last_active_at: bot.last_active_at.map(|dt| dt.to_rfc3339()),
            // Manual order is owned by BotQueries::reorder; create/update never touch it.
            sort_order: None,
            engine: Some(bot.engine.as_str().to_string()),
            cli_config: bot
                .cli_config
                .as_ref()
                .and_then(|c| serde_json::to_string(c).ok()),
        })
    }
}

/// Thread as stored in the database
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ThreadRow {
    pub id: String,
    pub bot_id: String,
    pub title: String,
    pub is_active: bool,
    pub ephemeral: bool,
    /// Added in migration 014 (nullable).
    #[sqlx(default)]
    pub channel_id: Option<String>,
    /// Added in migration 076.
    #[sqlx(default)]
    pub kind: Option<String>,
    /// Added in migration 076.
    #[sqlx(default)]
    pub visible: Option<i64>,
    /// Added in migration 089 (nullable).
    #[sqlx(default)]
    pub forked_from_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Message as stored in the database
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MessageRow {
    pub id: String,
    pub thread_id: String,
    pub role: String,
    pub content: String,     // JSON
    pub attachments: String, // JSON
    /// Which bot spoke (migration 011; None on old DBs / human messages)
    pub sender_bot_id: Option<String>,
    /// Denormalized sender label
    pub sender_name: Option<String>,
    /// Message this quotes (user reply or office discussion)
    pub reply_to_id: Option<String>,
    /// Estimated prompt tokens at the model call for this assistant turn.
    pub context_used_tokens: Option<i64>,
    /// Model context window used for the same estimate.
    pub context_window_tokens: Option<i64>,
    /// Whether that turn compacted history before the call.
    pub context_compacted: Option<i64>,
    /// Disjoint prompt-token buckets captured with the turn.
    pub context_system_tokens: Option<i64>,
    pub context_tool_tokens: Option<i64>,
    pub context_memory_tokens: Option<i64>,
    pub context_message_tokens: Option<i64>,
    pub created_at: String,
}

/// Run as stored in the database
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RunRow {
    pub id: String,
    pub bot_id: String,
    pub thread_id: String,
    pub parent_run_id: Option<String>,
    pub state: String,
    pub checkpoint: Option<String>, // JSON
    pub outcome: Option<String>,    // JSON
    pub tokens_consumed: i64,
    pub cost_estimate: f64,
    pub model_cost: f64,
    pub tool_cost: f64,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
    /// Creation-time hosted web search snapshot (migration 086).
    pub hosted_web_search: Option<i64>,
}

/// Audit entry as stored in the database
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AuditRow {
    pub id: String,
    pub bot_id: String,
    pub run_id: Option<String>,
    pub thread_id: Option<String>,
    pub event: String, // JSON
    pub timestamp: String,
}

/// ChatRoom as stored — production: goal, policy, terms, budget
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ChatRoomRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub office_template: String,
    pub avatar_url: Option<String>,
    pub avatar_style: Option<String>,
    pub goal: Option<String>,
    pub policy: Option<String>,
    pub terms: Option<String>,
    pub budget: Option<f64>,
    pub budget_distribution: Option<String>,
    /// JSON array of project folder paths (migration 016; None on old DBs)
    pub project_folders: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// ChatRoom member
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ChatRoomMemberRow {
    pub chatroom_id: String,
    pub bot_id: String,
    pub rank: String,
    pub specialty: String,
    pub joined_at: String,
}

/// The stored text for a bot status.
///
/// One place, because the mapping was inlined in `to_domain` and again in
/// `from_domain`, and a new variant would have been added to one of them.
pub fn bot_status_to_db(status: ravenbot_core::BotStatus) -> &'static str {
    match status {
        ravenbot_core::BotStatus::Idle => "idle",
        ravenbot_core::BotStatus::Thinking => "thinking",
        ravenbot_core::BotStatus::RunningTool => "running_tool",
        ravenbot_core::BotStatus::WaitingOnUser => "waiting_on_user",
        ravenbot_core::BotStatus::Paused => "paused",
    }
}

/// The bot status for a stored string.
///
/// An unrecognised value reads as `Idle` rather than failing: a status column
/// is a display hint, and a bot that cannot be identified should look
/// available rather than be unusable.
pub fn bot_status_from_db(raw: Option<&str>) -> ravenbot_core::BotStatus {
    use ravenbot_core::BotStatus;
    match raw.unwrap_or_default() {
        "thinking" => BotStatus::Thinking,
        "running_tool" => BotStatus::RunningTool,
        "waiting_on_user" => BotStatus::WaitingOnUser,
        "paused" => BotStatus::Paused,
        _ => BotStatus::Idle,
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;
    use ravenbot_core::BotStatus;

    #[test]
    fn every_status_survives_a_round_trip() {
        for s in [
            BotStatus::Idle,
            BotStatus::Thinking,
            BotStatus::RunningTool,
            BotStatus::WaitingOnUser,
            BotStatus::Paused,
        ] {
            assert_eq!(bot_status_from_db(Some(bot_status_to_db(s.clone()))), s);
        }
    }

    #[test]
    fn an_unknown_or_missing_value_reads_as_idle() {
        // A status column is a display hint. A bot that cannot be identified
        // should look available rather than be unusable.
        assert_eq!(bot_status_from_db(None), BotStatus::Idle);
        assert_eq!(bot_status_from_db(Some("")), BotStatus::Idle);
        assert_eq!(bot_status_from_db(Some("EmulatingTools")), BotStatus::Idle);
    }

    fn row_with(engine: &str, cli_config: Option<&str>) -> BotRow {
        let bot = ravenbot_core::Bot::new("Test", "cli_config test");
        let mut row = BotRow::from_domain(&bot).expect("domain bot to row");
        row.engine = Some(engine.to_string());
        row.cli_config = cli_config.map(str::to_string);
        row
    }

    #[test]
    fn corrupt_cli_config_for_a_cli_bot_fails_loudly_instead_of_defaulting() {
        // Previously this parsed as None and the runtime silently ran its
        // default CLI agent. A bot the owner pointed at a specific CLI agent
        // must instead surface the corrupt stored JSON as an error.
        assert!(row_with("cli", Some("{not json")).to_domain().is_err());
        assert!(row_with("cli", Some("")).to_domain().is_err());
    }

    #[test]
    fn missing_cli_config_stays_none_and_valid_cli_config_round_trips() {
        let missing = row_with("cli", None).to_domain().expect("null cli_config");
        assert_eq!(missing.cli_config, None);

        // Serialize via the type itself: `CliAgentKind`'s serde name is
        // `open_code`, even though `as_str()` returns "opencode".
        let valid_json =
            serde_json::to_string(&ravenbot_core::CliAgentConfig::default()).expect("serialize");
        let valid = row_with("cli", Some(&valid_json))
            .to_domain()
            .expect("valid cli_config");
        assert_eq!(
            valid.cli_config.expect("parsed cli_config").kind,
            ravenbot_core::CliAgentKind::OpenCode
        );
    }

    #[test]
    fn corrupt_cli_config_on_a_native_bot_is_unused_and_stays_lenient() {
        // The native engine never reads cli_config, so a stray corrupt value
        // there must not make an otherwise usable bot unreadable.
        let bot = row_with("native", Some("{not json"))
            .to_domain()
            .expect("native bot ignores cli_config");
        assert_eq!(bot.engine, ravenbot_core::BotEngine::Native);
        assert_eq!(bot.cli_config, None);
    }

    #[test]
    fn the_stored_form_is_the_snake_case_the_frontend_expects() {
        // The frontend switches on these exact strings, and `BotStatus` now
        // serialises to the same snake_case form at the IPC boundary.
        assert_eq!(bot_status_to_db(BotStatus::RunningTool), "running_tool");
        assert_eq!(
            bot_status_to_db(BotStatus::WaitingOnUser),
            "waiting_on_user"
        );
    }
}
