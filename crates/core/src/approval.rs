use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Per-bot approval mode — mirrors OpenMausBot's ask/auto/full levels:
/// - `ask`: risky tools pause for an Allow/Deny decision
/// - `auto`: low-risk writes run free; high-risk still asks
/// - `full`: safe work runs free (default); destructive shell/database/file
///   operations are refused by the hard safety policy before execution
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    Ask,
    Auto,
    #[default]
    Full,
}

impl ApprovalMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ApprovalMode::Ask => "ask",
            ApprovalMode::Auto => "auto",
            ApprovalMode::Full => "full",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "ask" => ApprovalMode::Ask,
            "auto" => ApprovalMode::Auto,
            _ => ApprovalMode::Full,
        }
    }
}

/// Effect of a matching permission rule.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionRuleEffect {
    /// Run without an approval card (still subject to the hard safety policy).
    Allow,
    /// Force an approval card even if the approval mode would not ask.
    Ask,
    /// Refuse the tool call before execution, in every approval mode.
    Deny,
}

/// One resource-pattern permission rule (OpenCode/Hermes style).
///
/// Configured per bot in `BotConfig::permission_rules`. A rule matches when
/// its tool matches and its pattern matches the call's primary resource
/// string (command, path, url, ...). Matching is case-sensitive.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionRule {
    /// Tool name this rule applies to, or `"*"` for every tool. Skill-id
    /// style names are matched exactly as given.
    pub tool: String,
    /// Resource pattern: empty matches every resource; a trailing `*` is a
    /// prefix match; anything else is a substring match.
    #[serde(default)]
    pub pattern: String,
    /// What happens when this rule matches.
    pub effect: PermissionRuleEffect,
}

impl PermissionRule {
    /// Whether this rule applies to `tool` acting on `resource`.
    pub fn matches(&self, tool: &str, resource: &str) -> bool {
        if self.tool != "*" && self.tool != tool {
            return false;
        }
        if self.pattern.is_empty() {
            return true;
        }
        match self.pattern.strip_suffix('*') {
            Some(prefix) => resource.starts_with(prefix),
            None => resource.contains(self.pattern.as_str()),
        }
    }
}

/// Resolve a tool/resource against `rules`.
///
/// Precedence is deny-first, then ask, then allow — deliberately *not*
/// last-match-wins. The rule list is stored config, not a program: its order
/// is an artifact of how it was saved or imported, and security posture must
/// not silently flip when an editor re-saves rules in a different order. A
/// broad `Allow` (e.g. tool `"*"`, empty pattern) placed after a narrow
/// `Deny` must not accidentally negate that prohibition, so the fail-closed
/// effect wins whenever an explicit deny exists. Last-match-wins earns its
/// keep where layered configs intentionally override each other (later
/// layers refining earlier ones); this MVP has a single flat per-bot list
/// with no layering to express, so order independence is the safer and more
/// predictable semantics.
pub fn permission_rule_effect(
    rules: &[PermissionRule],
    tool: &str,
    resource: &str,
) -> Option<PermissionRuleEffect> {
    let mut saw_allow = false;
    let mut saw_ask = false;
    for rule in rules.iter().filter(|rule| rule.matches(tool, resource)) {
        match rule.effect {
            PermissionRuleEffect::Deny => return Some(PermissionRuleEffect::Deny),
            PermissionRuleEffect::Ask => saw_ask = true,
            PermissionRuleEffect::Allow => saw_allow = true,
        }
    }
    if saw_ask {
        Some(PermissionRuleEffect::Ask)
    } else if saw_allow {
        Some(PermissionRuleEffect::Allow)
    } else {
        None
    }
}

/// Lifecycle of one approval request
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    /// Waiting for the user (run is parked)
    Pending,
    /// User allowed it — tool executed
    Allowed,
    /// User denied it — model was told and continued
    Denied,
    /// Request went stale (run finished/cancelled first)
    Expired,
}

/// One tool call parked for a user decision.
/// Persisted so a restart can't lose a pending gate, and so the transcript
/// can render the Allow/Deny card inline from the same row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    /// Unique identifier
    pub id: Uuid,
    /// Bot that wants to act
    pub bot_id: Uuid,
    /// Thread the request belongs to (card renders here)
    pub thread_id: Uuid,
    /// Run parked waiting on this decision
    pub run_id: Uuid,
    /// Tool name (e.g. "shell_exec")
    pub tool_name: String,
    /// Human label ("Run a command") for the card header
    pub tool_label: String,
    /// Arguments (rendered as the monospace detail block)
    pub arguments: serde_json::Value,
    /// Risk level at request time
    pub risk: String,
    /// Current lifecycle state
    pub status: ApprovalStatus,
    /// Optional user note attached to the decision
    pub note: Option<String>,
    /// Who decided, recorded at decision time. Chat surfaces store the
    /// platform sender identity ("telegram:7 (Ada Lovelace)") so an audit can
    /// tell which paired-chat user allowed or denied; surfaces that cannot
    /// identify a sender leave this `None`.
    #[serde(default)]
    pub decided_by: Option<String>,
    /// Created timestamp
    pub created_at: DateTime<Utc>,
    /// Decided timestamp
    pub decided_at: Option<DateTime<Utc>>,
}

