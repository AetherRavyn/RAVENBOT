//! Task runner — run project tasks, scripts, and build commands with output capture

use crate::traits::{Skill, SkillContext, SkillError, SkillResult, TaskPreview};
use async_trait::async_trait;
use ravenbot_core::Permission;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub struct TaskRunnerSkill;

/// Signal a task's private process group and wait until no member remains.
/// Cleanup deliberately has no timeout: returning while a descendant is still
/// alive would release the runtime mutation lock and permit a TOCTOU write.
#[cfg(unix)]
async fn terminate_autonomous_process_group(pid: u32) -> Result<(), SkillError> {
    if pid == 0 || i32::try_from(pid).is_err() {
        return Err(SkillError::Execution(
            "Autonomous task returned an invalid process-group id.".into(),
        ));
    }
    // SAFETY: `pid` is the process group created by `process_group(0)`.
    // A negative pid addresses that group, never the app's group.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
    loop {
        // SAFETY: signal 0 performs the same group-scoped existence check
        // without sending a signal.
        let alive = unsafe { libc::kill(-(pid as i32), 0) };
        if alive == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Docker containers are owned by the daemon, not the Docker client's process
/// group. Remove the named container and keep waiting/retrying until the daemon
/// confirms it is gone; the caller must not release the mutation lock earlier.
async fn terminate_autonomous_container(
    docker: &Path,
    container_name: &str,
) -> Result<(), SkillError> {
    loop {
        let mut command = tokio::process::Command::new(docker);
        command.args(["rm", "-f", container_name]);
        command.kill_on_drop(true);
        let output =
            tokio::time::timeout(std::time::Duration::from_secs(30), command.output()).await;
        match output {
            Ok(Ok(output)) if output.status.success() => return Ok(()),
            Ok(Ok(output)) => {
                let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
                if stderr.contains("no such container") {
                    return Ok(());
                }
                tracing::error!(
                    container = %container_name,
                    error = %stderr.trim(),
                    "Docker task cleanup failed; keeping the workspace mutation lock held"
                );
            }
            Ok(Err(error)) => {
                tracing::error!(
                    container = %container_name,
                    error = %error,
                    "Docker task cleanup could not start; keeping the workspace mutation lock held"
                );
            }
            Err(_) => {
                tracing::error!(
                    container = %container_name,
                    "Docker task cleanup timed out; keeping the workspace mutation lock held"
                );
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

/// Run one autonomous task in its own process group and terminate the whole
/// group before releasing the runtime mutation lock. Static checks reject
/// explicit detachment; this is the OS backstop for ordinary child-process APIs
/// in any language. `setsid`/session creation is never allowed to escape.
#[cfg(unix)]
async fn run_autonomous_output(
    mut command: tokio::process::Command,
    timeout_secs: u64,
    docker_cleanup: Option<(PathBuf, String)>,
) -> Result<std::process::Output, SkillError> {
    command.process_group(0);
    command.kill_on_drop(true);
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped());
    let child = command
        .spawn()
        .map_err(|error| SkillError::Execution(error.to_string()))?;
    let pid = child
        .id()
        .ok_or_else(|| SkillError::Execution("Task started without a process id.".into()))?;

    let wait = child.wait_with_output();
    let output =
        match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), wait).await {
            Ok(output) => output.map_err(|error| SkillError::Execution(error.to_string()))?,
            Err(_) => {
                // Dropping `wait_with_output` drops the child; `kill_on_drop`
                // terminates the direct process. Terminate and wait for the
                // group before the mutation lock can be released.
                terminate_autonomous_process_group(pid).await?;
                if let Some((docker, name)) = &docker_cleanup {
                    terminate_autonomous_container(docker, name).await?;
                }
                return Err(SkillError::Execution(format!(
                    "Task timed out after {timeout_secs}s"
                )));
            }
        };

    // The direct shell may have exited while a child closed its inherited
    // pipes. Terminate and wait for any remaining group before the caller
    // releases the lock.
    terminate_autonomous_process_group(pid).await?;
    if let Some((docker, name)) = &docker_cleanup {
        terminate_autonomous_container(docker, name).await?;
    }
    Ok(output)
}

#[cfg(not(unix))]
async fn run_autonomous_output(
    command: tokio::process::Command,
    timeout_secs: u64,
    _docker_cleanup: Option<(PathBuf, String)>,
) -> Result<std::process::Output, SkillError> {
    tokio::time::timeout(
        std::time::Duration::from_secs(timeout_secs),
        command.output(),
    )
    .await
    .map_err(|_| SkillError::Execution(format!("Task timed out after {timeout_secs}s")))?
    .map_err(|error| SkillError::Execution(error.to_string()))
}

impl TaskRunnerSkill {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Skill for TaskRunnerSkill {
    fn id(&self) -> &str {
        "task_runner"
    }
    fn name(&self) -> &str {
        "Task Runner"
    }
    fn description(&self) -> &str {
        "Run project tasks, scripts, and build commands: npm scripts, Makefile targets, cargo tasks, custom commands"
    }
    fn version(&self) -> &str {
        "1.0.0"
    }
    fn required_permissions(&self) -> Vec<Permission> {
        vec![
            Permission::Shell,
            Permission::FileSystem {
                paths: vec![".".to_string()],
            },
        ]
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["run", "list", "wait", "status", "processes", "stop", "watch", "schedule"],
                    "description": "Task action: run, list project tasks, wait for a background process, inspect status, list background processes, stop one, watch, or schedule"
                },
                "task": {"type": "string", "description": "Task name or command to run"},
                "cwd": {"type": "string", "description": "Working directory"},
                "timeout": {"type": "integer", "description": "Timeout in seconds (default: 60, max: 3600 for waits, 600 for runs)"},
                "env": {"type": "object", "description": "Additional environment variables"},
                "background": {"type": "boolean", "description": "Run in background and return a process id immediately (default: false)"},
                "process_id": {"type": "string", "description": "Background process id returned by a background run"},
                "pattern": {"type": "string", "description": "Wait until this text appears in the process output"},
                "schedule": {"type": "string", "description": "Cron expression for scheduling"}
            },
            "required": ["action"]
        })
    }

    async fn execute(
        &self,
        ctx: &SkillContext,
        args: serde_json::Value,
    ) -> Result<SkillResult, SkillError> {
        let action = args
            .get("action")
            .and_then(|v| v.as_str())
            .ok_or_else(|| SkillError::InvalidArguments("Missing 'action'".into()))?;

        match action {
            "run" => self.run_task(ctx, args).await,
            "list" => self.list_tasks(ctx, args).await,
            "wait" => self.wait_task(args).await,
            "status" => self.status_task(args).await,
            "processes" => self.processes_task(ctx, args).await,
            "stop" => self.stop_task(args).await,
            "watch" => Ok(SkillResult::failure(
                "Watch mode not yet implemented; run in the background and use wait with a pattern instead."
                    .to_string(),
            )),
            "schedule" => Ok(SkillResult::failure(
                "Use the scheduler skill for cron scheduling".to_string(),
            )),
            _ => Err(SkillError::InvalidArguments(format!(
                "Unknown action: {}",
                action
            ))),
        }
    }
}

