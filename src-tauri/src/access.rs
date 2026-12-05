//! Server-side role checks for shared workspaces.
//!
//! The Tauri IPC surface is large, so this gate is fail-closed: an owner may
//! invoke anything, an operator may invoke an explicit run/message allowlist
//! plus read-only commands, and a viewer may invoke read-only commands plus
//! argument-checked deny/cancel paths. A command not listed for the role is
//! denied even if the UI forgot to hide its button.

/// Explicitly safe for a viewer even though it does not match a read prefix.
const VIEWER_EXTRA: &[&str] = &[
    "account_mode",
    "ravenbot_account_mode",
    "get_current_account",
    "logout_account",
    "open_main_window",
    "computer_capabilities",
    "default_workspace_for",
    // The backend permits only denial or bare cancellation for these commands.
    "decide_approval",
    "answer_question",
];

/// Read-shaped commands that still expose credentials or administrative state.
const VIEWER_DENY: &[&str] = &[
    "get_mcp_server_env",
    "reveal_vault_item",
    "get_attention_webhook",
    "get_attention_email",
    "get_agent_email",
    "list_email_drafts",
    "get_email_draft",
    "get_commerce_settings",
    "list_spend_requests",
    "get_service_status",
    "get_autostart_enabled",
    "get_remote_status",
    "list_workspace_members",
    "list_audit_entries",
    "export_audit_log",
    "verify_audit_export",
    "get_otel_export_status",
];

/// Operator-only actions: running and steering work inside the workspace.
///
/// Owner-only *by omission* (the fail-closed default below): the
/// file-reverting commands `revert_run_files` / `revert_file_change` and
/// `rewind_thread`, which can delete messages, runs and files. Listing
/// them here would grant them to operators, so they stay absent;
/// `rewind_thread` additionally checks `ensure_owner` in its command.
const OPERATOR_EXTRA: &[&str] = &[
    "get_model_catalog",
    "get_configured_providers",
    "fetch_provider_models",
    "fetch_all_provider_models",
    "probe_ollama",
    "probe_cli_agent",
    "create_thread",
    "fork_thread",
    "export_thread",
    "import_thread",
    "send_message",
    "steer_thread",
    "regenerate_message",
    "edit_and_resend",
    "execute_graph",
    "duplicate_bot",
    "start_thread_goal",
    "resume_thread_goal",
    "update_office_goal",
    "resume_office_goal",
    "reopen_office_goal",
    "set_office_autonomy",
    "set_office_queue_paused",
    "retry_work_item",
    "unblock_work_item",
    "request_work_changes",
    "approve_work_review",
    "save_workflow",
    "set_workflow_schedule",
    "mark_workflow_schedule_error",
    "claim_due_workflow",
    "enable_workflow_webhook",
    "begin_workflow_run",
    "finish_workflow_run",
    "send_to_chatroom",
    "post_channel_message",
    "create_channel_task",
    "start_channel_task",
    "channel_task_action",
    "decide_approval",
    "answer_question",
    "cancel_run",
    "create_agent_task",
    "undo_agent_task_start",
    "cancel_agent_task",
    "pause_run",
    "resume_run",
    "run_routine_now",
    "run_office_queue_item_next",
    "cancel_office_queue_item",
    "dismiss_office_queue_item",
    "compact_thread_context",
    "toggle_message_reaction",
    "set_bot_pinned",
    "set_bot_hidden",
    "mark_bot_read",
    "reorder_bots",
    "create_sidebar_section",
    "rename_sidebar_section",
    "delete_sidebar_section",
    "set_sidebar_section_collapsed",
    "move_bot_in_sidebar",
    "rename_thread",
    "delete_thread",
    "write_workspace_file",
    "fill_browser_from_vault",
    "send_attention_notification",
    "claim_work_item",
    "release_work_item",
    "computer_takeover",
    "set_computer_takeover",
    "start_bot_desktop",
    "stop_bot_desktop",
    "browser_dock_open",
    "browser_dock_new_tab",
    "browser_dock_activate_tab",
    "browser_dock_close_tab",
    "browser_dock_reorder_tabs",
    "browser_dock_set_bounds",
    "browser_dock_back",
    "browser_dock_forward",
    "browser_dock_reload",
    "browser_dock_hide",
    "browser_dock_eval",
    "browser_dock_user_eval",
    "browser_dock_set_takeover",
    "browser_dock_record_start",
    "browser_dock_record_status",
    "browser_dock_record_stop",
    "browser_dock_record_cancel",
    "replay_demonstration",
    "propose_skill_from_run",
    "save_learned_skill",
    "export_otel_now",
    "test_otel_export",
    "get_otel_export_status",
    // User-initiated STT/TTS actions spend the workspace's voice budget in a
    // shared thread, so an operator may start them; a viewer stays read-only.
    "transcribe_audio",
    "transcribe_meeting_file",
    "synthesize_speech",
];