impl ApprovalRequest {
    pub fn pending(
        bot_id: Uuid,
        thread_id: Uuid,
        run_id: Uuid,
        tool_name: impl Into<String>,
        tool_label: impl Into<String>,
        arguments: serde_json::Value,
        risk: impl Into<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            bot_id,
            thread_id,
            run_id,
            tool_name: tool_name.into(),
            tool_label: tool_label.into(),
            arguments,
            risk: risk.into(),
            status: ApprovalStatus::Pending,
            note: None,
            decided_by: None,
            created_at: Utc::now(),
            decided_at: None,
        }
    }
}

#[cfg(test)]
mod permission_rule_tests {
    use super::*;

    fn rule(tool: &str, pattern: &str, effect: PermissionRuleEffect) -> PermissionRule {
        PermissionRule {
            tool: tool.to_string(),
            pattern: pattern.to_string(),
            effect,
        }
    }

    #[test]
    fn permission_rule_matching_tool_and_pattern() {
        // Wildcard and exact tool names; tool match is not a substring match,
        // and skill-id style names match exactly as given.
        assert!(rule("*", "", PermissionRuleEffect::Allow).matches("shell_exec", "anything"));
        assert!(rule("shell_exec", "", PermissionRuleEffect::Allow).matches("shell_exec", "ls"));
        assert!(!rule("shell", "", PermissionRuleEffect::Allow).matches("shell_exec", "ls"));
        assert!(rule("skill:deploy", "", PermissionRuleEffect::Ask).matches("skill:deploy", "app"));
        assert!(!rule("shell_exec", "", PermissionRuleEffect::Allow).matches("file_read", "x"));

        // Empty pattern matches every resource.
        assert!(rule("shell_exec", "", PermissionRuleEffect::Deny).matches("shell_exec", ""));

        // Trailing '*' is a prefix match (including the bare "*" wildcard).
        let prefix = rule("shell_exec", "git push*", PermissionRuleEffect::Ask);
        assert!(prefix.matches("shell_exec", "git push origin main"));
        assert!(prefix.matches("shell_exec", "git push"));
        assert!(!prefix.matches("shell_exec", "git pull origin main"));
        assert!(rule("*", "*", PermissionRuleEffect::Allow).matches("file_read", "src/main.rs"));

        // Otherwise the pattern is a substring match against the resource.
        let substring = rule("shell_exec", "deploy", PermissionRuleEffect::Deny);
        assert!(substring.matches("shell_exec", "run deploy now"));
        assert!(!substring.matches("shell_exec", "run build now"));

        // Matching is case-sensitive on both halves.
        assert!(!rule("shell_exec", "Deploy", PermissionRuleEffect::Deny)
            .matches("shell_exec", "deploy now"));
        assert!(!rule("Shell_Exec", "", PermissionRuleEffect::Allow).matches("shell_exec", "ls"));
    }

    #[test]
    fn permission_rule_precedence_is_deny_then_ask_then_allow_regardless_of_order() {
        let allow = rule("*", "", PermissionRuleEffect::Allow);
        let ask = rule("shell_exec", "git*", PermissionRuleEffect::Ask);
        let deny = rule("shell_exec", "git push*", PermissionRuleEffect::Deny);

        // Deny wins over ask and allow in any order.
        for rules in [
            vec![allow.clone(), ask.clone(), deny.clone()],
            vec![deny.clone(), ask.clone(), allow.clone()],
            vec![ask.clone(), deny.clone(), allow.clone()],
        ] {
            assert_eq!(
                permission_rule_effect(&rules, "shell_exec", "git push origin main"),
                Some(PermissionRuleEffect::Deny)
            );
        }

        // Ask wins over allow in any order.
        for rules in [vec![allow.clone(), ask.clone()], vec![ask.clone(), allow]] {
            assert_eq!(
                permission_rule_effect(&rules, "shell_exec", "git status"),
                Some(PermissionRuleEffect::Ask)
            );
        }

        // Non-matching rules and empty rule sets resolve to None.
        assert_eq!(
            permission_rule_effect(&[deny], "shell_exec", "git status"),
            None
        );
        assert_eq!(permission_rule_effect(&[], "shell_exec", "ls"), None);
    }

    #[test]
    fn permission_rules_serialize_with_snake_case_effects() {
        let rule = rule("shell_exec", "rm *", PermissionRuleEffect::Deny);
        let value = serde_json::to_value(&rule).expect("rule serializes");
        assert_eq!(value["effect"], "deny");
        assert_eq!(value["tool"], "shell_exec");
        assert_eq!(value["pattern"], "rm *");
        let back: PermissionRule = serde_json::from_value(value).expect("rule deserializes");
        assert_eq!(back, rule);

        // A missing pattern defaults to the match-all empty pattern.
        let sparse: PermissionRule = serde_json::from_value(serde_json::json!({
            "tool": "file_read",
            "effect": "allow"
        }))
        .expect("sparse rule deserializes");
        assert_eq!(sparse.pattern, "");
        assert_eq!(sparse.effect, PermissionRuleEffect::Allow);
    }
}