impl TaskRunnerSkill {
    async fn run_task(
        &self,
        ctx: &SkillContext,
        args: serde_json::Value,
    ) -> Result<SkillResult, SkillError> {
        let task = args
            .get("task")
            .and_then(|v| v.as_str())
            .ok_or_else(|| SkillError::InvalidArguments("Missing 'task'".into()))?;
        let raw_cwd = args.get("cwd").and_then(|v| v.as_str()).unwrap_or(".");
        let timeout = args
            .get("timeout")
            .and_then(|v| v.as_u64())
            .unwrap_or(60)
            .min(600);
        let background = args
            .get("background")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if ctx.autonomous && background {
            return Ok(SkillResult::failure(
                "Autonomous office tasks must run in the foreground so the approved script snapshot remains locked until exit. Use a durable agent task for background work."
                    .to_string(),
            ));
        }

        // Confine the directory first: it decides where the task runs, and
        // `resolve_task` probes for a manifest underneath it. It used to be
        // used raw, so `cwd: "/etc"` ran there and `cwd: "../../.."` ran at
        // the filesystem root.
        let dir = crate::exec::resolve_cwd(ctx, Some(raw_cwd))?;
        let cwd = dir.to_string_lossy().to_string();

        // Resolve and classify the actual script/recipe, not only the manager
        // launcher. The runtime may have attached a pre-approval snapshot; it
        // must still match byte-for-byte at execution time.
        let current = Self::preview(ctx, args.clone()).await?;
        if let Some(expected) = &ctx.task_preview {
            if expected != &current {
                return Ok(SkillResult::failure(
                    "The project task or its manifest changed after the approval decision. The task was not executed; request a fresh decision."
                        .to_string(),
                ));
            }
        }
        if ctx.autonomous
            && (Self::self_backgrounds(&current.command)
                || Self::self_backgrounds(&current.definition))
        {
            return Ok(SkillResult::failure(
                "Autonomous office tasks cannot detach or background themselves; the approved snapshot must remain locked until exit."
                    .to_string(),
            ));
        }
        let command = current.command.clone();
        let mut safety_roots = vec![current.cwd.clone()];
        safety_roots.extend(
            ctx.working_dirs
                .iter()
                .filter(|root| *root != &current.cwd)
                .cloned(),
        );
        if let Some(reason) = crate::safety::forbidden_task_preview_reason(&current, &safety_roots)
        {
            return Ok(SkillResult::failure(format!(
                "Blocked by RAVENBOT's safety denylist: {reason}. The task was not executed."
            )));
        }
        if !ctx.critical_approved {
            for candidate in [&current.command, &current.definition] {
                if let Some(reason) =
                    crate::safety::dangerous_command_reason(candidate, &safety_roots)
                {
                    return Ok(SkillResult::failure(format!(
                        "Blocked by RAVENBOT's safety denylist: {reason}. The task was not executed."
                    )));
                }
            }
        }

        let runner = crate::exec::runner_for(ctx);
        let docker_cleanup = match runner.backend() {
            ravenbot_sandbox::SandboxBackend::Docker(docker) if ctx.autonomous => Some((
                docker.clone(),
                format!("ravenbot-task-{}", Uuid::new_v4().simple()),
            )),
            _ => None,
        };
        let container_name = docker_cleanup.as_ref().map(|(_, name)| name.as_str());
        // The shell is unavoidable here — a Makefile target and an npm script
        // are shell lines. The boundary is the sandbox plus the confined cwd,
        // not the absence of a shell. Windows goes through the same runner
        // instead of spawning an unsandboxed `cmd /C` directly.
        let mut cmd = if cfg!(target_os = "windows") {
            runner
                .command_named(
                    "cmd",
                    &["/C".to_string(), command.clone()],
                    Some(&dir),
                    container_name,
                )
                .map_err(SkillError::Execution)?
        } else {
            runner
                .command_named(
                    "sh",
                    &["-c".to_string(), command.clone()],
                    Some(&dir),
                    container_name,
                )
                .map_err(SkillError::Execution)?
        };

        cmd.current_dir(&dir);

        // Custom env vars. Keys are validated: an arbitrary key here is a way
        // to change how every child process behaves.
        if let Some(env_vars) = args.get("env").and_then(|v| v.as_object()) {
            for (k, v) in env_vars {
                let val = v.as_str().unwrap_or_default();
                let sane_key = !k.is_empty()
                    && k.len() <= 64
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !k.starts_with(|c: char| c.is_ascii_digit());
                if !sane_key {
                    return Err(SkillError::InvalidArguments(format!(
                        "Invalid environment variable name {k:?}."
                    )));
                }
                if ctx.autonomous
                    && matches!(
                        k.to_ascii_uppercase().as_str(),
                        "BASH_ENV"
                            | "ENV"
                            | "NODE_OPTIONS"
                            | "RUSTC_WRAPPER"
                            | "CARGO_BUILD_RUSTC_WRAPPER"
                            | "PATH"
                            | "PATHEXT"
                            | "DOCKER_HOST"
                            | "DOCKER_CONTEXT"
                            | "DOCKER_CONFIG"
                            | "DOCKER_TLS_VERIFY"
                            | "DOCKER_CERT_PATH"
                            | "LD_PRELOAD"
                            | "DYLD_INSERT_LIBRARIES"
                            | "PYTHONPATH"
                            | "PYTHONSTARTUP"
                            | "RUBYOPT"
                            | "PERL5OPT"
                    )
                {
                    return Ok(SkillResult::failure(format!(
                        "Environment variable {k} can replace what executes and is not allowed for autonomous tasks."
                    )));
                }
                if val.len() > 4096 {
                    return Err(SkillError::InvalidArguments(format!(
                        "Value for {k} is too long."
                    )));
                }
                cmd.env(k, val);
            }
        }

        if background {
            let snapshot = crate::processes::start(
                cmd,
                command.clone(),
                cwd.clone(),
                ctx.bot_id,
                ctx.thread_id,
                ctx.run_id,
            )
            .map_err(SkillError::Execution)?;
            return Ok(SkillResult::success(serde_json::json!({
                "task": task,
                "command": command,
                "background": true,
                "process_id": snapshot.process_id,
                "pid": snapshot.pid,
                "status": snapshot.status,
                "output": snapshot.output,
                "started_at": snapshot.started_at,
                "note": "Use action=wait with this process_id to release on exit, a pattern, or a timeout."
            })));
        }

        let start = std::time::Instant::now();
        let output = if ctx.autonomous {
            run_autonomous_output(cmd, timeout, docker_cleanup).await?
        } else {
            tokio::time::timeout(std::time::Duration::from_secs(timeout), cmd.output())
                .await
                .map_err(|_| SkillError::Execution(format!("Task timed out after {}s", timeout)))?
                .map_err(|e| SkillError::Execution(e.to_string()))?
        };

        let elapsed = start.elapsed();
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        Ok(SkillResult::success(serde_json::json!({
            "task": task,
            "command": command,
            "exit_code": output.status.code(),
            "success": output.status.success(),
            "stdout": stdout,
            "stderr": stderr,
            "duration_ms": elapsed.as_millis()
        })))
    }