fn is_read_command(command: &str) -> bool {
    command.starts_with("get_")
        || command.starts_with("list_")
        || command.starts_with("search_")
        || command.starts_with("read_")
        || command.starts_with("browse_")
        || command.starts_with("file_change_")
        || command.starts_with("preview_")
}

pub fn role_allows(role: &str, command: &str) -> bool {
    match role {
        "owner" => true,
        "operator" => {
            OPERATOR_EXTRA.contains(&command)
                || VIEWER_EXTRA.contains(&command)
                || (is_read_command(command) && !VIEWER_DENY.contains(&command))
        }
        "viewer" => {
            VIEWER_EXTRA.contains(&command)
                || (is_read_command(command) && !VIEWER_DENY.contains(&command))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_can_invoke_everything() {
        assert!(role_allows("owner", "set_provider_api_key"));
        assert!(role_allows("owner", "send_message"));
        assert!(role_allows("owner", "delete_account"));
    }

    #[test]
    fn viewers_are_read_only_and_cannot_read_secrets() {
        assert!(role_allows("viewer", "list_messages"));
        assert!(role_allows("viewer", "list_mcp_event_triggers"));
        assert!(role_allows("viewer", "list_thread_shares"));
        assert!(!role_allows("viewer", "create_mcp_event_trigger"));
        assert!(!role_allows("viewer", "create_thread_share"));
        assert!(role_allows("viewer", "get_current_account"));
        assert!(role_allows("viewer", "read_workspace_file"));
        assert!(!role_allows("viewer", "send_message"));
        assert!(!role_allows("viewer", "create_bot"));
        assert!(!role_allows("viewer", "set_provider_api_key"));
        assert!(!role_allows("viewer", "get_mcp_server_env"));
        assert!(!role_allows("viewer", "reveal_vault_item"));
        assert!(!role_allows("viewer", "list_workspace_members"));
        assert!(!role_allows("viewer", "add_workspace_member"));
        assert!(!role_allows("viewer", "set_workspace_member_role"));
    }

    #[test]
    fn operators_can_run_work_but_not_administer_the_workspace() {
        assert!(role_allows("operator", "probe_cli_agent"));
        assert!(!role_allows("viewer", "probe_cli_agent"));
        assert!(role_allows("operator", "send_message"));
        assert!(role_allows("operator", "decide_approval"));
        assert!(role_allows("operator", "list_messages"));
        assert!(!role_allows("operator", "set_provider_api_key"));
        assert!(!role_allows("operator", "create_bot"));
        assert!(!role_allows("operator", "create_mcp_event_trigger"));
        assert!(!role_allows("operator", "set_bot_budget"));
        assert!(!role_allows("operator", "get_mcp_server_env"));
        assert!(!role_allows("operator", "list_workspace_members"));
        assert!(!role_allows("operator", "add_workspace_member"));
        assert!(!role_allows("operator", "set_workspace_member_role"));
        assert!(!role_allows("operator", "unknown_future_command"));
    }

    #[test]
    fn sidebar_organization_matches_the_operator_boundary() {
        for command in [
            "reorder_bots",
            "create_sidebar_section",
            "rename_sidebar_section",
            "delete_sidebar_section",
            "set_sidebar_section_collapsed",
            "move_bot_in_sidebar",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
            assert!(!role_allows("unknown", command), "{command}");
        }
        for role in ["owner", "operator", "viewer"] {
            assert!(role_allows(role, "list_sidebar_sections"), "{role}");
            assert!(role_allows(role, "list_bot_contacts"), "{role}");
        }
    }

    #[test]
    fn task_commands_match_the_operator_boundary() {
        for command in [
            "create_agent_task",
            "undo_agent_task_start",
            "cancel_agent_task",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
            assert!(!role_allows("unknown", command), "{command}");
        }
        for role in ["owner", "operator", "viewer"] {
            assert!(role_allows(role, "list_agent_tasks"), "{role}");
        }
    }

    #[test]
    fn hosted_search_run_and_config_commands_match_the_operator_boundary() {
        for command in [
            "duplicate_bot",
            "start_thread_goal",
            "resume_thread_goal",
            "update_office_goal",
            "resume_office_goal",
            "reopen_office_goal",
            "set_office_autonomy",
            "set_office_queue_paused",
            "retry_work_item",
            "unblock_work_item",
            "request_work_changes",
            "approve_work_review",
            "save_workflow",
            "set_workflow_schedule",
            "mark_workflow_schedule_error",
            "claim_due_workflow",
            "enable_workflow_webhook",
            "begin_workflow_run",
            "finish_workflow_run",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
            assert!(!role_allows("unknown", command), "{command}");
        }
    }

    #[test]
    fn viewers_can_reach_argument_checked_deny_and_cancel_paths() {
        for command in ["decide_approval", "answer_question"] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(role_allows("viewer", command), "{command}");
            assert!(!role_allows("unknown", command), "{command}");
        }
    }

    #[test]
    fn operators_can_claim_and_release_tasks_but_viewers_cannot() {
        assert!(role_allows("operator", "claim_work_item"));
        assert!(role_allows("operator", "release_work_item"));
        assert!(role_allows("owner", "claim_work_item"));
        assert!(role_allows("owner", "release_work_item"));
        assert!(!role_allows("viewer", "claim_work_item"));
        assert!(!role_allows("viewer", "release_work_item"));
    }

    #[test]
    fn only_owners_and_operators_can_learn_or_save_skills() {
        assert!(role_allows("owner", "propose_skill_from_run"));
        assert!(role_allows("owner", "save_learned_skill"));
        assert!(role_allows("operator", "propose_skill_from_run"));
        assert!(role_allows("operator", "save_learned_skill"));
        // A draft is derived from workspace data and saving writes a file, so a
        // viewer must not reach either command.
        assert!(!role_allows("viewer", "propose_skill_from_run"));
        assert!(!role_allows("viewer", "save_learned_skill"));
    }

    #[test]
    fn recording_and_replay_are_operator_actions() {
        for command in [
            "browser_dock_record_start",
            "browser_dock_record_status",
            "browser_dock_record_stop",
            "browser_dock_record_cancel",
            "replay_demonstration",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
    }

    #[test]
    fn enterprise_export_config_is_owner_only_while_export_and_status_are_operator_actions() {
        for command in [
            "get_otel_export_status",
            "export_otel_now",
            "test_otel_export",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
        assert!(role_allows("owner", "set_otel_export_config"));
        assert!(!role_allows("operator", "set_otel_export_config"));
        assert!(!role_allows("viewer", "set_otel_export_config"));
        // The status exposes the collector endpoint, which is workspace
        // metadata a viewer must not read.
        assert!(!role_allows("viewer", "get_otel_export_status"));
    }

    #[test]
    fn remote_sso_configuration_is_owner_only_like_remote_access() {
        for command in ["configure_remote_access", "configure_remote_sso"] {
            assert!(role_allows("owner", command), "{command}");
            assert!(!role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
        // The status summary (including the non-secret SSO issuer, client id
        // and redirect URL) follows the existing owner-only remote status gate.
        assert!(role_allows("owner", "get_remote_status"));
        assert!(!role_allows("operator", "get_remote_status"));
        assert!(!role_allows("viewer", "get_remote_status"));
    }

    #[test]
    fn remote_scim_configuration_and_tokens_are_owner_only() {
        for command in [
            "configure_remote_scim",
            "create_remote_scim_token",
            "revoke_remote_scim_token",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(!role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
    }

    #[test]
    fn agent_admin_tools_match_the_ipc_role_boundary() {
        // Read tools: the same commands a viewer may invoke.
        for command in ["list_bots", "get_bot", "list_routines"] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(role_allows("viewer", command), "{command}");
        }
        // Create/update/delete configuration is owner-only.
        for command in [
            "create_bot",
            "update_bot",
            "delete_bot",
            "create_routine",
            "update_routine",
            "delete_routine",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(!role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
        // Operate tools: cancel/run work, like cancel_run and run_routine_now.
        for command in ["cancel_run", "run_routine_now"] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
        // A paired-chat identity is not a workspace role.
        assert!(!role_allows("chat", "list_bots"));
        assert!(!role_allows("chat", "create_bot"));
    }

    #[test]
    fn api_key_answers_are_owner_only() {
        assert!(role_allows("owner", "submit_api_key_answer"));
        assert!(!role_allows("operator", "submit_api_key_answer"));
        assert!(!role_allows("viewer", "submit_api_key_answer"));
    }

    #[test]
    fn agent_email_configuration_and_drafts_are_owner_only() {
        for command in [
            "set_agent_email",
            "clear_agent_email",
            "test_agent_email",
            "update_email_draft",
            "discard_email_draft",
            "send_email_draft",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(!role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
        for command in ["get_agent_email", "list_email_drafts", "get_email_draft"] {
            assert!(role_allows("owner", command), "{command}");
            assert!(!role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
    }

    #[test]
    fn commerce_settings_and_spend_decisions_are_owner_only() {
        for command in [
            "get_commerce_settings",
            "set_commerce_settings",
            "list_spend_requests",
            "approve_spend_request",
            "deny_spend_request",
            "mark_spend_purchased",
            "cancel_spend_request",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(!role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
    }

    #[test]
    fn voice_transcription_and_speech_are_operator_actions() {
        for command in [
            "transcribe_audio",
            "transcribe_meeting_file",
            "synthesize_speech",
        ] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
        }
    }

    #[test]
    fn thread_fork_export_and_import_match_create_thread_boundary() {
        // Fork and import create threads, and a sanitized export carries a
        // whole transcript out of the workspace: all three sit with
        // `create_thread` as operator actions, never viewer actions.
        for command in ["fork_thread", "export_thread", "import_thread"] {
            assert!(role_allows("owner", command), "{command}");
            assert!(role_allows("operator", command), "{command}");
            assert!(!role_allows("viewer", command), "{command}");
            assert!(!role_allows("unknown", command), "{command}");
        }
        assert!(role_allows("operator", "create_thread"));
    }

    #[test]
    fn thread_rewind_is_owner_only_like_run_file_revert() {
        // A rewind truncates the transcript and can revert/delete files,
        // so it sits with `revert_run_files` on the owner side of the
        // boundary — deliberately absent from OPERATOR_EXTRA even though
        // `delete_thread` is an operator action.
        assert!(role_allows("owner", "rewind_thread"));
        assert!(!role_allows("operator", "rewind_thread"));
        assert!(!role_allows("viewer", "rewind_thread"));
        assert!(!role_allows("unknown", "rewind_thread"));
        assert!(role_allows("owner", "revert_run_files"));
        assert!(!role_allows("operator", "revert_run_files"));
    }

    #[test]
    fn an_unknown_role_is_denied() {
        assert!(!role_allows("guest", "list_messages"));
    }
}
