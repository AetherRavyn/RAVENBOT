# CLI Agents

RAVENBOT can run external CLI coding agents as first-class bots. A CLI agent uses the normal Run path, so it works in 1:1 chats, office graph nodes, and external channels.

## Supported adapters (v1)

- **OpenCode** (`opencode`) — default: `opencode run "<prompt>"`
- **Claude Code** (`claude_code`) — default: `claude -p --output-format text "<prompt>"`
- **Codex CLI** (`codex`) — default: `codex exec --skip-git-repo-check "<prompt>"`
- **Pi** (`pi`) — default: `pi -p "<prompt>"`
- **Grok Build (xAI)** (`grok_build`, alias `grok`) — default: `grok -p "<prompt>" --output-format streaming-json`. Note: `streaming-json` output is JSON lines, so v1 plain-text extraction includes that JSON (parsing it is a later refinement).
- **Custom** — runs your command/args. Use `{prompt}` and `{cwd}` placeholders in args; if no `{prompt}` placeholder is present, RAVENBOT appends the prompt as the final argument.

## Config fields

Configure these in Bot Settings (Engine = **CLI Agent**) or in bot `cli_config`:

| Field | Purpose |
|---|---|
| `kind` | Adapter: `opencode`, `claude_code`, `codex`, `pi`, `grok_build`, or `custom`. |
| `command` | Executable name/path override. Empty uses the adapter default (`opencode`, `claude`, `codex`, `pi`, `grok`). |
| `args` | Extra args. For built-in adapters, custom args are passed before the prompt; for `custom`, placeholders are replaced. |
| `working_dir` | Optional working directory. If unset or missing, RAVENBOT uses the run/project workspace (or current directory as a fallback). |
| `env` | Optional environment variables passed to the CLI process. |
| `timeout_secs` | Per-invocation timeout in seconds (default 300; clamped to a safe range). |
| `trusted_host` | Explicit owner opt-in for running a command with host-level access. Keep off unless you trust the command and directory. |

## Safety model (confined vs trusted host)

- **Confined/default use:** point the agent at a project/workspace directory, use a known adapter/command, and keep `trusted_host` off. RAVENBOT launches the CLI in the selected workspace/run directory and captures stdout/stderr as normal run output.
- **Trusted host:** enable only for trusted commands and trusted directories. A CLI agent can use its own local tools and machine permissions; RAVENBOT does not treat it as a harmless sandboxed model. Do not point untrusted commands at system roots or sensitive folders.
- **Runtime controls:** runs use the normal RAVENBOT run lifecycle. The global kill switch cancels runs, and the process is killed on timeout/drop.
- **Review before saving:** check command, args, working directory, and env before using custom commands.

## Probe / Test

Use the **Test** button next to "Command override" in Bot Settings to probe the configured CLI. The UI calls the `probe_cli_agent` Tauri command, runs `<command> --version`, and shows the result inline (OK/error plus the first output line).

You can also probe from a Tauri dev console with:

```js
await __TAURI__.core.invoke('probe_cli_agent', { kind: 'opencode', command: null })
```

## Troubleshooting

- **"Failed to start CLI agent ..."** — the command is not installed or not on `PATH`. Install the CLI, or set a full command path.
- **Test shows an error but command exists** — verify the command supports `--version`, or run it manually in a terminal to check login/setup state.
- **CLI times out** — increase `timeout_secs`, reduce the task size, or confirm the CLI is not waiting for interactive input.
- **No output / unexpected output** — RAVENBOT returns stdout when present; otherwise it surfaces stderr/exit status. Run the same command manually in the configured working directory.
- **Wrong files touched** — set `working_dir` to the intended project/workspace and keep the task scoped.
- **Custom command fails** — ensure args include `{prompt}` where needed and quote/structure arguments appropriately; prefer a simple command plus args over shell fragments.