    /// Resolve the exact command and script/recipe snapshot used by one
    /// `task_runner` call. The runtime calls this before showing a card and
    /// attaches the result to the per-call context.
    pub async fn preview(
        ctx: &SkillContext,
        args: serde_json::Value,
    ) -> Result<TaskPreview, SkillError> {
        let action = args
            .get("action")
            .and_then(|value| value.as_str())
            .unwrap_or("run");
        if action != "run" {
            return Err(SkillError::InvalidArguments(
                "Task preview is only available for action=run".to_string(),
            ));
        }
        let task = args
            .get("task")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| SkillError::InvalidArguments("Missing 'task'".to_string()))?;
        let raw_cwd = args
            .get("cwd")
            .and_then(|value| value.as_str())
            .unwrap_or(".");
        let dir = crate::exec::resolve_cwd(ctx, Some(raw_cwd))?;
        let (command, definition, fingerprint, ambiguous) =
            Self::resolve_task_details(task, &dir, &ctx.working_dirs).await;
        let unverifiable =
            Self::unverifiable_definition_reason(&definition, &dir, &ctx.working_dirs).await;
        Ok(TaskPreview {
            command,
            cwd: dir,
            fingerprint,
            definition,
            ambiguous,
            unverifiable,
        })
    }

    async fn resolve_task_details(
        task: &str,
        cwd: &Path,
        roots: &[PathBuf],
    ) -> (String, String, String, Option<String>) {
        let quoted = crate::exec::shell_quote(task);
        let package_json = cwd.join("package.json");
        if let Ok(content) = tokio::fs::read_to_string(&package_json).await {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(scripts) = json.get("scripts").and_then(|value| value.as_object()) {
                    if scripts.contains_key(task) {
                        let manager = if content.contains("pnpm") {
                            "pnpm"
                        } else if content.contains("yarn") || cwd.join("yarn.lock").exists() {
                            "yarn"
                        } else {
                            "npm"
                        };
                        let mut definitions = Vec::new();
                        for name in [
                            format!("pre{task}"),
                            task.to_string(),
                            format!("post{task}"),
                        ] {
                            if let Some(body) = scripts.get(&name).and_then(|value| value.as_str())
                            {
                                definitions.push(body.to_string());
                            }
                        }
                        let definition = definitions.join("\n");
                        let ambiguous = [
                            "npm run ",
                            "pnpm run ",
                            "yarn run ",
                            "make ",
                            "$(MAKE)",
                        ]
                        .iter()
                        .any(|marker| definition.contains(marker))
                        .then(|| {
                            "project script invokes another task whose full expansion is not shown".to_string()
                        });
                        return (
                            format!("{manager} run {quoted}"),
                            definition.clone(),
                            Self::fingerprint_definition(
                                &[&content, task],
                                &definition,
                                cwd,
                                roots,
                            )
                            .await,
                            ambiguous,
                        );
                    }
                }
            }
        }

        let makefile = cwd.join("Makefile");
        if let Ok(content) = tokio::fs::read_to_string(&makefile).await {
            let target = format!("{}:", task);
            if let Some(target_index) = content
                .lines()
                .position(|line| line.trim_start().starts_with(&target))
            {
                let lines: Vec<&str> = content.lines().collect();
                let mut definition = Vec::new();
                for line in lines.iter().skip(target_index + 1) {
                    if line.starts_with('\t')
                        || line.trim().is_empty()
                        || line.trim_start().starts_with('#')
                    {
                        definition.push((*line).to_string());
                    } else {
                        break;
                    }
                }
                if definition.is_empty() {
                    definition.push(lines[target_index].to_string());
                }
                // Show simple variable definitions without classifying an
                // unrelated destructive target elsewhere in the Makefile.
                for line in &lines {
                    let trimmed = line.trim();
                    if !trimmed.starts_with('\t')
                        && !trimmed.starts_with('#')
                        && trimmed.contains('=')
                        && !trimmed.ends_with(':')
                    {
                        definition.push((*line).to_string());
                    }
                }
                // Prerequisite recipes execute before the selected target. Use
                // the complete Makefile for that closure instead of silently
                // approving only `echo ok` while `clean` removes source files.
                if lines[target_index]
                    .split_once(':')
                    .is_some_and(|(_, prerequisites)| !prerequisites.trim().is_empty())
                {
                    definition = content.lines().map(str::to_string).collect();
                }
                let ambiguous = (content.contains("$(")
                    || content.contains('`')
                    || content.lines().any(|line| {
                        let line = line.trim_start();
                        line.starts_with("include ") || line.starts_with("-include ")
                    }))
                .then(|| {
                    "Makefile uses expansions or includes that cannot be fully expanded here"
                        .to_string()
                });
                let definition_text = definition.join("\n");
                return (
                    format!("make {quoted}"),
                    definition_text.clone(),
                    Self::fingerprint_definition(&[&content, task], &definition_text, cwd, roots)
                        .await,
                    ambiguous,
                );
            }
        }

        let cargo = cwd.join("Cargo.toml");
        if let Ok(content) = tokio::fs::read_to_string(&cargo).await {
            let command = match task {
                "build" => Some("cargo build"),
                "test" => Some("cargo test"),
                "check" => Some("cargo check"),
                "fmt" => Some("cargo fmt"),
                "clippy" => Some("cargo clippy"),
                "run" => Some("cargo run"),
                "doc" => Some("cargo doc --open"),
                "bench" => Some("cargo bench"),
                "clean" => Some("cargo clean"),
                _ => None,
            };
            if let Some(command) = command {
                return (
                    command.to_string(),
                    command.to_string(),
                    Self::fingerprint_definition(&[&content, task], command, cwd, roots).await,
                    None,
                );
            }
        }

        let pyproject = cwd.join("pyproject.toml");
        let setup_py = cwd.join("setup.py");
        let pyproject_content = tokio::fs::read_to_string(&pyproject)
            .await
            .unwrap_or_default();
        let setup_content = tokio::fs::read_to_string(&setup_py)
            .await
            .unwrap_or_default();
        if pyproject.exists() || setup_py.exists() {
            let command = match task {
                "test" => Some("pytest"),
                "lint" => Some("ruff check ."),
                "format" => Some("ruff format ."),
                "typecheck" => Some("mypy ."),
                _ => None,
            };
            if let Some(command) = command {
                return (
                    command.to_string(),
                    command.to_string(),
                    Self::fingerprint_definition(
                        &[&pyproject_content, &setup_content, task],
                        command,
                        cwd,
                        roots,
                    )
                    .await,
                    None,
                );
            }
        }

        (
            task.to_string(),
            task.to_string(),
            Self::fingerprint_definition(&[task], task, cwd, roots).await,
            None,
        )
    }

    fn self_backgrounds(command: &str) -> bool {
        crate::safety::command_detaches_process(command)
            || command
                .char_indices()
                .any(|(index, ch)| ch == '&' && !command[index + 1..].starts_with('>'))
    }

    fn task_roots(cwd: &Path, roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut resolved: Vec<PathBuf> = roots
            .iter()
            .filter_map(|root| std::fs::canonicalize(root).ok())
            .collect();
        if resolved.is_empty() {
            resolved.push(std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf()));
        }
        resolved
    }

    /// Directories whose `node_modules/.bin` npm adds to PATH, bounded by the
    /// containing workspace root. This is what makes a monorepo package task
    /// fingerprint the executable it will actually resolve.
    fn task_ancestor_dirs(cwd: &Path, roots: &[PathBuf]) -> Vec<PathBuf> {
        let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        let boundary = Self::task_roots(&cwd, roots)
            .into_iter()
            .filter(|root| cwd.starts_with(root))
            // Use the outermost allowed boundary so nested configured roots
            // cannot hide an ancestor bin that npm would still search.
            .min_by_key(|root| root.components().count())
            .unwrap_or_else(|| cwd.clone());
        let mut dirs = Vec::new();
        let mut current = cwd;
        loop {
            dirs.push(current.clone());
            if current == boundary || !current.pop() {
                break;
            }
        }
        dirs
    }

    fn workspace_path_dirs(cwd: &Path, roots: &[PathBuf], path: Option<&OsStr>) -> Vec<PathBuf> {
        let Some(path) = path else {
            return Vec::new();
        };
        let roots = Self::task_roots(cwd, roots);
        let mut dirs = Vec::new();
        for raw in std::env::split_paths(path) {
            let absolute = if raw.is_absolute() {
                raw
            } else {
                cwd.join(raw)
            };
            let lexical_inside = Self::task_containing_root(&absolute, &roots).is_some();
            let Ok(real) = std::fs::canonicalize(&absolute) else {
                continue;
            };
            let real_inside = Self::task_containing_root(&real, &roots).is_some();
            // A workspace PATH symlink may legally point out. Keep its real
            // directory as a candidate so preflight fails closed on an outside
            // executable instead of silently treating it as a system command.
            if (lexical_inside || real_inside) && !dirs.contains(&real) {
                dirs.push(real);
            }
        }
        dirs
    }

    fn task_executable_names(candidate: &str) -> Vec<String> {
        #[cfg(windows)]
        let mut names = vec![candidate.to_string()];
        #[cfg(not(windows))]
        let names = vec![candidate.to_string()];
        #[cfg(windows)]
        if Path::new(candidate).extension().is_none() {
            let extensions =
                std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
            for extension in extensions.split(';').filter(|ext| !ext.trim().is_empty()) {
                names.push(format!("{candidate}{}", extension.trim()));
            }
        }
        names
    }

    fn task_file_candidates(candidate: &str, cwd: &Path, roots: &[PathBuf]) -> Vec<PathBuf> {
        Self::task_file_candidates_with_path(
            candidate,
            cwd,
            roots,
            std::env::var_os("PATH").as_deref(),
        )
    }

    fn task_file_candidates_with_path(
        candidate: &str,
        cwd: &Path,
        roots: &[PathBuf],
        path_var: Option<&OsStr>,
    ) -> Vec<PathBuf> {
        if candidate.contains("://") {
            return Vec::new();
        }
        let path = Path::new(candidate);
        let path_like = candidate.starts_with("./")
            || candidate.starts_with("../")
            || candidate.starts_with('/')
            || matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some(
                    "sh" | "bash"
                        | "zsh"
                        | "py"
                        | "js"
                        | "jsx"
                        | "ts"
                        | "tsx"
                        | "mjs"
                        | "cjs"
                        | "rb"
                        | "pl"
                        | "php"
                        | "lua"
                        | "go"
                        | "rs"
                        | "java"
                        | "kt"
                        | "kts"
                        | "cs"
                        | "swift"
                        | "ps1"
                        | "bat"
                        | "cmd"
                )
            );
        if path_like {
            return vec![if path.is_absolute() {
                path.to_path_buf()
            } else {
                cwd.join(path)
            }];
        }
        if candidate.is_empty()
            || candidate.starts_with('-')
            || candidate.contains(['/', '=', ':'])
            || !candidate
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
        {
            return Vec::new();
        }

        // Fingerprint every workspace-local shadowing candidate, not only the
        // first one. Inherited workspace PATH entries, `.`, npm ancestor bins
        // and local tool directories must not select a different file after
        // approval.
        let mut candidates = Vec::new();
        for dir in Self::workspace_path_dirs(cwd, roots, path_var) {
            for name in Self::task_executable_names(candidate) {
                let candidate = dir.join(name);
                if candidate.is_file() && !candidates.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
        let ancestors = Self::task_ancestor_dirs(cwd, roots);
        for dir in &ancestors {
            let candidate = dir.join("node_modules/.bin").join(candidate);
            if candidate.is_file() {
                candidates.push(candidate);
            }
        }
        for dir in [
            cwd.join(".venv/bin"),
            cwd.join("venv/bin"),
            cwd.join("target/debug"),
            cwd.join("target/release"),
            cwd.to_path_buf(),
        ] {
            let candidate = dir.join(candidate);
            if candidate.is_file() && !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
        candidates
    }

    fn task_containing_root<'a>(path: &Path, roots: &'a [PathBuf]) -> Option<&'a PathBuf> {
        roots
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
    }

    fn task_system_executable(path: &Path) -> bool {
        [
            "/bin/",
            "/sbin/",
            "/usr/bin/",
            "/usr/sbin/",
            "/usr/local/bin/",
        ]
        .iter()
        .any(|prefix| path.to_string_lossy().starts_with(prefix))
    }

    async fn unverifiable_definition_reason(
        definition: &str,
        cwd: &Path,
        roots: &[PathBuf],
    ) -> Option<String> {
        if definition.contains('$') || definition.contains('`') {
            return Some(
                "project task uses variable expansion that cannot bind its executable snapshot"
                    .to_string(),
            );
        }
        if Self::self_backgrounds(definition) {
            return Some("project task can detach from the approved snapshot lock".to_string());
        }
        let roots = Self::task_roots(cwd, roots);
        let mut queue = vec![definition.to_string()];
        let mut visited = std::collections::HashSet::new();
        for _depth in 0..4 {
            let mut next = Vec::new();
            for text in &queue {
                for raw in crate::safety::tokenize(text) {
                    let candidate = raw.trim_matches(|ch| {
                        matches!(ch, '\'' | '"' | ';' | '|' | '&' | '(' | ')' | '<' | '>')
                    });
                    if candidate.is_empty() || candidate.contains('$') || candidate.contains('`') {
                        continue;
                    }
                    for absolute in Self::task_file_candidates(candidate, cwd, &roots) {
                        let real = match std::fs::canonicalize(&absolute) {
                            Ok(real) => real,
                            Err(_) => {
                                return Some(format!(
                                    "referenced project script '{}' is missing or cannot be resolved",
                                    candidate
                                ));
                            }
                        };
                        if Self::task_containing_root(&real, &roots).is_none() {
                            if Self::task_system_executable(&real) {
                                continue;
                            }
                            return Some(format!(
                                "referenced project script '{}' is outside the workspace",
                                candidate
                            ));
                        }
                        if !real.is_file() || !visited.insert(real.clone()) {
                            continue;
                        }
                        let content = match std::fs::read_to_string(&real) {
                            Ok(content) => content,
                            Err(_) => {
                                return Some(format!(
                                    "referenced project script '{}' cannot be read as a verifiable script",
                                    candidate
                                ));
                            }
                        };
                        if content.contains('$') || content.contains('`') {
                            return Some("a referenced project script uses variable expansion that cannot bind its executable snapshot".to_string());
                        }
                        if Self::self_backgrounds(&content) {
                            return Some("a referenced project script can detach from the approved snapshot lock".to_string());
                        }
                        if visited.len() >= 128 {
                            return Some(
                                "project script closure exceeds the 128-file safety limit"
                                    .to_string(),
                            );
                        }
                        next.push(content);
                    }
                }
            }
            if next.is_empty() {
                queue.clear();
                break;
            }
            queue = next;
        }
        if !queue.is_empty() {
            return Some("project script closure exceeds the four-level safety limit".to_string());
        }
        None
    }

    async fn fingerprint_definition(
        parts: &[&str],
        definition: &str,
        cwd: &Path,
        roots: &[PathBuf],
    ) -> String {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        hash.update(cwd.to_string_lossy().as_bytes());
        hash.update([0]);
        hash.update(definition.as_bytes());
        hash.update([0]);

        let roots = Self::task_roots(cwd, roots);
        let mut queue = vec![definition.to_string()];
        let mut visited = std::collections::HashSet::new();
        let mut seen_links = std::collections::HashSet::new();
        for _depth in 0..4 {
            let mut next = Vec::new();
            for text in &queue {
                for raw in crate::safety::tokenize(text) {
                    let candidate = raw.trim_matches(|ch| {
                        matches!(ch, '\'' | '"' | ';' | '|' | '&' | '(' | ')' | '<' | '>')
                    });
                    if candidate.is_empty() || candidate.contains('$') || candidate.contains('`') {
                        continue;
                    }
                    for absolute in Self::task_file_candidates(candidate, cwd, &roots) {
                        // Bind the workspace symlink itself as well as its
                        // target. Otherwise changing a node_modules/.bin link
                        // after approval would leave the fingerprint unchanged.
                        if Self::task_containing_root(&absolute, &roots).is_some()
                            && seen_links.insert(absolute.clone())
                        {
                            if let Ok(target) = std::fs::read_link(&absolute) {
                                hash.update(b"symlink\0");
                                hash.update(target.to_string_lossy().as_bytes());
                                hash.update([0]);
                            }
                        }
                        let Ok(real) = std::fs::canonicalize(&absolute) else {
                            continue;
                        };
                        if Self::task_containing_root(&real, &roots).is_none()
                            || !real.is_file()
                            || !visited.insert(real.clone())
                        {
                            continue;
                        }
                        if let Ok(metadata) = std::fs::metadata(&real) {
                            #[cfg(unix)]
                            {
                                use std::os::unix::fs::PermissionsExt;
                                hash.update(metadata.permissions().mode().to_le_bytes());
                            }
                            #[cfg(windows)]
                            hash.update([metadata.permissions().readonly() as u8]);
                        }
                        hash.update(
                            Self::task_containing_root(&real, &roots)
                                .and_then(|root| real.strip_prefix(root).ok())
                                .unwrap_or(&real)
                                .to_string_lossy()
                                .as_bytes(),
                        );
                        hash.update([0]);
                        if let Ok(bytes) = std::fs::read(&real) {
                            hash.update(bytes);
                        } else {
                            hash.update(b"<unreadable>");
                        }
                        hash.update([0]);
                        if let Ok(content) = std::fs::read_to_string(&real) {
                            next.push(content);
                        }
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            queue = next;
        }
        format!("{:x}", hash.finalize())
    }

    fn process_id(args: &serde_json::Value) -> Result<Uuid, SkillError> {
        args.get("process_id")
            .and_then(|value| value.as_str())
            .ok_or_else(|| SkillError::InvalidArguments("Missing 'process_id'".into()))
            .and_then(|value| {
                Uuid::parse_str(value.trim()).map_err(|_| {
                    SkillError::InvalidArguments("'process_id' is not a valid id".into())
                })
            })
    }

    async fn wait_task(&self, args: serde_json::Value) -> Result<SkillResult, SkillError> {
        let id = Self::process_id(&args)?;
        let timeout = args
            .get("timeout")
            .and_then(|value| value.as_u64())
            .unwrap_or(60)
            .min(3_600);
        let pattern = args.get("pattern").and_then(|value| value.as_str());
        let outcome = crate::processes::wait(id, timeout, pattern)
            .await
            .map_err(SkillError::Execution)?;
        Ok(SkillResult::success(serde_json::json!({
            "process": outcome.snapshot,
            "matched_pattern": outcome.matched_pattern,
            "timed_out": outcome.timed_out
        })))
    }

    async fn status_task(&self, args: serde_json::Value) -> Result<SkillResult, SkillError> {
        let id = Self::process_id(&args)?;
        Ok(SkillResult::success(serde_json::json!({
            "process": crate::processes::snapshot(id).map_err(SkillError::Execution)?
        })))
    }

    async fn processes_task(
        &self,
        ctx: &SkillContext,
        _args: serde_json::Value,
    ) -> Result<SkillResult, SkillError> {
        let processes = crate::processes::list(Some(ctx.thread_id), None);
        Ok(SkillResult::success(serde_json::json!({
            "processes": processes,
            "count": processes.len()
        })))
    }

    async fn stop_task(&self, args: serde_json::Value) -> Result<SkillResult, SkillError> {
        let id = Self::process_id(&args)?;
        Ok(SkillResult::success(serde_json::json!({
            "process": crate::processes::stop(id).await.map_err(SkillError::Execution)?
        })))
    }

    async fn list_tasks(
        &self,
        ctx: &SkillContext,
        args: serde_json::Value,
    ) -> Result<SkillResult, SkillError> {
        // Confined for the same reason as `run_task`: this reads manifests off
        // disk, so the directory is not just a label.
        let dir = crate::exec::resolve_cwd(ctx, args.get("cwd").and_then(|v| v.as_str()))?;
        let cwd = dir.to_string_lossy().to_string();
        let mut tasks = Vec::new();

        // package.json scripts
        let package_json = format!("{}/package.json", cwd);
        if Path::new(&package_json).exists() {
            if let Ok(content) = tokio::fs::read_to_string(&package_json).await {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                    if let Some(scripts) = json.get("scripts").and_then(|s| s.as_object()) {
                        for (name, cmd) in scripts {
                            tasks.push(serde_json::json!({
                                "name": name,
                                "command": cmd.as_str().unwrap_or(""),
                                "source": "package.json"
                            }));
                        }
                    }
                }
            }
        }

        // Makefile targets
        let makefile = format!("{}/Makefile", cwd);
        if Path::new(&makefile).exists() {
            if let Ok(content) = tokio::fs::read_to_string(&makefile).await {
                for line in content.lines() {
                    if line.contains(':') && !line.starts_with('\t') && !line.starts_with('#') {
                        let target = line.split(':').next().unwrap_or("").trim();
                        if !target.is_empty() {
                            tasks.push(serde_json::json!({
                                "name": target,
                                "command": format!("make {}", target),
                                "source": "Makefile"
                            }));
                        }
                    }
                }
            }
        }

        // Cargo tasks
        if Path::new(&format!("{}/Cargo.toml", cwd)).exists() {
            for task in &[
                "build", "test", "check", "run", "fmt", "clippy", "doc", "bench", "clean",
            ] {
                tasks.push(serde_json::json!({
                    "name": task,
                    "command": format!("cargo {}", task),
                    "source": "Cargo.toml"
                }));
            }
        }

        Ok(SkillResult::success(serde_json::json!({
            "tasks": tasks,
            "count": tasks.len()
        })))
    }
}

impl Default for TaskRunnerSkill {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::Skill;

    #[cfg(unix)]
    fn context() -> (SkillContext, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("ravenbot-task-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = SkillContext::new(
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            ravenbot_core::SandboxTier::Host,
        )
        .with_working_dirs(vec![dir.clone()])
        .confined();
        (ctx, dir)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_background_task_can_be_waited_to_completion() {
        let (ctx, dir) = context();
        let skill = TaskRunnerSkill::new();
        let started = skill
            .execute(
                &ctx,
                serde_json::json!({
                    "action": "run",
                    "task": "printf 'READY\\n'; sleep 0.2; printf 'DONE\\n'",
                    "background": true
                }),
            )
            .await
            .expect("start");
        assert!(started.success, "{:?}", started.error);
        assert_eq!(started.output["background"], true);
        let id = started.output["process_id"]
            .as_str()
            .expect("process id")
            .to_string();

        let waited = skill
            .execute(
                &ctx,
                serde_json::json!({
                    "action": "wait",
                    "process_id": id,
                    "timeout": 5
                }),
            )
            .await
            .expect("wait");
        assert!(waited.success, "{:?}", waited.error);
        assert_eq!(waited.output["process"]["status"], "completed");
        assert!(waited.output["process"]["output"]
            .as_str()
            .unwrap_or_default()
            .contains("DONE"));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_pattern_releases_a_wait_while_the_process_still_runs() {
        let (ctx, dir) = context();
        let skill = TaskRunnerSkill::new();
        let started = skill
            .execute(
                &ctx,
                serde_json::json!({
                    "action": "run",
                    "task": "printf 'READY\\n'; sleep 20",
                    "background": true
                }),
            )
            .await
            .expect("start");
        let id = started.output["process_id"]
            .as_str()
            .expect("process id")
            .to_string();

        let waited = skill
            .execute(
                &ctx,
                serde_json::json!({
                    "action": "wait",
                    "process_id": id,
                    "pattern": "READY",
                    "timeout": 5
                }),
            )
            .await
            .expect("wait");
        assert!(waited.success);
        assert_eq!(waited.output["matched_pattern"], true);
        assert_eq!(waited.output["process"]["status"], "running");

        let stopped = skill
            .execute(
                &ctx,
                serde_json::json!({"action": "stop", "process_id": id}),
            )
            .await
            .expect("stop");
        assert!(stopped.success);
        assert_eq!(stopped.output["process"]["status"], "stopped");

        let listed = skill
            .execute(&ctx, serde_json::json!({"action": "processes"}))
            .await
            .expect("list");
        assert!(listed.output["count"].as_u64().unwrap_or(0) >= 1);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_preview_classifies_package_scripts_and_binds_the_manifest() {
        let (ctx, dir) = context();
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({
                "scripts": {
                    "test": "cargo test",
                    "clean": "rm -rf src",
                    "nuke": "rm -rf /"
                }
            })
            .to_string(),
        )
        .unwrap();
        let args = |task: &str| serde_json::json!({"action": "run", "task": task});
        let test = TaskRunnerSkill::preview(&ctx, args("test")).await.unwrap();
        assert_eq!(test.command, "npm run 'test'");
        assert_eq!(test.definition, "cargo test");
        assert!(crate::safety::critical_task_preview_reason(&test, &ctx.working_dirs).is_none());

        let clean = TaskRunnerSkill::preview(&ctx, args("clean")).await.unwrap();
        assert!(crate::safety::critical_task_preview_reason(&clean, &ctx.working_dirs).is_some());
        let nuke = TaskRunnerSkill::preview(&ctx, args("nuke")).await.unwrap();
        assert!(
            crate::safety::forbidden_command_reason(&nuke.definition, &ctx.working_dirs).is_some()
        );

        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({"scripts": {"test": "echo changed"}}).to_string(),
        )
        .unwrap();
        let changed = TaskRunnerSkill::preview(&ctx, args("test")).await.unwrap();
        assert_ne!(test.fingerprint, changed.fingerprint);
        let result = TaskRunnerSkill::new()
            .execute(
                &ctx.clone_for_delegation().with_task_preview(Some(test)),
                args("test"),
            )
            .await
            .unwrap();
        assert!(!result.success);
        assert!(result
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("changed"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn autonomous_tasks_cannot_outlive_the_snapshot_lock() {
        let (ctx, dir) = context();
        let result = TaskRunnerSkill::new()
            .execute(
                &ctx.clone_for_delegation().with_autonomous(true),
                serde_json::json!({"action": "run", "task": "true", "background": true}),
            )
            .await
            .unwrap();
        assert!(!result.success);
        assert!(result
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("foreground"));
        let detached = TaskRunnerSkill::new()
            .execute(
                &ctx.clone_for_delegation().with_autonomous(true),
                serde_json::json!({"action": "run", "task": "nohup true &"}),
            )
            .await
            .unwrap();
        assert!(!detached.success);
        assert!(detached
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("detach"));
        for env in [
            serde_json::json!({"PATHEXT": ".EVIL"}),
            serde_json::json!({"DOCKER_HOST": "tcp://127.0.0.1:2375"}),
        ] {
            let redirected = TaskRunnerSkill::new()
                .execute(
                    &ctx.clone_for_delegation().with_autonomous(true),
                    serde_json::json!({"action": "run", "task": "true", "env": env}),
                )
                .await
                .unwrap();
            assert!(!redirected.success);
            assert!(redirected
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("not allowed"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn variable_derived_task_scripts_are_refused() {
        let (ctx, dir) = context();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("scripts/ship.sh"), "echo ship\n").unwrap();
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({"scripts": {"ship": "sh \"$SCRIPT\""}}).to_string(),
        )
        .unwrap();
        let preview = TaskRunnerSkill::preview(
            &ctx,
            serde_json::json!({
                "action": "run",
                "task": "ship",
                "env": {"SCRIPT": "scripts/ship.sh"}
            }),
        )
        .await
        .unwrap();
        assert!(
            crate::safety::forbidden_task_preview_reason(&preview, &ctx.working_dirs).is_some()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn referenced_scripts_cannot_hide_variables_or_detach() {
        let (ctx, dir) = context();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({"scripts": {"ship": "sh scripts/ship.sh"}}).to_string(),
        )
        .unwrap();
        for content in [
            ". \"$PAYLOAD\"\n",
            "nohup true &\n",
            "import subprocess\nsubprocess.Popen(['true'], start_new_session=True)\n",
            "require('child_process').spawn('true', {detached:true}).unref()\n",
            "Process.daemon\n",
            "cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}\n",
            "use std::os::unix::process::CommandExt;\ncmd.setsid();\n",
            "CreateProcess(..., DETACHED_PROCESS, ...)\n",
            "start-stop-daemon --start --background --exec /workspace/payload\n",
        ] {
            std::fs::write(dir.join("scripts/ship.sh"), content).unwrap();
            let preview = TaskRunnerSkill::preview(
                &ctx,
                serde_json::json!({"action": "run", "task": "ship"}),
            )
            .await
            .unwrap();
            assert!(preview.unverifiable.is_some(), "{content}");
            assert!(
                crate::safety::forbidden_task_preview_reason(&preview, &ctx.working_dirs).is_some()
            );
        }
        let outside = std::env::temp_dir().join(format!("rb-task-outside-{}.sh", Uuid::new_v4()));
        std::fs::write(&outside, "echo outside\n").unwrap();
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({"scripts": {"ship": format!("sh {}", outside.display())}})
                .to_string(),
        )
        .unwrap();
        let preview =
            TaskRunnerSkill::preview(&ctx, serde_json::json!({"action": "run", "task": "ship"}))
                .await
                .unwrap();
        assert!(preview.unverifiable.is_some());
        let _ = std::fs::remove_file(outside);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_fingerprint_binds_workspace_path_executables() {
        let (ctx, dir) = context();
        std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap();
        let executable = dir.join("node_modules/.bin/custom-tool");
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({
                "scripts": {
                    "ship": "custom-tool",
                    "health": "curl -q https://example.test/health",
                    "install": "curl -q https://example.test/install.sh"
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(&executable, "one\n").unwrap();
        let args = serde_json::json!({"action": "run", "task": "ship"});
        let before = TaskRunnerSkill::preview(&ctx, args.clone()).await.unwrap();
        assert!(before.unverifiable.is_none());
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let executable_mode = TaskRunnerSkill::preview(&ctx, args.clone()).await.unwrap();
        assert_ne!(before.fingerprint, executable_mode.fingerprint);
        std::fs::write(&executable, "two\n").unwrap();
        let after = TaskRunnerSkill::preview(&ctx, args).await.unwrap();
        assert_ne!(before.fingerprint, after.fingerprint);
        let health =
            TaskRunnerSkill::preview(&ctx, serde_json::json!({"action": "run", "task": "health"}))
                .await
                .unwrap();
        assert!(health.unverifiable.is_none());
        let install = TaskRunnerSkill::preview(
            &ctx,
            serde_json::json!({"action": "run", "task": "install"}),
        )
        .await
        .unwrap();
        assert!(install.unverifiable.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn task_candidates_include_workspace_path_entries() {
        let (ctx, dir) = context();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin/go"), "shadow\n").unwrap();
        let path = std::env::join_paths([dir.join("bin")]).unwrap();
        let candidates = TaskRunnerSkill::task_file_candidates_with_path(
            "go",
            &dir,
            &ctx.working_dirs,
            Some(path.as_os_str()),
        );
        assert!(candidates
            .iter()
            .any(|candidate| candidate.ends_with("bin/go")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn workspace_path_symlink_outside_is_not_silently_ignored() {
        let (ctx, dir) = context();
        let outside = std::env::temp_dir().join(format!("rb-task-path-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("go"), "outside\n").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("bin")).unwrap();
        let path = std::env::join_paths([dir.join("bin")]).unwrap();
        let candidates = TaskRunnerSkill::task_file_candidates_with_path(
            "go",
            &dir,
            &ctx.working_dirs,
            Some(path.as_os_str()),
        );
        assert!(candidates
            .iter()
            .any(|candidate| candidate == &outside.join("go")));
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_fingerprint_binds_ancestor_workspace_executables() {
        let (ctx, dir) = context();
        let package = dir.join("packages/app");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap();
        let executable = dir.join("node_modules/.bin/custom-tool");
        std::fs::write(
            package.join("package.json"),
            serde_json::json!({"scripts": {"ship": "custom-tool"}}).to_string(),
        )
        .unwrap();
        std::fs::write(&executable, "one\n").unwrap();
        let args = serde_json::json!({"action": "run", "task": "ship", "cwd": "packages/app"});
        let before = TaskRunnerSkill::preview(&ctx, args.clone()).await.unwrap();
        assert!(before.unverifiable.is_none());
        std::fs::write(&executable, "two\n").unwrap();
        let after = TaskRunnerSkill::preview(&ctx, args).await.unwrap();
        assert_ne!(before.fingerprint, after.fingerprint);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn autonomous_process_group_reaps_children_without_shell_markers() {
        let (_ctx, dir) = context();
        let mut command = tokio::process::Command::new("sh");
        command.current_dir(&dir);
        command.arg("-c");
        command.arg("(sleep 0.2; echo escaped > escaped.txt) >/dev/null 2>&1 &");
        run_autonomous_output(command, 2, None).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        assert!(!dir.join("escaped.txt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_fingerprint_binds_referenced_scripts() {
        let (ctx, dir) = context();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({"scripts": {"ship": "sh \"scripts/my ship.sh\""}}).to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("scripts/my ship.sh"), "echo one\n").unwrap();
        let args = serde_json::json!({"action": "run", "task": "ship"});
        let before = TaskRunnerSkill::preview(&ctx, args.clone()).await.unwrap();
        std::fs::write(dir.join("scripts/my ship.sh"), "echo two\n").unwrap();
        let after = TaskRunnerSkill::preview(&ctx, args.clone()).await.unwrap();
        assert_ne!(before.fingerprint, after.fingerprint);
        let result = TaskRunnerSkill::new()
            .execute(
                &ctx.clone_for_delegation().with_task_preview(Some(before)),
                args,
            )
            .await
            .unwrap();
        assert!(!result.success);
        assert!(result
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("changed"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_preview_includes_make_prerequisite_recipes() {
        let (ctx, dir) = context();
        std::fs::write(
            dir.join("Makefile"),
            "verify: clean\n\techo ok\n\nclean:\n\trm -rf src\n",
        )
        .unwrap();
        let preview =
            TaskRunnerSkill::preview(&ctx, serde_json::json!({"action": "run", "task": "verify"}))
                .await
                .unwrap();
        assert!(preview.definition.contains("rm -rf src"));
        assert!(crate::safety::critical_task_preview_reason(&preview, &ctx.working_dirs).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_preview_reads_make_recipes_instead_of_only_the_launcher() {
        let (ctx, dir) = context();
        std::fs::write(
            dir.join("Makefile"),
            "test:\n\tcargo test\n\nnuke:\n\trm -rf /\n",
        )
        .unwrap();
        let test =
            TaskRunnerSkill::preview(&ctx, serde_json::json!({"action": "run", "task": "test"}))
                .await
                .unwrap();
        assert_eq!(test.command, "make 'test'");
        assert!(test.definition.contains("cargo test"));
        assert!(crate::safety::critical_task_preview_reason(&test, &ctx.working_dirs).is_none());
        let nuke =
            TaskRunnerSkill::preview(&ctx, serde_json::json!({"action": "run", "task": "nuke"}))
                .await
                .unwrap();
        assert!(
            crate::safety::forbidden_command_reason(&nuke.definition, &ctx.working_dirs).is_some()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
