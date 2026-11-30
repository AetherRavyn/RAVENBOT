//! Workspace-aware command safety.
//!
//! Office agents run autonomously: no Allow/Deny card interrupts a build or a
//! test run. Critical destructive/outward-facing work gets one confirmation;
//! root/machine destruction is always refused. The checks are enforced by
//! `shell_exec`, `task_runner`, `docker`, and `ssh_remote` before a process is
//! asked to start.
//!
//! The rules are deliberately about *targets*, not about command names alone.
//! `rm -rf build/` is normal work; `rm -rf ~` is not. `git reset --hard HEAD~1`
//! is a normal (if sharp) tool; `git reset --hard` can discard an uncommitted
//! tree, and `git clean -fdx` can delete files that were never tracked. A
//! command with a dangerous verb is allowed when every path it names is inside
//! one of the run's workspace roots, and refused otherwise.
//!
//! The command questions are separate:
//!
//! - [`dangerous_command_reason`] preserves the existing unattended/interactive
//!   denylist for destructive commands.
//! - [`critical_command_reason`] identifies scoped destructive or outward-facing
//!   work that an autonomous office may confirm.
//! - [`forbidden_command_reason`] identifies root/machine actions that no
//!   confirmation may authorize.
//! - [`wasteful_scan_reason`] answers "will this burn the round budget scanning
//!   the whole filesystem instead of using `file_tree`?" and refuses with a
//!   pointer at the right tool. It is tool discipline, not a security boundary.

use crate::traits::TaskPreview;
use std::path::{Component, Path, PathBuf};

/// Refuse a command that can destroy something outside the run's workspace.
///
/// `roots` are the run's configured project folders. An empty list means the
/// caller has no workspace (headless runs, tests): relative work is still
/// allowed, but absolute system paths and the obvious machine-destroying
/// commands are refused.
pub fn dangerous_command_reason(command: &str, roots: &[PathBuf]) -> Option<String> {
    for nested in nested_shell_commands(command) {
        if let Some(reason) = dangerous_command_reason(&nested, roots) {
            return Some(format!("nested shell command: {reason}"));
        }
    }
    let words = tokenize(command);
    if words.is_empty() {
        return None;
    }

    // Work through shell segments so `cd /tmp && rm -rf x` is read as two
    // commands rather than as one opaque string. `cwd` follows `cd`/`pushd`
    // inside the workspace, so `cd build && rm -rf *` is judged against
    // `build/` rather than against the office root.
    let mut cwd = roots.first().cloned();
    for segment in segments(&words) {
        if segment.is_empty() {
            continue;
        }
        if let Some(reason) = check_segment(segment, roots, cwd.as_deref()) {
            return Some(reason);
        }
        let normalized = strip_assignment_prefix(segment);
        let Some(first) = normalized.first() else {
            continue;
        };
        let program = basename(first);
        if matches!(program.as_str(), "cd" | "pushd") {
            if let Ok(Some(next)) = resolve_directory_change(normalized, roots, cwd.as_deref()) {
                cwd = Some(next);
            }
        }
    }
    None
}

/// Machine/root destruction is never approvable, including by an office agent
/// with a critical confirmation. This is deliberately narrower than
/// [`dangerous_command_reason`]: scoped destructive work can be confirmed, but
/// the machine, root/home/system trees and RAVENBOT's own state cannot.
pub fn forbidden_command_reason(command: &str, roots: &[PathBuf]) -> Option<String> {
    forbidden_command_reason_inner(command, roots, 0, false)
}

fn forbidden_command_reason_inner(
    command: &str,
    roots: &[PathBuf],
    depth: usize,
    remote: bool,
) -> Option<String> {
    if depth > 2 {
        return Some("nested remote shell commands are not verifiable".to_string());
    }
    for nested in nested_shell_commands(command) {
        if let Some(reason) = forbidden_command_reason_inner(&nested, roots, depth + 1, remote) {
            return Some(format!("nested shell command is forbidden: {reason}"));
        }
    }
    let words = tokenize(command);
    let mut cwd = roots.first().cloned();
    for segment in segments(&words) {
        if segment.is_empty() {
            continue;
        }
        if let Some(reason) =
            forbidden_segment_reason(segment, roots, cwd.as_deref(), depth, remote)
        {
            return Some(reason);
        }
        let normalized = strip_assignment_prefix(segment);
        let Some(first) = normalized.first() else {
            continue;
        };
        let program = basename(first);
        if matches!(program.as_str(), "cd" | "pushd") {
            if remote {
                let Some(target) = normalized.get(1) else {
                    continue;
                };
                if target == "-" {
                    cwd = None;
                    continue;
                }
                let expanded = expand_path(target);
                if expanded.to_string_lossy().contains('$') {
                    return Some(
                        "remote directory changes with variables are not verifiable".to_string(),
                    );
                }
                cwd = Some(if expanded.is_absolute() {
                    expanded
                } else {
                    lexical_join(cwd.as_deref().unwrap_or_else(|| Path::new(".")), &expanded)
                });
            } else {
                match resolve_directory_change(normalized, roots, cwd.as_deref()) {
                    Ok(Some(next)) => cwd = Some(next),
                    Ok(None) => {}
                    Err(reason) => {
                        return Some(format!(
                            "leaving the office workspace is never approvable: {reason}"
                        ));
                    }
                }
            }
        }
    }
    None
}

/// The same machine/root boundary for a command that will run over SSH.
///
/// A remote host has no known workspace root, so relative paths are judged by
/// their concrete target rather than by local workspace confinement.
pub fn forbidden_remote_command_reason(command: &str) -> Option<String> {
    forbidden_command_reason_inner(command, &[], 0, true)
}

fn forbidden_segment_reason(
    segment: &[String],
    roots: &[PathBuf],
    cwd: Option<&Path>,
    depth: usize,
    remote: bool,
) -> Option<String> {
    let segment = strip_assignment_prefix(segment);
    if segment.first().map(String::as_str) == Some("for") {
        return None;
    }
    if let Some(rest) = strip_control_prefix(segment) {
        return forbidden_segment_reason(rest, roots, cwd, depth, remote);
    }
    let first = segment.first()?;
    if first.contains('$') || first.contains('`') {
        return Some("a variable command name cannot be verified safely".to_string());
    }
    let program = basename(first);

    if process_detach_segment_reason(segment).is_some() {
        return Some("process detachment cannot be verified safely".to_string());
    }
    if matches!(program.as_str(), "eval" | "source" | ".") {
        return Some("indirect shell execution cannot be verified safely".to_string());
    }
    // Preserve the same wrapper handling as the ordinary denylist. Otherwise
    // `env rm -rf /` would be critical-confirmable even though `rm -rf /` is
    // forbidden, and an approval would bypass the very boundary it protects.
    if matches!(
        program.as_str(),
        "env"
            | "command"
            | "builtin"
            | "exec"
            | "busybox"
            | "nohup"
            | "setsid"
            | "time"
            | "timeout"
            | "stdbuf"
    ) {
        let mut effective_cwd = cwd.map(Path::to_path_buf);
        if program == "env" {
            if let Some(target) = env_chdir_target(segment) {
                if remote {
                    return Some("remote env directory changes cannot be verified".to_string());
                }
                match resolve_directory_change(&["cd".to_string(), target.to_string()], roots, cwd)
                {
                    Ok(Some(next)) => effective_cwd = Some(next),
                    Ok(None) => {}
                    Err(_) => {
                        return Some(format!(
                            "env changes directory to '{}' outside the workspace",
                            target
                        ));
                    }
                }
            }
        }
        return match wrapped_command(segment) {
            Some(rest) => {
                forbidden_segment_reason(rest, roots, effective_cwd.as_deref(), depth, remote)
            }
            None => Some("shell wrapper options cannot be verified safely".to_string()),
        };
    }

    if matches!(
        program.as_str(),
        "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh"
    ) {
        if let Some(index) = segment
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(index, word)| {
                let is_command_flag = word == "-c"
                    || (word.starts_with('-')
                        && !word.starts_with("--")
                        && word[1..].contains('c'));
                is_command_flag.then_some(index + 1)
            })
        {
            if let Some(inner) = segment.get(index) {
                return forbidden_command_reason_inner(
                    inner,
                    &roots_with_cwd(roots, cwd),
                    depth + 1,
                    remote,
                )
                .map(|reason| format!("nested shell command is forbidden: {reason}"));
            }
        }
    }

    if matches!(
        program.as_str(),
        "sudo" | "doas" | "su" | "runuser" | "pkexec" | "chroot" | "unshare" | "nsenter"
    ) {
        return Some(format!(
            "'{program}' asks for host administrator rights, which office agents never need"
        ));
    }
    if let Some(reason) = check_disk_and_power(segment) {
        return Some(format!(
            "host/device destruction is never approvable: {reason}"
        ));
    }
    if let Some(reason) = forbidden_inline_code_reason(segment, roots, remote) {
        return Some(reason);
    }
    if program == "docker"
        && (forbidden_docker_segment(segment) || check_docker(segment, roots).is_some())
    {
        return Some("privileged or host-wide container access is never approvable".to_string());
    }

    if program == "xargs" {
        return Some("xargs command dispatch cannot be verified safely".to_string());
    }
    if program == "find"
        && (segment.iter().any(|word| {
            matches!(word.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")
                || word.contains('$')
                || word.contains('`')
        }))
    {
        return Some("find command dispatch cannot be verified safely".to_string());
    }
    if is_delete_command(segment) {
        if remote {
            if let Some(reason) = check_remote_delete_targets(segment, cwd) {
                return Some(reason);
            }
        } else if let Some(reason) = check_delete_targets(segment, roots, cwd) {
            return Some(format!(
                "workspace/root deletion is never approvable: {reason}"
            ));
        }
    }
    if program == "find" {
        let destructive = segment.iter().any(|word| word == "-delete")
            || segment.windows(2).any(|pair| {
                pair[0] == "-exec"
                    && matches!(basename(&pair[1]).as_str(), "rm" | "shred" | "unlink")
            });
        if destructive {
            if let Some(target) = find_scan_target(segment) {
                if remote {
                    if catastrophic_target(&target, roots, cwd) {
                        return Some(
                            "recursive deletion of a root, home or system tree is never approvable"
                                .to_string(),
                        );
                    }
                } else if let Some(reason) = defend_target(&target, roots, cwd, "delete") {
                    return Some(format!(
                        "workspace/root recursive deletion is never approvable: {reason}"
                    ));
                }
            }
        }
    }
    if program == "xargs"
        && segment
            .iter()
            .any(|word| matches!(basename(word).as_str(), "rm" | "shred" | "unlink"))
        && segment
            .iter()
            .skip(1)
            .any(|target| !target.starts_with('-') && catastrophic_target(target, roots, cwd))
    {
        return Some("xargs deletion targets a root, home or system tree".to_string());
    }
    if program == "xargs"
        && segment.iter().any(|word| {
            matches!(
                basename(word).as_str(),
                "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh"
            )
        })
    {
        return Some("xargs shell dispatch cannot be verified safely".to_string());
    }
    if matches!(program.as_str(), "chmod" | "chown")
        && segment
            .iter()
            .any(|word| word == "-R" || word == "--recursive")
        && segment
            .iter()
            .skip(1)
            .any(|target| !target.starts_with('-') && catastrophic_target(target, roots, cwd))
    {
        return Some(
            "recursive permission changes on a root, home or system tree are never approvable"
                .to_string(),
        );
    }
    if let Some(reason) = check_protected_write(segment, roots, cwd) {
        return Some(format!(
            "RAVENBOT state destruction is never approvable: {reason}"
        ));
    }
    if let Some(reason) = forbidden_system_write_reason(segment, roots, cwd) {
        return Some(reason);
    }
    if matches!(program.as_str(), "ssh" | "scp" | "sftp" | "rsync") {
        return Some(
            "shell SSH/rsync can load implicit config or remote-shell commands; use the confined ssh_remote tool".to_string(),
        );
    }
    if program == "ssh" {
        if let Some(remote_command) = ssh_remote_command(segment) {
            if let Some(reason) =
                forbidden_command_reason_inner(&remote_command, &[], depth + 1, true)
            {
                return Some(format!("remote command is forbidden: {reason}"));
            }
        }
    }
    None
}

fn check_remote_delete_targets(segment: &[String], cwd: Option<&Path>) -> Option<String> {
    for target in segment.iter().skip(1).filter(|word| !word.starts_with('-')) {
        if catastrophic_target(target, &[], cwd) {
            return Some(format!(
                "deleting '{}' would destroy a root, home or system tree",
                target
            ));
        }
    }
    None
}

fn forbidden_inline_code_reason(
    segment: &[String],
    roots: &[PathBuf],
    remote: bool,
) -> Option<String> {
    let program = basename(segment.first()?);
    if !matches!(
        program.as_str(),
        "python" | "python3" | "node" | "ruby" | "perl" | "php" | "deno" | "bun"
    ) {
        return None;
    }
    let code = segment.join(" ");
    let lowered = code.to_ascii_lowercase();
    let protected = [
        "ravenbot.db",
        "accounts.sqlite",
        "fleet.lock",
        "last-session.json",
    ]
    .iter()
    .any(|name| lowered.contains(name));
    let destructive = [
        "remove(",
        "unlink(",
        "rmtree(",
        "rmsync(",
        "truncate(",
        "drop database",
        "drop table",
        "flushall",
        "flushdb",
        "write_text",
        "writefile",
    ]
    .iter()
    .any(|marker| lowered.contains(marker));
    if protected && destructive {
        return Some(
            "inline code may not destroy RAVENBOT's database or session state".to_string(),
        );
    }

    let compact: String = lowered.chars().filter(|ch| !ch.is_whitespace()).collect();
    if compact.contains("mkfs")
        || compact.contains("of=/dev/")
        || compact.contains("rm-rf/")
        || compact.contains("rm-rf~")
        || compact.contains("rm'-rf'/")
        || compact.contains("rm\"-rf\"/")
        || compact.contains("shutdown")
        || compact.contains("poweroff")
        || compact.contains("reboot")
    {
        return Some(
            "inline code contains a root, device or power-destroying operation".to_string(),
        );
    }
    for marker in ["rmtree(", "rmsync(", "remove(", "unlink("] {
        let Some(start) = lowered.find(marker) else {
            continue;
        };
        let rest = lowered[start + marker.len()..].trim_start();
        let Some(quote) = rest.chars().next().filter(|ch| matches!(ch, '\'' | '"')) else {
            continue;
        };
        let Some(end) = rest[1..].find(quote) else {
            continue;
        };
        let target = &rest[1..1 + end];
        if catastrophic_target(target, roots, None) {
            return Some(format!(
                "inline code would destroy a root, home or system tree ('{target}')"
            ));
        }
    }
    // Remote workspace confinement is unknown; local workspace confinement is
    // still enforced by the sandbox and path-aware tools.
    let _ = remote;
    None
}

fn forbidden_system_write_reason(
    segment: &[String],
    roots: &[PathBuf],
    cwd: Option<&Path>,
) -> Option<String> {
    let program = basename(segment.first()?);
    let mut targets: Vec<&str> = Vec::new();
    let mut move_sources: Vec<&str> = Vec::new();
    for (index, word) in segment.iter().enumerate() {
        if word.ends_with('>') {
            if let Some(next) = segment.get(index + 1) {
                targets.push(next);
            }
        } else if let Some(position) = word.find('>') {
            let rest = word[position + 1..].trim_start_matches('>');
            if !rest.is_empty() {
                targets.push(rest);
            }
        }
    }
    if matches!(program.as_str(), "cp" | "mv" | "install") {
        let mut explicit_target = false;
        for (index, word) in segment.iter().enumerate() {
            if matches!(word.as_str(), "-t" | "--target-directory") {
                if let Some(target) = segment.get(index + 1) {
                    targets.push(target);
                    explicit_target = true;
                }
            } else if let Some(target) = word
                .strip_prefix("--target-directory=")
                .or_else(|| word.strip_prefix("-t").filter(|_| word.len() > 2))
            {
                targets.push(target);
                explicit_target = true;
            }
        }
        if !explicit_target {
            if let Some(target) = segment.iter().rev().find(|word| !word.starts_with('-')) {
                targets.push(target);
            }
        }
        if program == "mv" {
            let mut operands: Vec<(usize, &String)> = Vec::new();
            let mut skip_target_value = false;
            for (index, word) in segment.iter().enumerate().skip(1) {
                if skip_target_value {
                    skip_target_value = false;
                    continue;
                }
                if matches!(word.as_str(), "-t" | "--target-directory") {
                    skip_target_value = true;
                } else if !word.starts_with('-') {
                    operands.push((index, word));
                }
            }
            let destination = if explicit_target {
                None
            } else {
                operands.last().map(|(index, _)| *index)
            };
            move_sources.extend(
                operands
                    .into_iter()
                    .filter(|(index, _)| Some(*index) != destination)
                    .map(|(_, word)| word.as_str()),
            );
        }
    } else if matches!(program.as_str(), "tee" | "truncate") {
        targets.extend(
            segment
                .iter()
                .skip(1)
                .filter(|word| !word.starts_with('-'))
                .map(String::as_str),
        );
    } else if program == "dd" {
        targets.extend(segment.iter().filter_map(|word| word.strip_prefix("of=")));
    }
    let base = cwd
        .filter(|path| inside_any(path, roots))
        .or_else(|| roots.first().map(PathBuf::as_path))
        .unwrap_or_else(|| Path::new("."));
    for raw in move_sources {
        let expanded = expand_path(raw);
        if expanded.to_string_lossy().contains('$') {
            return Some(format!(
                "moving '{}' uses an unverifiable variable expansion",
                raw
            ));
        }
        let resolved = if expanded.is_absolute() {
            expanded
        } else {
            lexical_join(base, &expanded)
        };
        if (!roots.is_empty() && !inside_any(&resolved, roots))
            || (roots.is_empty() && is_absolute_system_path(&resolved))
        {
            return Some(format!(
                "moving '{}' would remove a source outside the office workspace",
                raw
            ));
        }
        if let Some(reason) = protected_path_reason(&resolved, roots) {
            return Some(reason);
        }
    }
    for raw in targets {
        let expanded = expand_path(raw);
        if expanded.to_string_lossy().contains('$') {
            return Some(format!(
                "writing '{}' uses an unverifiable variable expansion",
                raw
            ));
        }
        let base = cwd
            .filter(|path| inside_any(path, roots))
            .or_else(|| roots.first().map(PathBuf::as_path))
            .unwrap_or_else(|| Path::new("."));
        let resolved = if expanded.is_absolute() {
            expanded.clone()
        } else {
            lexical_join(base, &expanded)
        };
        if !roots.is_empty() && !inside_any(&resolved, roots) {
            return Some(format!(
                "writing '{}' targets a path outside the office workspace",
                raw
            ));
        }
        let normalized = lexical_normalize(&resolved).to_string_lossy().to_string();
        let system = matches!(
            normalized.trim_end_matches('/'),
            "/" | "/home"
                | "/root"
                | "/boot"
                | "/dev"
                | "/etc"
                | "/proc"
                | "/sys"
                | "/usr"
                | "/var"
                | "/bin"
                | "/sbin"
                | "/lib"
                | "/lib64"
        ) || [
            "/home/", "/root/", "/boot/", "/dev/", "/etc/", "/proc/", "/sys/", "/usr/", "/var/",
            "/bin/", "/sbin/", "/lib/", "/lib64/",
        ]
        .iter()
        .any(|prefix| normalized.starts_with(prefix));
        if system {
            return Some(format!(
                "writing '{}' targets a root, device or system tree and is never approvable",
                raw
            ));
        }
    }
    None
}

fn catastrophic_target(raw: &str, roots: &[PathBuf], cwd: Option<&Path>) -> bool {
    if raw.contains("$(")
        || raw.contains('`')
        || (raw.trim_start().starts_with('~') && raw.trim() != "~" && !raw.trim().starts_with("~/"))
    {
        return true;
    }
    let expanded = expand_path(raw);
    // `$HOME`/`${HOME}` were expanded above. Any other variable can still
    // change the target after this check and is therefore not verifiable.
    if expanded.to_string_lossy().contains('$') {
        return true;
    }
    let base = cwd
        .filter(|path| inside_any(path, roots))
        .or_else(|| roots.first().map(PathBuf::as_path))
        .unwrap_or_else(|| Path::new("."));
    let target = if expanded.is_absolute() {
        expanded
    } else {
        lexical_join(base, &expanded)
    };
    if catastrophic_path(&target) {
        return true;
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() && target == Path::new(&home) {
            return true;
        }
    }
    if target_text_starts_with(&target, "/dev/") {
        return true;
    }
    if raw.contains('*') || raw.contains('?') || raw.contains('[') {
        // Use the expanded path, not the raw `~`/`$HOME` spelling. Otherwise
        // `rm -rf ~/*` looks like a relative directory literally named `~`.
        let parent = target.parent().map(Path::to_path_buf).unwrap_or_default();
        if catastrophic_path(&parent) || is_user_home_root(&parent) {
            return true;
        }
    }
    canonicalize_existing(&target)
        .is_some_and(|real| catastrophic_path(&real) || is_user_home_root(&real))
}

fn catastrophic_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    matches!(
        text.as_ref(),
        "/" | "/home"
            | "/root"
            | "/etc"
            | "/usr"
            | "/var"
            | "/boot"
            | "/dev"
            | "/proc"
            | "/sys"
            | "/run"
            | "/opt"
            | "/srv"
    ) || [
        "/etc/", "/usr/", "/var/", "/boot/", "/dev/", "/proc/", "/sys/", "/bin/", "/sbin/",
        "/lib/", "/lib64/", "/root/", "/run/", "/opt/", "/srv/",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix))
}

fn is_user_home_root(path: &Path) -> bool {
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return false;
    }
    if components.next().and_then(|part| part.as_os_str().to_str()) != Some("home") {
        return false;
    }
    let Some(user) = components.next() else {
        return false;
    };
    !matches!(user, Component::CurDir | Component::ParentDir) && components.next().is_none()
}

fn target_text_starts_with(path: &Path, prefix: &str) -> bool {
    path.to_string_lossy().starts_with(prefix)
}

fn forbidden_docker_segment(segment: &[String]) -> bool {
    let joined = segment.join(" ");
    joined.contains("--privileged")
        || joined.contains("--pid=host")
        || joined.contains("--pid host")
        || joined.contains("--ipc=host")
        || joined.contains("--ipc host")
        || joined.contains("--userns=host")
        || joined.contains("--userns host")
        || joined.contains("--network=host")
        || joined.contains("--network host")
        || joined.contains("docker.sock")
        || joined.contains("-v /:/")
        || joined.contains("--volume /:/")
        || joined.contains("-v /dev:")
        || joined.contains("--volume /dev:")
}

/// Destructive or outward-facing work that an autonomous office may perform
/// only after a distinct critical confirmation.
pub fn critical_command_reason(command: &str, roots: &[PathBuf]) -> Option<String> {
    if let Some(reason) = dangerous_command_reason(command, roots) {
        return Some(reason);
    }
    for nested in nested_shell_commands(command) {
        if let Some(reason) = critical_command_reason(&nested, roots) {
            return Some(format!("nested shell command: {reason}"));
        }
    }
    let words = tokenize(command);
    let mut cwd = roots.first().cloned();
    for segment in segments(&words) {
        if segment.is_empty() {
            continue;
        }
        if let Some(reason) = critical_segment_reason(segment, roots, cwd.as_deref()) {
            return Some(reason);
        }
        let normalized = strip_assignment_prefix(segment);
        let Some(first) = normalized.first() else {
            continue;
        };
        let program = basename(first);
        if matches!(program.as_str(), "cd" | "pushd") {
            if let Ok(Some(next)) = resolve_directory_change(normalized, roots, cwd.as_deref()) {
                cwd = Some(next);
            }
        }
    }
    None
}

fn critical_segment_reason(
    segment: &[String],
    roots: &[PathBuf],
    cwd: Option<&Path>,
) -> Option<String> {
    let segment = strip_assignment_prefix(segment);
    if segment.first().map(String::as_str) == Some("for") {
        return None;
    }
    if let Some(rest) = strip_control_prefix(segment) {
        return critical_segment_reason(rest, roots, cwd);
    }
    let first = segment.first()?;
    let program = basename(first);
    if matches!(program.as_str(), "eval" | "source" | ".") {
        return Some("indirect shell execution can run destructive commands".to_string());
    }
    if matches!(
        program.as_str(),
        "env"
            | "command"
            | "builtin"
            | "exec"
            | "busybox"
            | "nohup"
            | "setsid"
            | "time"
            | "timeout"
            | "stdbuf"
    ) {
        return match wrapped_command(segment) {
            Some(rest) => critical_command_reason(&rest.join(" "), roots),
            None => Some("shell wrapper options cannot be verified safely".to_string()),
        };
    }
    if matches!(
        program.as_str(),
        "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh"
    ) {
        if let Some(index) = segment
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(index, word)| {
                let is_command_flag = word == "-c"
                    || (word.starts_with('-')
                        && !word.starts_with("--")
                        && word[1..].contains('c'));
                is_command_flag.then_some(index + 1)
            })
        {
            if let Some(inner) = segment.get(index) {
                return critical_command_reason(inner, &roots_with_cwd(roots, cwd));
            }
        }
        return Some("shell script execution can run destructive commands".to_string());
    }
    if matches!(
        program.as_str(),
        "python" | "python3" | "node" | "ruby" | "perl" | "php" | "deno" | "bun"
    ) {
        let lowered = segment.join(" ").to_ascii_lowercase();
        if [
            "remove(",
            "unlink(",
            "rmtree(",
            "rmsync(",
            "truncate(",
            "rm -rf ",
            "drop database",
            "drop schema",
            "drop table",
            "flushall",
            "flushdb",
        ]
        .iter()
        .any(|marker| lowered.contains(marker))
        {
            return Some("inline code can delete or destroy data".to_string());
        }
    }
    if is_delete_command(segment) {
        let recursive = segment.iter().any(|word| {
            word == "-r"
                || word == "-R"
                || word == "--recursive"
                || (word.starts_with('-') && !word.starts_with("--") && word.contains('r'))
        });
        for target in segment.iter().skip(1).filter(|word| !word.starts_with('-')) {
            if important_target(target, roots, cwd)
                || (recursive && !disposable_target(target, roots, cwd))
            {
                return Some(format!(
                    "deleting '{}' can remove important work or data",
                    target
                ));
            }
        }
    }
    if program == "find"
        && (segment.iter().any(|word| word == "-delete")
            || segment.windows(2).any(|pair| {
                pair[0] == "-exec"
                    && matches!(basename(&pair[1]).as_str(), "rm" | "shred" | "unlink")
            }))
        && find_scan_target(segment).is_some_and(|target| {
            important_target(&target, roots, cwd) || !disposable_target(&target, roots, cwd)
        })
    {
        return Some("recursive deletion can remove important work or data".to_string());
    }
    if program == "xargs"
        && segment
            .iter()
            .any(|word| matches!(basename(word).as_str(), "rm" | "shred" | "unlink"))
    {
        return Some("xargs can delete files selected by another command".to_string());
    }
    if matches!(program.as_str(), "truncate" | "shred")
        && segment
            .iter()
            .skip(1)
            .any(|target| !target.starts_with('-') && important_target(target, roots, cwd))
    {
        return Some("truncating or shredding important data is irreversible".to_string());
    }
    if critical_external_command(segment) {
        return Some(format!(
            "'{}' can change shared, remote or production state",
            segment.join(" ")
        ));
    }
    None
}

fn critical_external_command(segment: &[String]) -> bool {
    let Some(first) = segment.first() else {
        return false;
    };
    let program = basename(first);
    let has = |needle: &str| segment.iter().any(|word| word == needle);
    let subcommand = git_subcommand(segment)
        .unwrap_or_else(|| segment.get(1).map(String::as_str).unwrap_or_default());
    match program.as_str() {
        "git" => subcommand == "push",
        "cargo" => has("publish") || has("install") || has("update") || has("uninstall"),
        "npm" | "pnpm" | "yarn" | "bun" => {
            has("publish")
                || has("install")
                || has("ci")
                || has("uninstall")
                || has("update")
                || has("add")
                || has("remove")
                || has("upgrade")
                || has("exec")
                || has("x")
                || (has("run") && has("deploy"))
        }
        "python" | "python3" | "node" | "ruby" | "perl" | "php" | "deno" => !segment
            .iter()
            .any(|word| matches!(word.as_str(), "-c" | "--eval" | "-e")),
        "make" | "just" | "rake" | "cap" => has("deploy"),
        "systemctl" | "service" => {
            has("stop") || has("restart") || has("disable") || has("mask") || has("unmask")
        }
        "docker" => {
            has("prune")
                || has("rm")
                || has("build")
                || has("run")
                || has("exec")
                || has("start")
                || has("stop")
                || has("restart")
                || has("kill")
                || has("pause")
                || has("unpause")
                || has("rename")
                || has("update")
                || segment.windows(2).any(|pair| {
                    pair[0] == "compose" && matches!(pair[1].as_str(), "up" | "down" | "build")
                })
                || segment
                    .windows(2)
                    .any(|pair| matches!(pair[0].as_str(), "volume" | "network") && pair[1] == "rm")
                || segment
                    .windows(2)
                    .any(|pair| pair[0] == "stack" && pair[1] == "deploy")
                || segment
                    .windows(2)
                    .any(|pair| pair[0] == "compose" && pair[1] == "push")
        }
        // Shell SSH is always critical: option parsing and remote shell
        // semantics are not a safe autonomy boundary. The forbidden pass still
        // inspects the complete remote argv for root/machine actions.
        "ssh" | "scp" | "sftp" | "rsync" => true,
        "aws" | "gcloud" | "az" | "doctl" | "fly" | "railway" | "vercel" | "netlify" | "heroku"
        | "gh" | "kubectl" | "helm" | "terraform" => true,
        "curl" => {
            let curlrc_disabled = segment
                .get(1)
                .is_some_and(|word| matches!(word.as_str(), "-q" | "--disable"));
            !curlrc_disabled
                || segment.iter().any(|word| {
                    let lower = word.to_ascii_lowercase();
                    matches!(
                        lower.as_str(),
                        "-d" | "--data"
                            | "--data-raw"
                            | "--data-binary"
                            | "--form"
                            | "-F"
                            | "--form-string"
                            | "--data-urlencode"
                            | "-t"
                            | "--upload-file"
                            | "--json"
                            | "--post301"
                            | "--post302"
                            | "--post303"
                    ) || word.starts_with("--data=")
                        || word.starts_with("--form=")
                        || word.starts_with("--form-string=")
                        || word.starts_with("--data-urlencode=")
                        || word == "-K"
                        || (word.starts_with("-K") && word.len() > 2)
                        || word == "--config"
                        || word.starts_with("--config=")
                        || word.starts_with("--upload-file=")
                        || (word.starts_with("-d") && word.len() > 2)
                        || word == "-F"
                        || (word.starts_with("-F") && word.len() > 2)
                        || (word.starts_with("-T") && word.len() > 2)
                        || word.strip_prefix("-X").is_some_and(|method| {
                            !method.trim_matches(['\'', '"']).eq_ignore_ascii_case("GET")
                        })
                        || word.strip_prefix("--request").is_some_and(|method| {
                            let method = method.trim_start_matches('=').trim_matches(['\'', '"']);
                            !method.eq_ignore_ascii_case("GET")
                        })
                })
        }
        "wget" => segment.iter().any(|word| {
            word.starts_with("--post-data")
                || word.starts_with("--post-file")
                || word.strip_prefix("--method").is_some_and(|method| {
                    !method.trim_start_matches('=').eq_ignore_ascii_case("GET")
                })
        }),
        "psql" | "mysql" | "mariadb" | "sqlite3" | "mongosh" | "mongo" | "cqlsh"
        | "clickhouse-client" | "duckdb"
            if segment.iter().any(|word| {
                matches!(word.as_str(), "-f" | "--file" | "<" | ".read")
                    || word.starts_with("--file=")
                    || word.starts_with("\\i")
                    || word.starts_with("\\ir")
                    || (word.starts_with("-f") && word.len() > 2 && !word.starts_with("--"))
            }) =>
        {
            true
        }
        "redis-cli" => {
            let command = segment.get(1).map(|word| word.to_ascii_uppercase());
            !matches!(
                command.as_deref(),
                Some(
                    "GET"
                        | "MGET"
                        | "SCAN"
                        | "KEYS"
                        | "INFO"
                        | "PING"
                        | "TTL"
                        | "PTTL"
                        | "EXISTS"
                        | "TYPE"
                        | "HGET"
                        | "HMGET"
                        | "HGETALL"
                        | "LRANGE"
                        | "SMEMBERS"
                        | "ZRANGE"
                        | "DBSIZE"
                )
            )
        }
        "http" => segment.iter().any(|word| {
            matches!(
                word.to_ascii_uppercase().as_str(),
                "POST" | "PUT" | "PATCH" | "DELETE"
            )
        }),
        _ => !matches!(
            program.as_str(),
            "ls" | "cat"
                | "echo"
                | "printf"
                | "pwd"
                | "find"
                | "grep"
                | "egrep"
                | "fgrep"
                | "rg"
                | "ag"
                | "sed"
                | "awk"
                | "head"
                | "tail"
                | "wc"
                | "stat"
                | "file"
                | "tree"
                | "fd"
                | "touch"
                | "mkdir"
                | "cp"
                | "mv"
                | "ln"
                | "rm"
                | "rmdir"
                | "unlink"
                | "shred"
                | "truncate"
                | "chmod"
                | "chown"
                | "tar"
                | "zip"
                | "unzip"
                | "ffmpeg"
                | "convert"
                | "magick"
                | "date"
                | "sleep"
                | "true"
                | "false"
                | "test"
                | "cd"
                | "pushd"
                | "pytest"
                | "vitest"
                | "jest"
                | "tsc"
                | "eslint"
                | "ruff"
                | "mypy"
                | "go"
                | "gcc"
                | "g++"
                | "clang"
                | "cmake"
                | "ninja"
                | "dotnet"
                | "mvn"
                | "gradle"
                | "rustc"
                | "psql"
                | "mysql"
                | "mariadb"
                | "sqlite3"
                | "mongosh"
                | "mongo"
                | "cqlsh"
                | "clickhouse-client"
                | "duckdb"
        ),
    }
}

fn ssh_remote_command(segment: &[String]) -> Option<String> {
    if basename(segment.first()?) != "ssh" {
        return None;
    }
    let mut index = 1;
    while index < segment.len() {
        let word = &segment[index];
        if word == "--" {
            index += 1;
            break;
        }
        if matches!(
            word.as_str(),
            "-B" | "-b"
                | "-c"
                | "-D"
                | "-E"
                | "-e"
                | "-F"
                | "-I"
                | "-i"
                | "-J"
                | "-L"
                | "-l"
                | "-m"
                | "-O"
                | "-o"
                | "-p"
                | "-Q"
                | "-R"
                | "-S"
                | "-W"
                | "-w"
        ) {
            index += 2;
            continue;
        }
        if word.starts_with('-') {
            index += 1;
            continue;
        }
        break;
    }
    let host = segment.get(index)?;
    let _ = host;
    let remote = &segment[index + 1..];
    (!remote.is_empty()).then(|| remote.join(" "))
}

fn git_subcommand(segment: &[String]) -> Option<&str> {
    if basename(segment.first()?) != "git" {
        return None;
    }
    let mut index = 1;
    while index < segment.len() && segment[index].starts_with('-') {
        if matches!(
            segment[index].as_str(),
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--exec-path"
        ) {
            index += 2;
        } else {
            index += 1;
        }
    }
    segment.get(index).map(String::as_str)
}

fn disposable_target(raw: &str, roots: &[PathBuf], cwd: Option<&Path>) -> bool {
    let expanded = expand_path(raw);
    let target = if expanded.is_absolute() {
        expanded
    } else {
        lexical_join(
            cwd.filter(|path| inside_any(path, roots))
                .or_else(|| roots.first().map(PathBuf::as_path))
                .unwrap_or_else(|| Path::new(".")),
            &expanded,
        )
    };
    // Judge the path relative to its workspace. A checkout under `/tmp` is
    // not disposable merely because an ancestor directory is named `tmp`.
    let relative = roots
        .iter()
        .find_map(|root| {
            let root = canonicalize_or_normalize(root);
            let target = canonicalize_or_normalize(&target);
            target.strip_prefix(root).ok().map(Path::to_path_buf)
        })
        .unwrap_or(target);
    relative.components().any(|component| {
        matches!(
            component,
            Component::Normal(name)
                if matches!(
                    name.to_string_lossy().to_ascii_lowercase().as_str(),
                    "build"
                        | "dist"
                        | "target"
                        | "node_modules"
                        | ".cache"
                        | "cache"
                        | "coverage"
                        | ".next"
                        | "out"
                        | "tmp"
                        | "temp"
                        | "logs"
                        | "__pycache__"
                        | ".pytest_cache"
                        | ".venv"
                        | "venv"
                )
        )
    })
}

fn important_target(raw: &str, roots: &[PathBuf], cwd: Option<&Path>) -> bool {
    if disposable_target(raw, roots, cwd) {
        return false;
    }
    let expanded = expand_path(raw);
    let target = if expanded.is_absolute() {
        expanded
    } else {
        lexical_join(
            cwd.filter(|path| inside_any(path, roots))
                .or_else(|| roots.first().map(PathBuf::as_path))
                .unwrap_or_else(|| Path::new(".")),
            &expanded,
        )
    };
    let Some(name) = target
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
    else {
        return false;
    };
    matches!(
        name.as_str(),
        ".env"
            | ".git"
            | ".ssh"
            | ".config"
            | "readme"
            | "readme.md"
            | "license"
            | "license.md"
            | "makefile"
            | "dockerfile"
            | "package.json"
            | "package-lock.json"
            | "bun.lock"
            | "bun.lockb"
            | "cargo.toml"
            | "cargo.lock"
            | "pyproject.toml"
            | "requirements.txt"
            | "docker-compose.yml"
            | "compose.yml"
            | "compose.yaml"
            | "src"
            | "tests"
            | "docs"
            | "config"
            | "production"
            | "prod"
            | "data"
            | "database"
            | "backups"
            | "db"
    ) || matches!(
        target.extension().and_then(|ext| ext.to_str()),
        Some(
            "rs" | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "py"
                | "go"
                | "java"
                | "sql"
                | "db"
                | "sqlite"
                | "env"
                | "toml"
                | "yaml"
                | "yml"
        )
    )
}

/// Root/machine actions that must never become an approval card.
pub fn forbidden_tool_call_reason(
    tool_name: &str,
    arguments: &serde_json::Value,
    roots: &[PathBuf],
) -> Option<String> {
    match tool_name {
        "shell_exec" => arguments
            .get("command")
            .and_then(|value| value.as_str())
            .and_then(|command| forbidden_command_reason(command, roots)),
        "task_runner" => arguments
            .get("task")
            .or_else(|| arguments.get("command"))
            .and_then(|value| value.as_str())
            .and_then(|command| forbidden_command_reason(command, roots)),
        "file_write" | "file_edit" | "code_edit" | "note_manager" | "env_manager"
        | "make_document" | "make_slides" => {
            dangerous_tool_call_reason(tool_name, arguments, roots)
        }
        // db_query is a read-only tool. A write statement is not an approvable
        // capability; approving the card could never make it execute safely.
        "db_query" => dangerous_tool_call_reason(tool_name, arguments, roots),
        "docker" => arguments
            .get("args")
            .and_then(|value| value.as_str())
            .and_then(|args| {
                let mut segment = vec![
                    "docker".to_string(),
                    arguments
                        .get("action")
                        .and_then(|value| value.as_str())
                        .unwrap_or("ps")
                        .to_string(),
                ];
                segment.extend(tokenize(args));
                (forbidden_docker_segment(&segment)
                    || check_docker(&segment, roots).is_some()
                    || process_detach_segment_reason(&segment).is_some())
                .then(|| {
                    "privileged, host-wide or detached container access is never approvable"
                        .to_string()
                })
            }),
        "package_manager"
            if arguments.get("manager").and_then(|value| value.as_str()) == Some("apt")
                && matches!(
                    arguments.get("action").and_then(|value| value.as_str()),
                    Some("install" | "update")
                ) =>
        {
            Some("administrator package-manager operations are never approvable".to_string())
        }
        "ssh_remote"
            if arguments.get("action").and_then(|value| value.as_str()) == Some("exec") =>
        {
            arguments
                .get("command")
                .and_then(|value| value.as_str())
                .and_then(forbidden_remote_command_reason)
        }
        _ => None,
    }
}

/// Refuse task definitions whose executable paths cannot be bound to a stable
/// fingerprint, as well as concrete root/machine destruction.
pub fn forbidden_task_preview_reason(preview: &TaskPreview, roots: &[PathBuf]) -> Option<String> {
    if let Some(reason) = &preview.unverifiable {
        return Some(reason.clone());
    }
    if preview.definition.contains('$') || preview.definition.contains('`') {
        return Some(
            "project task uses variable expansion that cannot bind its executable snapshot"
                .to_string(),
        );
    }
    forbidden_command_reason(&preview.command, roots)
        .or_else(|| forbidden_command_reason(&preview.definition, roots))
}

/// Classify the resolved script/recipe for a project task. The runtime stores
/// this exact preview on the call so execution can reject concurrent edits.
pub fn critical_task_preview_reason(preview: &TaskPreview, roots: &[PathBuf]) -> Option<String> {
    let mut ordered = vec![preview.cwd.clone()];
    ordered.extend(roots.iter().filter(|root| *root != &preview.cwd).cloned());
    critical_command_reason(&preview.command, &ordered)
        .or_else(|| critical_command_reason(&preview.definition, &ordered))
        .or_else(|| preview.ambiguous.clone())
}

/// Scoped destructive or outward-facing actions that autonomous office agents
/// must confirm before execution.
pub fn critical_tool_call_reason(
    tool_name: &str,
    arguments: &serde_json::Value,
    roots: &[PathBuf],
) -> Option<String> {
    if let Some(reason) = dangerous_tool_call_reason(tool_name, arguments, roots) {
        return Some(reason);
    }
    match tool_name {
        "shell_exec" => arguments
            .get("command")
            .and_then(|value| value.as_str())
            .and_then(|command| critical_command_reason(command, roots)),
        "task_runner" => arguments
            .get("task")
            .or_else(|| arguments.get("command"))
            .and_then(|value| value.as_str())
            .and_then(|task| {
                critical_command_reason(task, roots).or_else(|| {
                    let name = task.trim().to_ascii_lowercase();
                    matches!(
                        name.as_str(),
                        "clean" | "reset" | "destroy" | "deploy" | "publish" | "release" | "prune"
                    )
                    .then(|| {
                        format!(
                            "project task '{}' can remove, publish or deploy shared work",
                            task
                        )
                    })
                })
            }),
        "git" if arguments.get("action").and_then(|value| value.as_str()) == Some("push") => {
            Some("pushing changes modifies shared remote history".to_string())
        }
        "delete_routine" => {
            Some("deleting a routine removes its schedule and event triggers".to_string())
        }
        "messaging_post" => {
            Some("posting a message sends content outside the workspace".to_string())
        }
        "http_request"
            if arguments
                .get("method")
                .and_then(|value| value.as_str())
                .is_some_and(|method| !method.eq_ignore_ascii_case("GET")) =>
        {
            Some("mutating HTTP requests can change external systems".to_string())
        }
        "ssh_remote" => {
            let action = arguments.get("action").and_then(|value| value.as_str());
            if let Some(identity) = arguments
                .get("identity")
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let path = ravenbot_core::expand_home(identity);
                if !roots.is_empty() && !inside_any(&path, roots) {
                    return Some(
                        "using an SSH identity outside the workspace exposes a host credential"
                            .to_string(),
                    );
                }
            }
            match action {
                Some("copy_to" | "tunnel") => Some(
                    "remote writes and tunnels affect systems outside the workspace".to_string(),
                ),
                Some("exec") => Some(
                    "remote shell execution can change systems outside the workspace".to_string(),
                ),
                _ => None,
            }
        }
        "remove_api_key" => {
            Some("removing a credential can break connected agents and services".to_string())
        }
        "file_edit" | "code_edit" if patch_deletes_file(arguments) => {
            Some("deleting a file through a patch can remove important work".to_string())
        }
        "note_manager"
            if arguments.get("action").and_then(|value| value.as_str()) == Some("delete") =>
        {
            Some("deleting a note removes workspace information".to_string())
        }
        "env_manager"
            if matches!(
                arguments.get("action").and_then(|value| value.as_str()),
                Some("delete" | "sync")
            ) =>
        {
            Some("removing or syncing environment values can break connected services".to_string())
        }
        "docker"
            if matches!(
                arguments.get("action").and_then(|value| value.as_str()),
                Some("build" | "run")
            ) =>
        {
            Some(
                "container builds and runs can execute project code and mutate workspace data"
                    .to_string(),
            )
        }
        "package_manager"
            if !matches!(
                arguments.get("action").and_then(|value| value.as_str()),
                Some("search" | "list" | "outdated" | "info" | "audit")
            ) =>
        {
            Some("package lifecycle operations can run scripts and change dependencies".to_string())
        }
        "api_tester"
            if arguments.get("action").and_then(|value| value.as_str()) != Some("health_check")
                && (arguments.get("action").and_then(|value| value.as_str())
                    != Some("request")
                    || arguments
                        .get("method")
                        .and_then(|value| value.as_str())
                        .is_some_and(|method| {
                            !matches!(
                                method.to_ascii_uppercase().as_str(),
                                "GET" | "HEAD" | "OPTIONS"
                            )
                        })) =>
        {
            Some("API tests can mutate external systems".to_string())
        }
        "browser_dom"
            if matches!(
                arguments.get("action").and_then(|value| value.as_str()),
                Some("click" | "fill" | "press" | "eval" | "reload")
            ) =>
        {
            Some("browser mutations can submit forms or execute page JavaScript".to_string())
        }
        "computer_control"
            if !matches!(
                arguments.get("action").and_then(|value| value.as_str()),
                Some("windows" | "screenshot" | "screenshot_window" | "wait")
            ) =>
        {
            Some("desktop control can launch programs and change host state".to_string())
        }
        "close_task" | "close_wait" => {
            Some("closing active work cancels a running or queued task".to_string())
        }
        "image_gen" | "analyze_image" => Some(
            "model-backed media tools can incur cost and send workspace content externally"
                .to_string(),
        ),
        _ => None,
    }
}

/// Refuse a whole-machine scan that should be a `file_tree` / `code_search`
/// call. Workspace-scoped scans are allowed.
pub fn wasteful_scan_reason(command: &str, roots: &[PathBuf]) -> Option<String> {
    let words = tokenize(command);
    for segment in segments(&words) {
        if segment.is_empty() {
            continue;
        }
        let Some(program) = segment.first().map(|word| basename(word)) else {
            continue;
        };
        match program.as_str() {
            "find" | "fd" => {
                if let Some(target) = find_scan_target(segment) {
                    if is_whole_machine_target(&target, roots) {
                        return Some(format!(
                            "scanning '{}' reads the whole machine. Use file_tree for paths and code_search for content inside the workspace",
                            target
                        ));
                    }
                }
            }
            "grep" | "egrep" | "fgrep" | "rg" | "ag" => {
                if segment
                    .iter()
                    .any(|word| word == "-r" || word == "-R" || word == "--recursive")
                {
                    if let Some(target) = last_path_argument(segment) {
                        if is_whole_machine_target(&target, roots) {
                            return Some(format!(
                                "recursive grep over '{}' reads the whole machine. Use code_search for content inside the workspace",
                                target
                            ));
                        }
                    }
                }
            }
            "ls" | "du" | "tree" => {
                if let Some(target) = last_path_argument(segment) {
                    if is_whole_machine_target(&target, roots) {
                        return Some(format!(
                            "listing '{}' walks outside the workspace. Use file_tree for the workspace tree",
                            target
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    None
}

// ── token / segment parsing ───────────────────────────────────────────────

/// Split a shell line into words, preserving quoted arguments as one word.
///
/// This is not a shell parser and does not try to be: it only has to see the
/// program, its flags, and the path arguments that follow. Quote handling is
/// enough to keep `rm -rf "My Folder"` from being read as two targets.
pub(crate) fn tokenize(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for ch in command.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '\n' | '\r' => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
                words.push(";".to_string());
            }
            c if c.is_whitespace() => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            ';' | '|' | '&' => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
                words.push(ch.to_string());
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Commands hidden inside `$()`, backticks, or process substitution.
///
/// The tokenizer intentionally does not evaluate shell syntax. It still must
/// not let `echo $(rm -rf /)` look like a harmless `echo`, so nested command
/// strings are classified independently before the outer words are checked.
fn nested_shell_commands(command: &str) -> Vec<String> {
    let bytes = command.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let open = if bytes[index..].starts_with(b"$(")
            || bytes[index..].starts_with(b"<(")
            || bytes[index..].starts_with(b">(")
        {
            Some((index + 2, ')', true))
        } else if bytes[index] == b'`' {
            Some((index + 1, '`', false))
        } else {
            None
        };
        let Some((start, close, nested_parens)) = open else {
            index += 1;
            continue;
        };
        let mut cursor = start;
        let mut depth = 1usize;
        let mut quote = None;
        let mut escaped = false;
        let mut found = false;
        while cursor < bytes.len() {
            let ch = bytes[cursor] as char;
            if escaped {
                escaped = false;
                cursor += 1;
                continue;
            }
            if ch == '\\' && quote != Some('\'') {
                escaped = true;
                cursor += 1;
                continue;
            }
            if let Some(active) = quote {
                if ch == active {
                    quote = None;
                }
                cursor += 1;
                continue;
            }
            if ch == '\'' || ch == '"' {
                quote = Some(ch);
                cursor += 1;
                continue;
            }
            if nested_parens && ch == '(' {
                depth += 1;
            } else if nested_parens && ch == ')' && depth > 1 {
                depth -= 1;
            } else if ch == close {
                out.push(command[start..cursor].to_string());
                index = cursor + 1;
                found = true;
                break;
            }
            cursor += 1;
        }
        if !found {
            index += 1;
        }
    }
    out
}

/// Split words at `;`, `&&`, `||`, and pipes.
fn segments(words: &[String]) -> Vec<&[String]> {
    let mut out = Vec::new();
    let mut start = 0;
    for (index, word) in words.iter().enumerate() {
        if matches!(word.as_str(), ";" | "|" | "||" | "&&" | "&") {
            if index > start {
                out.push(&words[start..index]);
            }
            start = index + 1;
        }
    }
    if start < words.len() {
        out.push(&words[start..]);
    }
    out
}

// ── per-segment checks ────────────────────────────────────────────────────

fn strip_assignment_prefix(mut segment: &[String]) -> &[String] {
    while segment
        .first()
        .is_some_and(|word| is_shell_assignment(word))
    {
        segment = &segment[1..];
    }
    segment
}

fn strip_control_prefix(segment: &[String]) -> Option<&[String]> {
    let first = segment.first()?;
    matches!(
        first.as_str(),
        "if" | "then"
            | "elif"
            | "else"
            | "fi"
            | "do"
            | "done"
            | "while"
            | "until"
            | "for"
            | "case"
            | "esac"
            | "{"
            | "}"
            | "!"
    )
    .then_some(&segment[1..])
}

fn is_shell_assignment(word: &str) -> bool {
    let Some(equal) = word.find('=') else {
        return false;
    };
    let name = &word[..equal];
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn process_detach_segment_reason(segment: &[String]) -> Option<String> {
    let segment = strip_assignment_prefix(segment);
    let program = basename(segment.first()?);
    if matches!(
        program.as_str(),
        "start-stop-daemon"
            | "systemd-run"
            | "daemon"
            | "daemonize"
            | "at"
            | "setsid"
            | "disown"
            | "bg"
    ) {
        return Some(format!(
            "'{program}' can detach from the approved operation"
        ));
    }
    if let Some(reason) = segment.iter().skip(1).find_map(|word| {
        let lower = word.to_ascii_lowercase();
        (matches!(
            lower.as_str(),
            "--background" | "--daemon" | "--detach" | "--double-fork"
        ) || ["--background=", "--daemon=", "--detach=", "--double-fork="]
            .iter()
            .any(|prefix| lower.starts_with(prefix)))
        .then(|| format!("'{word}' can detach from the approved operation"))
    }) {
        return Some(reason);
    }
    if matches!(program.as_str(), "docker" | "podman" | "nerdctl") {
        if segment
            .iter()
            .skip(1)
            .any(|word| word.starts_with('-') && !word.starts_with("--") && word[1..].contains('d'))
        {
            return Some("detached container mode can outlive the approved operation".to_string());
        }
        if segment
            .windows(2)
            .any(|pair| pair[0] == "stack" && pair[1] == "deploy")
        {
            return Some(
                "container stack deployment detaches from the approved operation".to_string(),
            );
        }
    }
    if matches!(program.as_str(), "systemctl" | "service") {
        let words: Vec<String> = segment
            .iter()
            .skip(1)
            .map(|word| word.to_ascii_lowercase())
            .collect();
        if words.iter().any(|word| {
            matches!(
                word.as_str(),
                "start"
                    | "stop"
                    | "restart"
                    | "reload"
                    | "try-restart"
                    | "reload-or-restart"
                    | "force-reload"
                    | "condrestart"
                    | "enable"
                    | "disable"
                    | "mask"
                    | "unmask"
                    | "link"
                    | "revert"
                    | "edit"
                    | "set-property"
                    | "daemon-reload"
                    | "daemon-reexec"
                    | "isolate"
                    | "switch-root"
                    | "suspend"
                    | "hibernate"
                    | "hybrid-sleep"
                    | "poweroff"
                    | "reboot"
                    | "halt"
                    | "default"
                    | "preset"
                    | "kill"
                    | "freeze"
                    | "thaw"
            )
        }) {
            return Some(
                "service-manager mutations persist outside the approved operation".to_string(),
            );
        }
        if !words.iter().any(|word| {
            matches!(
                word.as_str(),
                "status"
                    | "show"
                    | "list-units"
                    | "list-unit-files"
                    | "list-timers"
                    | "list-jobs"
                    | "is-active"
                    | "is-enabled"
                    | "is-failed"
                    | "is-system-running"
                    | "cat"
                    | "help"
                    | "--help"
                    | "-h"
                    | "--version"
                    | "--status-all"
            )
        }) {
            return Some("unrecognized service-manager operation cannot be verified".to_string());
        }
    }
    None
}

/// Shared detachment boundary for shell classification and task preflight.
/// Ordinary synchronous child-process APIs are safe under process-group
/// supervision; session/daemon creation is not.
pub(crate) fn command_detaches_process(command: &str) -> bool {
    let lowered = command.to_ascii_lowercase();
    if [
        "subprocess.popen",
        "popen(",
        "start_new_session",
        "os.fork",
        "multiprocessing.process",
        "daemon=true",
        "start-process",
        "createprocess",
        "child_process.spawn",
        "detached:true",
        "detached: true",
        ".unref(",
        "process.daemon",
        "fork(",
        "setsid",
        "setpgid",
        "process_group",
        "create_new_process_group",
        "detached_process",
        "daemonize",
        "double-fork",
        "--background",
        "--daemon",
        "--detach",
    ]
    .iter()
    .any(|marker| lowered.contains(marker))
    {
        return true;
    }
    let words = tokenize(command);
    segments(&words)
        .iter()
        .any(|segment| process_detach_segment_reason(segment).is_some())
}

fn roots_with_cwd(roots: &[PathBuf], cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut ordered = roots.to_vec();
    if let Some(cwd) = cwd {
        if roots.is_empty() || inside_any(cwd, roots) {
            ordered.retain(|root| root != cwd);
            ordered.insert(0, cwd.to_path_buf());
        }
    }
    ordered
}

fn env_chdir_target(segment: &[String]) -> Option<&str> {
    if basename(segment.first()?) != "env" {
        return None;
    }
    let mut target = None;
    let mut index = 1;
    while index < segment.len() {
        let word = &segment[index];
        if matches!(word.as_str(), "-" | "--") {
            index += 1;
            continue;
        }
        if is_shell_assignment(word)
            || matches!(
                word.as_str(),
                "-i" | "--ignore-environment"
                    | "-0"
                    | "--null"
                    | "-v"
                    | "--debug"
                    | "-u"
                    | "--unset"
            )
            || word.starts_with("--unset=")
        {
            index += if matches!(word.as_str(), "-u" | "--unset") {
                2
            } else {
                1
            };
            continue;
        }
        if matches!(word.as_str(), "-C" | "--chdir") {
            target = segment.get(index + 1).map(String::as_str);
            index += 2;
            continue;
        }
        if let Some(value) = word
            .strip_prefix("--chdir=")
            .or_else(|| word.strip_prefix("-C").filter(|_| word.len() > 2))
        {
            target = Some(value);
            index += 1;
            continue;
        }
        if word == "-S" || word == "--split-string" {
            return None;
        }
        break;
    }
    target
}

/// Return the command after a small, understood wrapper grammar. `None` means
/// the wrapper is too ambiguous to classify and must fail closed.
fn wrapped_command(segment: &[String]) -> Option<&[String]> {
    let program = basename(segment.first()?);
    let mut index = 1;
    match program.as_str() {
        "env" => {
            while index < segment.len() {
                let word = &segment[index];
                if matches!(word.as_str(), "-" | "--") {
                    index += 1;
                    continue;
                }
                if is_shell_assignment(word)
                    || matches!(
                        word.as_str(),
                        "-i" | "--ignore-environment" | "-0" | "--null" | "-v" | "--debug"
                    )
                    || word.starts_with("--unset=")
                    || word.starts_with("--chdir=")
                    || (word.starts_with("-C") && word.len() > 2)
                {
                    index += 1;
                } else if matches!(word.as_str(), "-u" | "--unset" | "-C" | "--chdir") {
                    index += 2;
                } else if word == "-S" || word == "--split-string" {
                    return None;
                } else {
                    break;
                }
            }
        }
        "command" | "builtin" => {
            while index < segment.len()
                && matches!(segment[index].as_str(), "--" | "-p" | "-v" | "-V")
            {
                index += 1;
            }
        }
        "exec" => {
            while index < segment.len() {
                if segment[index] == "--" {
                    index += 1;
                } else if segment[index] == "-a" {
                    index += 2;
                } else if segment[index].starts_with('-') {
                    index += 1;
                } else {
                    break;
                }
            }
        }
        "busybox" | "nohup" | "setsid" => {
            while index < segment.len()
                && (segment[index] == "--" || segment[index].starts_with('-'))
            {
                index += 1;
            }
        }
        "time" => {
            while index < segment.len()
                && (segment[index] == "--" || segment[index].starts_with('-'))
            {
                if matches!(
                    segment[index].as_str(),
                    "-f" | "--format" | "-o" | "--output"
                ) {
                    index += 2;
                } else {
                    index += 1;
                }
            }
        }
        "timeout" => {
            while index < segment.len() && segment[index].starts_with('-') {
                if matches!(
                    segment[index].as_str(),
                    "-s" | "--signal" | "-k" | "--kill-after"
                ) {
                    index += 2;
                } else {
                    index += 1;
                }
            }
            if index < segment.len() {
                index += 1; // duration
            }
        }
        "stdbuf" => {
            while index < segment.len() {
                if matches!(segment[index].as_str(), "-o" | "-e" | "-i") {
                    index += 2;
                } else if segment[index] == "--" || segment[index].starts_with('-') {
                    index += 1;
                } else {
                    break;
                }
            }
        }
        _ => {}
    }
    (index <= segment.len()).then_some(&segment[index..])
}

fn check_segment(segment: &[String], roots: &[PathBuf], cwd: Option<&Path>) -> Option<String> {
    let segment = strip_assignment_prefix(segment);
    if segment.first().map(String::as_str) == Some("for") {
        return None;
    }
    if let Some(rest) = strip_control_prefix(segment) {
        return check_segment(rest, roots, cwd);
    }
    let first = segment.first()?;
    let program = basename(first);

    // `env VAR=x cmd` and `command cmd` keep the real program in a later word.
    if matches!(
        program.as_str(),
        "env"
            | "command"
            | "builtin"
            | "exec"
            | "busybox"
            | "nohup"
            | "setsid"
            | "time"
            | "timeout"
            | "stdbuf"
    ) {
        let mut effective_cwd = cwd.map(Path::to_path_buf);
        if program == "env" {
            if let Some(target) = env_chdir_target(segment) {
                match resolve_directory_change(&["cd".to_string(), target.to_string()], roots, cwd)
                {
                    Ok(Some(next)) => effective_cwd = Some(next),
                    Ok(None) => {}
                    Err(_) => {
                        return Some(format!(
                            "env changes directory to '{}' outside the workspace",
                            target
                        ));
                    }
                }
            }
        }
        return match wrapped_command(segment) {
            Some(rest) => check_segment(rest, roots, effective_cwd.as_deref()),
            None => Some("shell wrapper options cannot be verified safely".to_string()),
        };
    }

    // `sh -c 'rm -rf /'` is one shell word, so the outer parser would never
    // see the delete. Recurse into the command string before anything else.
    if matches!(
        program.as_str(),
        "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh"
    ) {
        if let Some(index) = segment
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(index, word)| {
                let is_command_flag = word == "-c"
                    || (word.starts_with('-')
                        && !word.starts_with("--")
                        && word[1..].contains('c'));
                is_command_flag.then_some(index + 1)
            })
        {
            if let Some(inner) = segment.get(index) {
                return dangerous_command_reason(inner, &roots_with_cwd(roots, cwd));
            }
        }
    }

    // Python/Node/Ruby inline code is another way to reach the same deletes
    // without spelling a shell command. This is deliberately conservative: a
    // script that names protected state or a catastrophic verb is refused,
    // while ordinary interpreter work is untouched.
    if matches!(
        program.as_str(),
        "python" | "python3" | "node" | "ruby" | "perl" | "php" | "deno" | "bun"
    ) {
        let joined = segment.join(" ").to_ascii_lowercase();
        if joined.contains("ravenbot.db")
            || joined.contains("accounts.sqlite")
            || joined.contains("fleet.lock")
            || joined.contains("last-session.json")
        {
            return Some(
                "inline code may not touch RAVENBOT's database or session state".to_string(),
            );
        }
        for phrase in [
            "rm -rf /",
            "rm -rf /*",
            "mkfs",
            "drop database",
            "drop schema",
            "drop table",
            "truncate table",
            "flushall",
            "flushdb",
            "rmsync",
            "rmtree",
            "os.remove",
            "unlink(",
        ] {
            if joined.contains(phrase) {
                return Some(format!(
                    "inline code contains destructive operation '{}'",
                    phrase.trim()
                ));
            }
        }
    }

    if program == "sudo" || program == "doas" {
        // Privilege escalation is never part of an office task. Refuse it
        // rather than trying to reason about what it escalates to.
        return Some(format!(
            "'{}' asks for host administrator rights, which an office agent never needs",
            program
        ));
    }

    if program == "cd" || program == "pushd" {
        return resolve_directory_change(segment, roots, cwd).err();
    }

    if let Some(reason) = check_destructive_git(segment) {
        return Some(reason);
    }

    if let Some(reason) = check_disk_and_power(segment) {
        return Some(reason);
    }

    if let Some(reason) = check_docker(segment, roots) {
        return Some(reason);
    }

    if let Some(reason) = check_database_command(segment) {
        return Some(reason);
    }

    if let Some(reason) = check_protected_write(segment, roots, cwd) {
        return Some(reason);
    }

    if is_delete_command(segment) {
        if let Some(reason) = check_delete_targets(segment, roots, cwd) {
            return Some(reason);
        }
    }

    // `find … -delete` and `find … -exec rm …` are recursive deletes with no
    // `rm` at the front.
    if program == "find" {
        let destructive = segment.iter().any(|word| word == "-delete")
            || segment.windows(2).any(|pair| {
                pair[0] == "-exec"
                    && matches!(basename(&pair[1]).as_str(), "rm" | "shred" | "unlink")
            });
        if destructive {
            if let Some(target) = find_scan_target(segment) {
                if let Some(reason) = defend_target(&target, roots, cwd, "delete") {
                    return Some(reason);
                }
            }
        }
    }

    // A redirect into a block device is a disk wipe.
    if segment.iter().any(|word| {
        matches!(
            word.as_str(),
            ">/dev/sd" | ">/dev/nvme" | ">/dev/mmcblk" | "> /dev/sd" | "> /dev/nvme"
        )
    }) {
        return Some("writing to a block device destroys the disk".to_string());
    }

    None
}

/// Resolve a `cd`/`pushd` target, refusing a destination outside the roots.
/// `Ok(None)` means there is nothing to change (`cd` with no argument, `cd -`).
fn resolve_directory_change(
    segment: &[String],
    roots: &[PathBuf],
    cwd: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    let Some(target) = segment.get(1) else {
        return Ok(None);
    };
    // `cd -` returns to the previous directory and is harmless to inspect; a
    // workspace-aware shell has no meaning for it, so leave the tracked cwd
    // alone.
    if target == "-" {
        return Ok(None);
    }
    let expanded = expand_path(target);
    if roots.is_empty() {
        if expanded.is_absolute() || path_escapes(&expanded) {
            return Err(format!(
                "changing directory to '{}' leaves the workspace",
                target
            ));
        }
        return Ok(Some(lexical_join(cwd.unwrap_or(Path::new(".")), &expanded)));
    }

    let base = cwd
        .filter(|path| inside_any(path, roots))
        .or_else(|| roots.first().map(PathBuf::as_path))
        .unwrap_or(Path::new("."));
    let resolved = if expanded.is_absolute() {
        expanded
    } else {
        lexical_join(base, &expanded)
    };
    if !inside_any(&resolved, roots) {
        return Err(format!(
            "changing directory to '{}' leaves the office workspace; run commands inside {}",
            target,
            roots_display(roots)
        ));
    }
    Ok(Some(resolved))
}

fn check_destructive_git(segment: &[String]) -> Option<String> {
    if basename(segment.first()?) != "git" {
        return None;
    }
    // Skip global flags: `git -C path reset …`, `git --no-pager …`.
    let mut index = 1;
    while index < segment.len() && segment[index].starts_with('-') {
        if matches!(
            segment[index].as_str(),
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--exec-path"
        ) {
            index += 2;
        } else {
            index += 1;
        }
    }
    let subcommand = segment.get(index).map(String::as_str)?;
    let rest = &segment[index + 1..];
    let has = |needle: &str| rest.iter().any(|word| word == needle);
    let joined = rest.join(" ");

    match subcommand {
        "reset" if has("--hard") => Some(
            "git reset --hard discards uncommitted work; use `git stash` or commit first"
                .to_string(),
        ),
        "clean"
            if rest
                .iter()
                .any(|word| word.starts_with('-') && word.contains('f')) =>
        {
            Some(
                "git clean -f deletes untracked files; inspect with `git clean -nd` first"
                    .to_string(),
            )
        }
        "push" if has("--force") || has("-f") || joined.contains("--force-with-lease") => {
            Some("force-pushing rewrites shared history; push a new commit instead".to_string())
        }
        "branch" if has("-D") => Some(
            "git branch -D deletes a branch without checking whether it was merged".to_string(),
        ),
        "filter-branch" | "filter-repo" => {
            Some("history rewriting is not an office task".to_string())
        }
        "reflog" if has("expire") => {
            Some("expiring the reflog removes the recovery path for lost commits".to_string())
        }
        "gc" if joined.contains("--prune=now") => {
            Some("git gc --prune=now removes unreachable objects immediately".to_string())
        }
        "checkout" | "restore" if rest.iter().any(|word| word == ".") && has("--") => {
            Some("restoring `.` discards every uncommitted change in the tree".to_string())
        }
        _ => None,
    }
}

fn check_disk_and_power(segment: &[String]) -> Option<String> {
    let program = basename(segment.first()?);

    if program.starts_with("mkfs") {
        return Some("formatting a filesystem destroys its contents".to_string());
    }
    match program.as_str() {
        "fdisk" | "sfdisk" | "cfdisk" | "parted" | "gdisk" | "wipefs" | "blkdiscard"
        | "shutdown" | "reboot" | "poweroff" | "halt" => {
            return Some(format!(
                "'{}' changes or powers off the host machine",
                program
            ));
        }
        "dd" => {
            let joined = segment.join(" ");
            if joined.contains("of=/dev/") || joined.contains("of=/dev") {
                return Some("dd writing to a device destroys the disk".to_string());
            }
        }
        "systemctl" => {
            if segment.iter().any(|word| {
                matches!(
                    word.as_str(),
                    "poweroff" | "reboot" | "halt" | "suspend" | "hibernate"
                )
            }) {
                return Some("systemctl power/reboot commands stop the host".to_string());
            }
        }
        "init" => {
            if matches!(segment.get(1).map(String::as_str), Some("0" | "6")) {
                return Some("init 0/6 powers off or reboots the host".to_string());
            }
        }
        _ => {}
    }
    None
}

fn docker_command_args(segment: &[String]) -> Option<&[String]> {
    let docker_at = segment.iter().position(|word| basename(word) == "docker")?;
    let mut index = docker_at + 1;
    while index < segment.len() && segment[index].starts_with('-') {
        if matches!(
            segment[index].as_str(),
            "--config"
                | "-c"
                | "--context"
                | "-H"
                | "--host"
                | "-l"
                | "--log-level"
                | "--tlscacert"
                | "--tlscert"
                | "--tlskey"
        ) {
            index += 2;
        } else {
            index += 1;
        }
    }
    segment.get(index..)
}

fn check_docker(segment: &[String], roots: &[PathBuf]) -> Option<String> {
    // Only the docker CLI, not every command that mentions a container.
    let args = docker_command_args(segment)?;
    let sub = args.first().map(String::as_str)?;
    if !matches!(sub, "run" | "create" | "exec" | "start") {
        return None;
    }
    let joined = args.join(" ");
    if args.iter().any(|word| word == "--privileged") || joined.contains("--privileged") {
        return Some("privileged containers can escape to the host".to_string());
    }
    if args.iter().any(|word| {
        word.starts_with("--cap-add")
            || word.starts_with("--pid=host")
            || word.starts_with("--ipc=host")
            || word.starts_with("--userns=host")
            || word.starts_with("--network=host")
            || word.starts_with("--device")
    }) || args.windows(2).any(|pair| {
        matches!(
            pair[0].as_str(),
            "--pid" | "--ipc" | "--userns" | "--network"
        ) && pair[1] == "host"
    }) {
        return Some(
            "host namespaces, devices, and extra capabilities are not allowed".to_string(),
        );
    }
    // Bind mounts. A workspace folder may be mounted; anything else on the
    // host is a way to reach the machine through the container.
    for (index, word) in args.iter().enumerate() {
        let mount = if word == "-v" || word == "--volume" || word == "--mount" {
            args.get(index + 1).map(String::as_str).unwrap_or("")
        } else if let Some(rest) = word.strip_prefix("-v") {
            rest
        } else if let Some(rest) = word.strip_prefix("--volume=") {
            rest
        } else if let Some(rest) = word.strip_prefix("--mount=") {
            rest
        } else {
            continue;
        };
        let source = if mount.contains("source=") {
            mount
                .split(',')
                .find_map(|part| part.trim().strip_prefix("source="))
                .unwrap_or(mount)
        } else {
            mount.split(':').next().unwrap_or(mount)
        }
        .trim();
        if source.is_empty() || !source.starts_with('/') {
            // A named volume or relative path is not a host bind mount.
            continue;
        }
        let source_path = PathBuf::from(source);
        if source == "/"
            || source == "/dev"
            || source == "/proc"
            || source == "/sys"
            || source.contains("docker.sock")
            || (!roots.is_empty() && !inside_any(&source_path, roots))
        {
            return Some(format!(
                "mounting '{}' exposes a host path outside the workspace to the container",
                source
            ));
        }
    }
    None
}

fn is_delete_command(segment: &[String]) -> bool {
    let program = basename(&segment[0]);
    if matches!(program.as_str(), "rm" | "rmdir" | "unlink" | "shred") {
        return true;
    }
    // `busybox rm` and similar wrappers.
    segment
        .iter()
        .skip(1)
        .take(2)
        .any(|word| basename(word) == "rm")
}

fn check_delete_targets(
    segment: &[String],
    roots: &[PathBuf],
    cwd: Option<&Path>,
) -> Option<String> {
    let recursive = segment.iter().any(|word| {
        word == "-r"
            || word == "-R"
            || word == "--recursive"
            || (word.starts_with('-') && !word.starts_with("--") && word.contains('r'))
    });
    let targets: Vec<&String> = segment
        .iter()
        .skip(1)
        .filter(|word| !word.starts_with('-'))
        .collect();
    if targets.is_empty() && recursive {
        return Some("a recursive delete with no explicit target is refused".to_string());
    }
    for target in targets {
        if let Some(reason) = defend_target(target, roots, cwd, "delete") {
            return Some(reason);
        }
    }
    None
}

/// The common target policy for deletes and `find -delete`.
fn defend_target(raw: &str, roots: &[PathBuf], cwd: Option<&Path>, verb: &str) -> Option<String> {
    // A target the shell will rewrite after this check is not a target we can
    // vouch for. Command substitution and untrusted variables can turn a
    // harmless-looking relative path into `/`. `$HOME` / `${HOME}` are the one
    // pair we expand ourselves below.
    if raw.contains("$(") || raw.contains('`') {
        return Some(format!(
            "refusing to {} '{}': command substitution in a delete target is not verifiable",
            verb, raw
        ));
    }
    if raw.trim_start().starts_with('~') && raw.trim() != "~" && !raw.trim().starts_with("~/") {
        return Some(format!(
            "refusing to {} '{}': named home expansion is outside the workspace",
            verb, raw
        ));
    }
    let expanded = expand_path(raw);
    if expanded.to_string_lossy().contains('$') {
        return Some(format!(
            "refusing to {} '{}': an unexpanded shell variable can change the target after this check",
            verb, raw
        ));
    }
    let target_text = expanded.to_string_lossy().to_string();

    // Shell globs are judged by their parent path: `rm -rf *` at the office
    // root is the same as deleting the office, while `rm -rf build/*` is fine.
    if raw.contains('*') || raw.contains('?') || raw.contains('[') {
        let parent = expanded.parent().map(Path::to_path_buf).unwrap_or_default();
        let base = cwd
            .filter(|path| inside_any(path, roots))
            .or_else(|| roots.first().map(PathBuf::as_path))
            .unwrap_or(Path::new("."));
        let parent = if parent.as_os_str().is_empty() {
            base.to_path_buf()
        } else if parent.is_absolute() {
            parent
        } else {
            lexical_join(base, &parent)
        };
        if roots.is_empty() {
            if parent == Path::new("/") || parent == Path::new(".") {
                return Some(format!(
                    "refusing to {} a top-level wildcard ('{}')",
                    verb, raw
                ));
            }
            return None;
        }
        if !inside_any(&parent, roots) || is_root(&parent, roots) {
            return Some(format!(
                "refusing to {} '{}': a wildcard at the workspace root can remove the office itself",
                verb, raw
            ));
        }
        return None;
    }

    // `.` / `..` are the current and parent directory, never a file to erase.
    if matches!(target_text.as_str(), "." | "..") {
        return Some(format!(
            "refusing to {} '{}' recursively",
            verb, target_text
        ));
    }

    // `.git` is the repository's history; it is never a disposable build
    // directory, even inside the workspace.
    if expanded
        .components()
        .any(|component| matches!(component, Component::Normal(name) if name == ".git"))
    {
        return Some("refusing to delete a .git directory (repository history)".to_string());
    }

    // RAVENBOT's own database, account registry, keys and config are not
    // project files. An agent may work in the repository root, so name-based
    // protection is the only thing between a plausible-looking `rm ravenbot.db`
    // and the live workspace.
    if let Some(reason) = protected_path_reason(&expanded, roots) {
        return Some(reason);
    }

    if roots.is_empty() {
        if is_absolute_system_path(&expanded) {
            return Some(format!(
                "refusing to {} '{}': it is outside any workspace",
                verb, raw
            ));
        }
        return None;
    }

    let base = cwd
        .filter(|path| inside_any(path, roots))
        .or_else(|| roots.first().map(PathBuf::as_path))
        .unwrap_or(Path::new("."));
    let resolved = if expanded.is_absolute() {
        expanded
    } else {
        lexical_join(base, &expanded)
    };
    // Resolve relative targets against the office before canonicalizing. Using
    // the raw relative path here checks the agent process's cwd instead of the
    // workspace and can reject a legitimate `rm -rf src`.
    if let Some(real) = canonicalize_existing(&resolved) {
        if !inside_any(&real, roots) {
            return Some(format!(
                "refusing to {} '{}': it resolves to '{}', outside the workspace",
                verb,
                raw,
                real.display()
            ));
        }
    }
    if !inside_any(&resolved, roots) {
        return Some(format!(
            "refusing to {} '{}': every delete must stay inside {}",
            verb,
            raw,
            roots_display(roots)
        ));
    }
    if let Some(reason) = protected_path_reason(&resolved, roots) {
        return Some(reason);
    }
    if is_root(&resolved, roots) {
        return Some(format!(
            "refusing to {} the workspace root '{}'; delete a subfolder instead",
            verb,
            resolved.display()
        ));
    }
    None
}

// ── hard safety for database and app state ────────────────────────────────

/// SQLite/Postgres/MySQL/Redis/Mongo commands that erase shared state.
///
/// The database tools are read-only, but `shell_exec` can invoke a client
/// directly or through `sh -c`. A destructive statement is refused here rather
/// than being presented as an approval card; there is no human to answer an
/// unattended run, and a mis-clicked "Allow" is worse than a clear refusal.
fn database_sql_text(segment: &[String]) -> String {
    let Some(program) = segment.first().map(|word| basename(word)) else {
        return String::new();
    };
    let joined = segment.join(" ");
    if matches!(
        program.as_str(),
        "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh"
    ) {
        return segment
            .windows(2)
            .find_map(|pair| (pair[0] == "-c").then_some(pair[1].as_str()))
            .unwrap_or(joined.as_str())
            .to_string();
    }

    // Inspect the complete argv rather than guessing one `-c`/`-e` value.
    // SQLite `-cmd`, MySQL `--init-command`, repeated query flags and
    // positional SQL all execute. Extra connection arguments are harmless to
    // over-classify; missing an executing option is not.
    joined
}

fn database_sql_payloads(segment: &[String]) -> Vec<String> {
    let Some(first) = segment.first() else {
        return Vec::new();
    };
    let program = basename(first);
    let sql_client = matches!(
        program.as_str(),
        "sqlite3" | "psql" | "mysql" | "mariadb" | "cqlsh" | "clickhouse-client" | "duckdb"
    );
    if !sql_client {
        return Vec::new();
    }
    let exact: &[&str] = match program.as_str() {
        "psql" => &["-c", "--command"],
        "mysql" | "mariadb" => &["-e", "--execute", "--init-command"],
        "sqlite3" | "duckdb" => &["-cmd", "--cmd", "-c", "--command"],
        "cqlsh" => &["-e", "--execute"],
        "clickhouse-client" => &["-q", "--query"],
        _ => &[],
    };
    let long_prefixes: &[&str] = match program.as_str() {
        "psql" => &["--command="],
        "mysql" | "mariadb" => &["--execute=", "--init-command="],
        "sqlite3" | "duckdb" => &["--cmd=", "--command="],
        "cqlsh" => &["--execute="],
        "clickhouse-client" => &["--query="],
        _ => &[],
    };
    let short_flag = match program.as_str() {
        "psql" => Some("-c"),
        "mysql" | "mariadb" => Some("-e"),
        "sqlite3" | "duckdb" => Some("-c"),
        "cqlsh" => Some("-e"),
        "clickhouse-client" => Some("-q"),
        _ => None,
    };

    let mut payloads = Vec::new();
    let mut positional = Vec::new();
    let mut index = 1;
    while index < segment.len() {
        let word = &segment[index];
        if exact.contains(&word.as_str()) {
            if let Some(value) = segment.get(index + 1) {
                payloads.push(value.clone());
            }
            index += 2;
            continue;
        }
        if let Some(value) = long_prefixes
            .iter()
            .find_map(|prefix| word.strip_prefix(prefix))
        {
            payloads.push(value.to_string());
            index += 1;
            continue;
        }
        if let Some(flag) = short_flag {
            if let Some(value) = word.strip_prefix(flag).filter(|value| !value.is_empty()) {
                payloads.push(value.to_string());
                index += 1;
                continue;
            }
        }
        if word.starts_with('-') {
            index += 1;
        } else {
            positional.push(word.clone());
            index += 1;
        }
    }

    if matches!(program.as_str(), "sqlite3" | "duckdb") {
        if positional.len() < 2 {
            return vec![String::new()];
        }
        payloads.push(positional.last().cloned().unwrap_or_default());
    }
    if payloads.is_empty() {
        vec![String::new()]
    } else {
        payloads
    }
}

fn check_database_command(segment: &[String]) -> Option<String> {
    let program = basename(segment.first()?);
    let database_client = matches!(
        program.as_str(),
        "sqlite3"
            | "psql"
            | "mysql"
            | "mariadb"
            | "mongosh"
            | "mongo"
            | "redis-cli"
            | "cqlsh"
            | "clickhouse-client"
            | "duckdb"
    );
    let shell = matches!(
        program.as_str(),
        "sh" | "bash" | "zsh" | "fish" | "python" | "python3" | "node" | "ruby" | "perl"
    );
    if !database_client && !shell {
        return None;
    }
    let payloads = database_sql_payloads(segment);
    if payloads.is_empty() {
        return destructive_sql_reason(&database_sql_text(segment));
    }
    payloads
        .iter()
        .find_map(|payload| destructive_sql_reason_strict(payload))
}

#[derive(Clone, Copy)]
enum SqlDashComments {
    Always,
    RequireWhitespace,
}

#[derive(Clone, Copy)]
struct SqlCommentMode {
    hash_comments: bool,
    dash_comments: SqlDashComments,
    backslash_escapes: bool,
    nested_block_comments: bool,
    dollar_quotes: bool,
    executable_block_comments: bool,
}

const SQL_COMMENT_MODES: &[SqlCommentMode] = &[
    // PostgreSQL: `#` is an operator, `--` always comments, standard strings
    // do not use backslash escapes, block comments and dollar quotes nest.
    SqlCommentMode {
        hash_comments: false,
        dash_comments: SqlDashComments::Always,
        backslash_escapes: false,
        nested_block_comments: true,
        dollar_quotes: true,
        executable_block_comments: false,
    },
    // MySQL/MariaDB: `#` comments, `--` needs whitespace, backslash escapes,
    // block comments do not nest, and /*! ... */ bodies execute.
    SqlCommentMode {
        hash_comments: true,
        dash_comments: SqlDashComments::RequireWhitespace,
        backslash_escapes: true,
        nested_block_comments: false,
        dollar_quotes: false,
        executable_block_comments: true,
    },
    // SQLite and conservative ANSI-style clients.
    SqlCommentMode {
        hash_comments: false,
        dash_comments: SqlDashComments::Always,
        backslash_escapes: false,
        nested_block_comments: false,
        dollar_quotes: false,
        executable_block_comments: false,
    },
];

fn dollar_quote_literal_end(sql: &str, index: usize) -> Option<usize> {
    let mut end = index + 1;
    let valid_tag = sql[end..]
        .chars()
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_');
    if !valid_tag {
        return None;
    }
    while end < sql.len() {
        let next = sql[end..].chars().next().unwrap_or('$');
        if next == '$' {
            break;
        }
        if !(next.is_alphanumeric() || next == '_') {
            return None;
        }
        end += next.len_utf8();
    }
    if end >= sql.len() {
        return None;
    }
    let delimiter = &sql[index..=end];
    sql[end + 1..]
        .find(delimiter)
        .map(|close| end + 1 + close + delimiter.len())
}

/// SQL dialects disagree about `#`, `--`, nested comments and backslash
/// escapes. Unknown query tools are checked under every mode; a statement is
/// unsafe if any dialect that could execute it exposes a mutation.
fn strip_sql_comments(sql: &str, mode: SqlCommentMode) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut depth = 0usize;
    let mut quote = None;
    let mut index = 0;
    while index < sql.len() {
        let ch = sql[index..].chars().next().unwrap_or(' ');
        if let Some(active) = quote {
            out.push(ch);
            index += ch.len_utf8();
            if mode.backslash_escapes && ch == '\\' {
                if let Some(next) = sql[index..].chars().next() {
                    out.push(next);
                    index += next.len_utf8();
                }
            } else if ch == active {
                if sql[index..].starts_with(active) {
                    out.push(active);
                    index += active.len_utf8();
                } else {
                    quote = None;
                }
            }
            continue;
        }
        if depth > 0 {
            if mode.nested_block_comments && sql[index..].starts_with("/*") {
                depth += 1;
                out.push(' ');
                index += 2;
            } else if sql[index..].starts_with("*/") {
                depth -= 1;
                out.push(' ');
                index += 2;
            } else {
                index += ch.len_utf8();
            }
            continue;
        }
        let dash_comment = sql[index..].starts_with("--")
            && match mode.dash_comments {
                SqlDashComments::Always => true,
                SqlDashComments::RequireWhitespace => sql[index + 2..]
                    .chars()
                    .next()
                    .is_none_or(|next| next.is_whitespace() || next.is_control()),
            };
        if dash_comment || (mode.hash_comments && ch == '#') {
            index += if dash_comment { 2 } else { ch.len_utf8() };
            while index < sql.len() {
                let next = sql[index..].chars().next().unwrap_or('\n');
                index += next.len_utf8();
                if next == '\n' {
                    out.push('\n');
                    break;
                }
            }
            continue;
        }
        if sql[index..].starts_with("/*") {
            let executable = mode.executable_block_comments
                && (sql[index + 2..].starts_with('!') || sql[index + 2..].starts_with("M!"));
            if executable {
                // MySQL/MariaDB execute the body of /*! ... */ and
                // /*M! ... */. Strip only the opener so its SQL is classified.
                let opener = if sql[index + 2..].starts_with("M!") {
                    4
                } else {
                    3
                };
                out.push(' ');
                index += opener;
                continue;
            }
            depth += 1;
            out.push(' ');
            index += 2;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            out.push(ch);
            index += ch.len_utf8();
            continue;
        }
        if mode.dollar_quotes && ch == '$' {
            if let Some(literal_end) = dollar_quote_literal_end(sql, index) {
                out.push_str(&sql[index..literal_end]);
                index = literal_end;
                continue;
            }
        }
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

/// Replace literal bodies while preserving statement separators outside them.
/// This prevents a semicolon or SQL keyword inside `'...'`, `"..."` or a
/// PostgreSQL dollar quote from being mistaken for another statement.
fn mask_sql_literals(sql: &str, mode: SqlCommentMode) -> String {
    mask_sql_literals_with_identifiers(sql, mode, false)
}

fn mask_sql_literals_with_identifiers(
    sql: &str,
    mode: SqlCommentMode,
    preserve_double_quotes: bool,
) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < sql.len() {
        let ch = sql[index..].chars().next().unwrap_or(' ');
        if let Some(active) = quote {
            out.push(' ');
            index += ch.len_utf8();
            if mode.backslash_escapes && ch == '\\' {
                if let Some(next) = sql[index..].chars().next() {
                    out.push(' ');
                    index += next.len_utf8();
                }
            } else if ch == active {
                if sql[index..].starts_with(active) {
                    out.push(' ');
                    index += active.len_utf8();
                } else {
                    quote = None;
                }
            }
            continue;
        }
        if preserve_double_quotes && ch == '"' {
            out.push('"');
            index += ch.len_utf8();
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            out.push(' ');
            index += ch.len_utf8();
            continue;
        }
        if mode.dollar_quotes && ch == '$' {
            if let Some(end) = dollar_quote_literal_end(sql, index) {
                out.push(' ');
                index = end;
                continue;
            }
        }
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn destructive_sql_reason_inner(sql: &str, mode: SqlCommentMode) -> Option<String> {
    let cleaned = strip_sql_comments(sql, mode);
    let masked = mask_sql_literals(&cleaned, mode);
    let normalized = masked.split_whitespace().collect::<Vec<_>>().join(" ");
    let joined = normalized.to_ascii_lowercase();
    for phrase in [
        "drop database",
        "drop schema",
        "drop table",
        "truncate table",
        "truncate ",
        "flushall",
        "flushdb",
        "dropdatabase",
        "alter system",
    ] {
        if joined.contains(phrase) {
            return Some(format!(
                "destructive database operation '{}' would erase shared data",
                phrase.trim()
            ));
        }
    }
    if joined.contains("delete from") && !joined.contains(" where ") {
        return Some(
            "DELETE without a WHERE clause would erase an entire table; add a predicate"
                .to_string(),
        );
    }
    for phrase in [
        "update ",
        "insert into",
        "replace into",
        "merge ",
        "delete from",
        "alter table",
        "create table",
        "create index",
        "drop index",
        "grant ",
        "revoke ",
    ] {
        if joined.contains(phrase) {
            return Some(format!(
                "mutating database operation '{}' can change shared state",
                phrase.trim()
            ));
        }
    }
    None
}

fn destructive_sql_reason(sql: &str) -> Option<String> {
    SQL_COMMENT_MODES
        .iter()
        .copied()
        .find_map(|mode| destructive_sql_reason_inner(sql, mode))
}

fn non_readonly_sql_reason(sql: &str) -> Option<String> {
    for mode in SQL_COMMENT_MODES.iter().copied() {
        let cleaned = strip_sql_comments(sql, mode);
        let masked = mask_sql_literals(&cleaned, mode);
        for statement in masked.split(';') {
            let normalized = statement
                .trim_start_matches(|ch: char| ch.is_whitespace() || ch == '(')
                .to_ascii_lowercase();
            let Some(keyword) = normalized.split_whitespace().next() else {
                continue;
            };
            let read_only = match keyword {
                "select" | "show" | "describe" | "desc" | "values" | "table" | "with" => true,
                "explain" => !normalized
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|word| word.eq_ignore_ascii_case("analyze")),
                // Only known observational SQLite pragmas are autonomous.
                // Checkpoint/optimize/vacuum and assignment forms mutate state.
                "pragma" => {
                    let argument = normalized.split_whitespace().nth(1).unwrap_or_default();
                    let has_parenthesized_value = argument.contains('(')
                        || normalized
                            .split_whitespace()
                            .nth(2)
                            .is_some_and(|word| word.starts_with('('));
                    let pragma = argument
                        .split(['(', '='])
                        .next()
                        .unwrap_or_default()
                        .rsplit('.')
                        .next()
                        .unwrap_or_default();
                    let structural_read = matches!(
                        pragma,
                        "table_info"
                            | "table_xinfo"
                            | "index_list"
                            | "index_info"
                            | "index_xinfo"
                            | "foreign_key_list"
                            | "integrity_check"
                            | "quick_check"
                            | "foreign_key_check"
                    );
                    let scalar_read = matches!(
                        pragma,
                        "table_list"
                            | "database_list"
                            | "collation_list"
                            | "compile_options"
                            | "module_list"
                            | "pragma_list"
                            | "function_list"
                            | "page_count"
                            | "page_size"
                            | "freelist_count"
                            | "schema_version"
                            | "data_version"
                            | "locked"
                            | "encoding"
                            | "journal_mode"
                            | "synchronous"
                            | "foreign_keys"
                            | "user_version"
                            | "application_id"
                            | "cache_size"
                            | "temp_store"
                            | "query_only"
                            | "trusted_schema"
                            | "recursive_triggers"
                            | "secure_delete"
                            | "mmap_size"
                            | "auto_vacuum"
                            | "busy_timeout"
                            | "threads"
                            | "fullfsync"
                            | "checkpoint_fullfsync"
                            | "legacy_file_format"
                            | "reverse_unordered_selects"
                    );
                    !normalized.contains('=')
                        && if has_parenthesized_value {
                            structural_read
                        } else {
                            structural_read || scalar_read
                        }
                }
                _ => false,
            };
            if !read_only {
                return Some(format!(
                    "SQL statement '{keyword}' is not a recognized read-only operation"
                ));
            }
        }
    }
    None
}

fn sql_side_effect_reason(sql: &str) -> Option<String> {
    for mode in SQL_COMMENT_MODES.iter().copied() {
        let cleaned = strip_sql_comments(sql, mode);
        let masked = mask_sql_literals_with_identifiers(&cleaned, mode, true);
        let normalized = masked.split_whitespace().collect::<Vec<_>>().join(" ");
        // PostgreSQL double quotes delimit identifiers. Removing only those
        // delimiters exposes `"pg_terminate_backend"(...)` to the marker scan
        // while single-quoted values remain masked.
        let joined = normalized
            .to_ascii_lowercase()
            .replace('"', "")
            .replace(" (", "(");
        for marker in [
            "pg_terminate_backend(",
            "pg_cancel_backend(",
            "pg_reload_conf(",
            "pg_rotate_logfile(",
            "pg_create_restore_point(",
            "pg_switch_wal(",
            "pg_promote(",
            "pg_notify(",
            "pg_logical_emit_message(",
            "pg_write_file(",
            "pg_read_file(",
            "pg_read_binary_file(",
            "pg_file_write(",
            "pg_file_rename(",
            "pg_file_unlink(",
            "pg_stat_file(",
            "pg_ls_",
            "pg_advisory_lock(",
            "pg_try_advisory_lock(",
            "pg_advisory_unlock(",
            "pg_advisory_unlock_all(",
            "nextval(",
            "setval(",
            "lo_import(",
            "lo_export(",
            "lo_open(",
            "lo_write(",
            "lo_unlink(",
            "dblink_connect(",
            "dblink_exec(",
            "dblink_open(",
            "dblink_send_query(",
            "load_file(",
            "load_extension(",
            "get_lock(",
            "release_lock(",
            "writefile(",
            "readfile(",
            "fts3_tokenizer(",
            " into outfile",
            " into dumpfile",
            " for update",
            " for share",
        ] {
            if joined.contains(marker) {
                return Some(format!(
                    "SQL contains side-effecting operation '{}' and is not read-only",
                    marker.trim()
                ));
            }
        }
    }
    None
}

fn destructive_sql_reason_strict(sql: &str) -> Option<String> {
    if sql.trim().is_empty() {
        return Some("database client invocation has no classifiable SQL payload".to_string());
    }
    destructive_sql_reason(sql)
        .or_else(|| non_readonly_sql_reason(sql))
        .or_else(|| sql_side_effect_reason(sql))
}

/// Refuse writes and redirections aimed at RAVENBOT's own state files.
///
/// `rm` is not the only way to destroy a database: `echo > ravenbot.db`,
/// `cp template ravenbot.db`, `truncate -s 0`, and `sqlite3 ravenbot.db` all
/// corrupt or rewrite it. The workspace can legitimately be the RAVENBOT tree,
/// so these names are checked on every write-shaped command.
fn check_protected_write(
    segment: &[String],
    roots: &[PathBuf],
    cwd: Option<&Path>,
) -> Option<String> {
    let program = basename(segment.first()?);
    let mut targets: Vec<String> = Vec::new();
    if matches!(
        program.as_str(),
        "cp" | "mv"
            | "install"
            | "ln"
            | "tee"
            | "truncate"
            | "touch"
            | "sqlite3"
            | "psql"
            | "mysql"
            | "mariadb"
            | "mongosh"
            | "mongo"
            | "redis-cli"
            | "cqlsh"
            | "clickhouse-client"
            | "duckdb"
    ) {
        for (index, word) in segment.iter().enumerate().skip(1) {
            if matches!(word.as_str(), "-t" | "--target-directory") {
                if let Some(target) = segment.get(index + 1) {
                    targets.push(target.clone());
                }
            } else if let Some(target) = word
                .strip_prefix("--target-directory=")
                .or_else(|| word.strip_prefix("-t").filter(|_| word.len() > 2))
            {
                targets.push(target.to_string());
            } else if !word.starts_with('-') {
                targets.push(word.clone());
            }
        }
    }
    if program == "dd" {
        for word in segment.iter() {
            if let Some(target) = word.strip_prefix("of=") {
                targets.push(target.to_string());
            }
        }
    }
    let mut index = 0;
    while index < segment.len() {
        let word = &segment[index];
        if word.ends_with('>') {
            if let Some(next) = segment.get(index + 1) {
                targets.push(next.clone());
            }
        } else if let Some(rest) = word.strip_prefix(">>") {
            if !rest.is_empty() {
                targets.push(rest.to_string());
            }
        } else if let Some(position) = word.find('>') {
            let rest = word[position + 1..].trim_start_matches('>');
            if !rest.is_empty() {
                targets.push(rest.to_string());
            }
        }
        index += 1;
    }

    let base = cwd
        .filter(|path| inside_any(path, roots))
        .or_else(|| roots.first().map(PathBuf::as_path))
        .unwrap_or(Path::new("."));
    for raw in targets {
        let expanded = expand_path(&raw);
        if expanded.to_string_lossy().contains('$') {
            return Some(format!(
                "refusing to mutate '{}': an unexpanded shell variable can change the target",
                raw
            ));
        }
        let resolved = if expanded.is_absolute() {
            expanded
        } else {
            lexical_join(base, &expanded)
        };
        if let Some(reason) = protected_path_reason(&resolved, roots) {
            return Some(reason);
        }
        if program == "mv" && (raw == "*" || raw == "." || is_root(&resolved, roots)) {
            return Some(
                "moving the workspace root or all of its contents would remove the office"
                    .to_string(),
            );
        }
    }
    None
}

/// Files that belong to RAVENBOT itself, not to the project.
///
/// File writes are workspace-confined, but the owner's workspace is the
/// RAVENBOT tree: a write to `ravenbot.db` or a delete of `accounts/` is
/// otherwise perfectly "inside the office". These names are protected wherever
/// they appear; state directories are protected at their workspace root.
pub fn protected_path_reason(path: &Path, roots: &[PathBuf]) -> Option<String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    if matches!(
        name.as_str(),
        "ravenbot.db"
            | "ravenbot.db-wal"
            | "ravenbot.db-shm"
            | "accounts.sqlite"
            | "accounts.sqlite-wal"
            | "accounts.sqlite-shm"
            | "fleet.lock"
            | "last-session.json"
    ) {
        return Some(format!(
            "'{}' is RAVENBOT's own database or session state; agents cannot delete or overwrite it",
            path.display()
        ));
    }
    for root in roots {
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let Some(Component::Normal(first)) = relative.components().next() else {
            continue;
        };
        let first = first.to_string_lossy();
        if matches!(
            first.as_ref(),
            "accounts" | "keys" | "browser-profiles" | "config" | "vault" | ".ravenbot"
        ) {
            return Some(format!(
                "'{}' is RAVENBOT account/key/configuration state, not a project file",
                path.display()
            ));
        }
    }
    None
}

fn protected_tool_path_reason(
    tool_name: &str,
    arguments: &serde_json::Value,
    roots: &[PathBuf],
) -> Option<String> {
    for raw in tool_mutation_paths(tool_name, arguments) {
        let path = Path::new(&raw);
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            roots
                .first()
                .map(|root| root.join(path))
                .unwrap_or_else(|| path.to_path_buf())
        };
        if let Some(reason) = protected_path_reason(&resolved, roots) {
            return Some(reason);
        }
    }
    None
}

fn tool_mutation_paths(tool_name: &str, arguments: &serde_json::Value) -> Vec<String> {
    let mut paths = Vec::new();
    let keys: &[&str] = match tool_name {
        "file_write" | "file_edit" | "code_edit" | "note_manager" => &["path"],
        "env_manager" => &["file", "source", "target"],
        "make_document" => &["path", "output", "output_path"],
        "make_slides" => &["folder", "path", "output", "output_path"],
        "db_query" => &["path"],
        _ => &[],
    };
    for key in keys {
        if let Some(path) = arguments.get(*key).and_then(|value| value.as_str()) {
            paths.push(path.to_string());
        }
    }
    if matches!(tool_name, "file_edit" | "code_edit") {
        if let Some(edits) = arguments.get("edits").and_then(|value| value.as_array()) {
            paths.extend(
                edits
                    .iter()
                    .filter_map(|edit| edit.get("path").and_then(|value| value.as_str()))
                    .map(str::to_string),
            );
        }
        if let Some(patch) = arguments.get("patch").and_then(|value| value.as_str()) {
            for line in patch.lines().map(str::trim) {
                for prefix in [
                    "*** Delete File:",
                    "*** Add File:",
                    "*** Update File:",
                    "*** Move to:",
                ] {
                    if let Some(path) = line.strip_prefix(prefix) {
                        paths.push(path.trim().to_string());
                    }
                }
                for prefix in ["--- ", "+++ "] {
                    if let Some(path) = line.strip_prefix(prefix) {
                        let path = path
                            .strip_prefix("a/")
                            .or_else(|| path.strip_prefix("b/"))
                            .unwrap_or(path)
                            .split('\t')
                            .next()
                            .unwrap_or(path);
                        if path != "/dev/null" {
                            paths.push(path.to_string());
                        }
                    }
                }
            }
        }
    }
    paths
}

fn patch_deletes_file(arguments: &serde_json::Value) -> bool {
    arguments
        .get("patch")
        .and_then(|value| value.as_str())
        .is_some_and(|patch| {
            patch.lines().any(|line| {
                line.trim_start().starts_with("*** Delete File:")
                    || line.trim_start().starts_with("+++ /dev/null")
            })
        })
}

/// Pre-approval safety check for the runtime's tool loop.
///
/// The skills enforce this too; checking before the approval ladder means a
/// destructive call is never shown as an Allow/Deny card even if a bot is
/// configured for `ask` or `auto`.
pub fn dangerous_tool_call_reason(
    tool_name: &str,
    arguments: &serde_json::Value,
    roots: &[PathBuf],
) -> Option<String> {
    match tool_name {
        "shell_exec" => arguments
            .get("command")
            .and_then(|value| value.as_str())
            .and_then(|command| dangerous_command_reason(command, roots)),
        "task_runner" => arguments
            .get("task")
            .or_else(|| arguments.get("command"))
            .and_then(|value| value.as_str())
            .and_then(|command| dangerous_command_reason(command, roots)),
        "file_write" | "file_edit" | "code_edit" | "note_manager" | "env_manager"
        | "make_document" | "make_slides" => {
            protected_tool_path_reason(tool_name, arguments, roots)
        }
        "db_query" => arguments
            .get("sql")
            .and_then(|value| value.as_str())
            .and_then(destructive_sql_reason_strict)
            .or_else(|| protected_tool_path_reason(tool_name, arguments, roots)),
        _ => None,
    }
}

// ── path helpers ──────────────────────────────────────────────────────────

fn basename(word: &str) -> String {
    Path::new(word)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| word.to_string())
}

fn expand_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed == "~" || trimmed.starts_with("~/") {
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home).join(trimmed.trim_start_matches("~/"));
            }
        }
    }
    for prefix in ["$HOME", "${HOME}"] {
        if trimmed == prefix || trimmed.starts_with(&format!("{prefix}/")) {
            if let Ok(home) = std::env::var("HOME") {
                if !home.trim().is_empty() {
                    return PathBuf::from(home)
                        .join(trimmed.trim_start_matches(prefix).trim_start_matches('/'));
                }
            }
        }
    }
    PathBuf::from(trimmed)
}

fn lexical_join(base: &Path, path: &Path) -> PathBuf {
    let joined = base.join(path);
    lexical_normalize(&joined)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => out.push(component),
            },
            other => out.push(other),
        }
    }
    if out.is_empty() {
        PathBuf::from(".")
    } else {
        out.iter().collect()
    }
}

fn canonicalize_existing(path: &Path) -> Option<PathBuf> {
    if let Ok(real) = std::fs::canonicalize(path) {
        return Some(real);
    }
    // For a path that does not exist yet, canonicalize the deepest existing
    // ancestor and append the rest. This catches a symlinked parent.
    let mut current = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&current) {
            let mut out = real;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return Some(out);
        }
        let name = current.file_name()?.to_os_string();
        tail.push(name);
        if !current.pop() {
            return None;
        }
    }
}

fn inside_any(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| {
        let root = canonicalize_existing(root).unwrap_or_else(|| lexical_normalize(root));
        let path = canonicalize_existing(path).unwrap_or_else(|| lexical_normalize(path));
        path.starts_with(&root)
    })
}

fn is_root(path: &Path, roots: &[PathBuf]) -> bool {
    let path = canonicalize_existing(path).unwrap_or_else(|| lexical_normalize(path));
    roots.iter().any(|root| {
        let root = canonicalize_existing(root).unwrap_or_else(|| lexical_normalize(root));
        path == root
    })
}

fn path_escapes(path: &Path) -> bool {
    let mut depth = 0i32;
    for component in path.components() {
        match component {
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            Component::Normal(_) => depth += 1,
            Component::RootDir | Component::Prefix(_) => return true,
            Component::CurDir => {}
        }
    }
    false
}

fn is_absolute_system_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let normalized = text.trim_end_matches('/');
    matches!(
        normalized,
        "/" | "/bin"
            | "/boot"
            | "/dev"
            | "/etc"
            | "/home"
            | "/lib"
            | "/lib64"
            | "/opt"
            | "/proc"
            | "/root"
            | "/run"
            | "/sbin"
            | "/srv"
            | "/sys"
            | "/tmp"
            | "/usr"
            | "/var"
    ) || normalized.starts_with("/etc/")
        || normalized.starts_with("/boot/")
        || normalized.starts_with("/dev/")
        || normalized.starts_with("/proc/")
        || normalized.starts_with("/sys/")
        || normalized.starts_with("/usr/")
        || normalized.starts_with("/var/")
        || normalized.starts_with("/home/")
        || normalized.starts_with("/root/")
}

fn is_whole_machine_target(raw: &str, roots: &[PathBuf]) -> bool {
    let expanded = expand_path(raw);
    let text = expanded.to_string_lossy();
    if matches!(text.as_ref(), "/" | "~" | "$HOME" | "${HOME}" | "/*") {
        return true;
    }
    if text.starts_with("/home/")
        || text.starts_with("/usr/")
        || text.starts_with("/etc/")
        || text.starts_with("/var/")
        || text.starts_with("/boot/")
        || text.starts_with("/proc/")
        || text.starts_with("/sys/")
        || text.starts_with("/dev/")
    {
        return true;
    }
    if text == ".." || text.starts_with("../") {
        return true;
    }
    if roots.is_empty() {
        return false;
    }
    // A scan rooted at an ancestor of the workspace reads everything around
    // it, including the workspace and its siblings.
    let base = roots
        .first()
        .map(PathBuf::as_path)
        .unwrap_or(Path::new("."));
    let resolved = if expanded.is_absolute() {
        expanded
    } else {
        lexical_join(base, &expanded)
    };
    roots
        .iter()
        .any(|root| canonicalize_or_normalize(root).starts_with(&resolved) && &resolved != root)
}

fn canonicalize_or_normalize(path: &Path) -> PathBuf {
    canonicalize_existing(path).unwrap_or_else(|| lexical_normalize(path))
}

fn roots_display(roots: &[PathBuf]) -> String {
    roots
        .iter()
        .map(|root| root.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn find_scan_target(segment: &[String]) -> Option<String> {
    // The first non-flag word after `find` is the start path. Flags that take
    // a value (`-name`, `-maxdepth`) mean the next word is not a path.
    let mut skip_next = false;
    for word in segment.iter().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if word.starts_with('-') {
            if matches!(
                word.as_str(),
                "-name"
                    | "-iname"
                    | "-path"
                    | "-ipath"
                    | "-maxdepth"
                    | "-mindepth"
                    | "-type"
                    | "-size"
                    | "-mtime"
                    | "-newer"
                    | "-user"
                    | "-group"
                    | "-perm"
                    | "-exec"
                    | "-execdir"
            ) {
                skip_next = true;
            }
            continue;
        }
        return Some(word.clone());
    }
    None
}

fn last_path_argument(segment: &[String]) -> Option<String> {
    let mut skip_next = false;
    let mut last = None;
    for word in segment.iter().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if word.starts_with('-') {
            if matches!(word.as_str(), "-e" | "--regexp" | "--include" | "--exclude") {
                skip_next = true;
            }
            continue;
        }
        last = Some(word.clone());
    }
    last.or_else(|| Some(".".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        std::env::temp_dir().join(format!("rb-safety-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn deleting_the_workspace_root_is_refused() {
        let root = root();
        std::fs::create_dir_all(root.join("build")).unwrap();
        let reason = dangerous_command_reason(
            &format!("rm -rf {}", root.display()),
            std::slice::from_ref(&root),
        )
        .expect("root delete must be refused");
        assert!(reason.contains("workspace root"), "{reason}");

        let allowed = dangerous_command_reason(
            &format!("rm -rf {}", root.join("build").display()),
            std::slice::from_ref(&root),
        );
        assert!(
            allowed.is_none(),
            "subfolder delete should be allowed: {allowed:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deleting_outside_the_workspace_is_refused() {
        let root = root();
        std::fs::create_dir_all(&root).unwrap();
        let outside = std::env::temp_dir().join(format!("rb-outside-{}", uuid::Uuid::new_v4()));
        let reason = dangerous_command_reason(
            &format!("rm -rf {}", outside.display()),
            std::slice::from_ref(&root),
        );
        assert!(reason.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn destructive_database_commands_are_refused() {
        let root = root();
        std::fs::create_dir_all(&root).unwrap();
        let roots = std::slice::from_ref(&root);
        for command in [
            "psql -c 'DROP DATABASE app'",
            "sqlite3 ravenbot.db 'DROP TABLE bots'",
            "mysql -e 'DELETE FROM users'",
            "redis-cli FLUSHALL",
            "sh -c 'psql -c \"DROP SCHEMA public\"'",
            "mongosh --eval 'db.dropDatabase()'",
            "sh -c 'rm -rf /'",
            "bash -lc 'rm -rf /'",
            "python3 -c \"import os; os.remove('ravenbot.db')\"",
            "node -e \"require('fs').rmSync('/etc', {recursive:true})\"",
        ] {
            assert!(
                dangerous_command_reason(command, roots).is_some(),
                "expected a refusal for {command}"
            );
        }
        for command in [
            "psql -c 'SELECT 1'",
            "psql -c 'SELECT 1 # 1'",
            "psql -c \"SELECT 'a; DELETE FROM users'\"",
            "sqlite3 -cmd 'SELECT 1' app.db 'SELECT 2'",
            "sqlite3 app.db 'PRAGMA table_info(users)'",
            "sqlite3 app.db 'PRAGMA journal_mode'",
            "redis-cli GET key",
            "sh -c 'cargo test'",
            "python3 -c 'print(1)'",
        ] {
            assert!(
                dangerous_command_reason(command, roots).is_none(),
                "did not expect a refusal for {command}"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ravenbot_state_files_are_protected_from_writes_and_deletes() {
        let root = root();
        std::fs::create_dir_all(root.join("accounts")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let roots = vec![root.clone()];
        for protected in [
            "ravenbot.db",
            "ravenbot.db-wal",
            "accounts.sqlite",
            "fleet.lock",
            "last-session.json",
            "accounts",
            "keys",
            "config",
            "browser-profiles",
            "vault",
        ] {
            let path = root.join(protected);
            assert!(
                protected_path_reason(&path, &roots).is_some(),
                "{protected} must be protected"
            );
            assert!(
                dangerous_command_reason(
                    &format!("rm -rf {}", path.display()),
                    std::slice::from_ref(&root)
                )
                .is_some(),
                "deleting {protected} must be refused"
            );
        }
        assert!(protected_path_reason(&root.join("src/main.rs"), &roots).is_none());
        assert!(protected_path_reason(&root.join("notes/design.md"), &roots).is_none());
        assert!(protected_path_reason(&root.join(".ravenbot/known_hosts"), &roots).is_some());
        for command in [
            "echo x > ravenbot.db",
            "echo x >> accounts.sqlite",
            "cp template ravenbot.db",
            "truncate -s 0 ravenbot.db",
            "sqlite3 ravenbot.db 'SELECT 1'",
            "cargo test > ravenbot.db",
        ] {
            assert!(
                dangerous_command_reason(command, std::slice::from_ref(&root)).is_some(),
                "expected a protected-write refusal for {command}"
            );
        }
        assert!(
            dangerous_command_reason("echo x > build.log", std::slice::from_ref(&root)).is_none()
        );
        for command in ["mv . /tmp", "mv * /tmp"] {
            assert!(
                dangerous_command_reason(command, std::slice::from_ref(&root)).is_some(),
                "moving the office must be refused: {command}"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_calls_are_checked_before_the_approval_ladder() {
        let root = root();
        std::fs::create_dir_all(&root).unwrap();
        let roots = vec![root.clone()];
        assert!(dangerous_tool_call_reason(
            "shell_exec",
            &serde_json::json!({"command": "rm -rf /"}),
            &roots
        )
        .is_some());
        assert!(dangerous_tool_call_reason(
            "file_write",
            &serde_json::json!({"path": "ravenbot.db", "content": "x"}),
            &roots
        )
        .is_some());
        assert!(dangerous_tool_call_reason(
            "db_query",
            &serde_json::json!({"sql": "DROP TABLE bots"}),
            &roots
        )
        .is_some());
        assert!(dangerous_tool_call_reason(
            "shell_exec",
            &serde_json::json!({"command": "cargo test"}),
            &roots
        )
        .is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn shell_expansion_in_a_delete_target_is_refused() {
        let root = root();
        std::fs::create_dir_all(&root).unwrap();
        for command in [
            "rm -rf $(pwd)",
            "rm -rf `pwd`",
            "rm -rf $PWD",
            "rm -rf ~other/build",
        ] {
            assert!(
                dangerous_command_reason(command, std::slice::from_ref(&root)).is_some(),
                "{command} must be refused"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_relative_delete_after_cd_is_judged_from_the_new_directory() {
        let root = root();
        std::fs::create_dir_all(root.join("build/cache")).unwrap();
        let roots = std::slice::from_ref(&root);
        assert!(
            dangerous_command_reason("cd build && rm -rf *", roots).is_none(),
            "a wildcard inside build/ is a legitimate clean"
        );
        assert!(
            dangerous_command_reason("cd build && rm -rf ../..", roots).is_some(),
            "a relative climb out of the new directory must still be refused"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deleting_git_is_refused_even_inside_the_workspace() {
        let root = root();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let reason = dangerous_command_reason(
            &format!("rm -rf {}", root.join(".git").display()),
            std::slice::from_ref(&root),
        )
        .expect("deleting .git must be refused");
        assert!(reason.contains(".git"), "{reason}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_relative_cd_out_of_the_workspace_is_refused() {
        let root = root();
        std::fs::create_dir_all(&root).unwrap();
        assert!(dangerous_command_reason("cd ..", std::slice::from_ref(&root)).is_some());
        assert!(
            dangerous_command_reason("cd .. && rm -rf x", std::slice::from_ref(&root)).is_some()
        );
        assert!(dangerous_command_reason("cd build", std::slice::from_ref(&root)).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn destructive_git_and_disk_commands_are_refused() {
        let root = root();
        for command in [
            "git reset --hard",
            "git -c core.pager=cat reset --hard",
            "git clean -fdx",
            "git push --force origin main",
            "git branch -D feature",
            "git filter-branch --all",
            "mkfs.ext4 /dev/sda1",
            "shutdown -h now",
            "systemctl reboot",
            "docker run --privileged ubuntu",
            "docker run -v /:/host ubuntu",
        ] {
            assert!(
                dangerous_command_reason(command, std::slice::from_ref(&root)).is_some(),
                "{command} must be refused"
            );
        }
        assert!(dangerous_command_reason("git status", std::slice::from_ref(&root)).is_none());
        assert!(dangerous_command_reason("docker ps", std::slice::from_ref(&root)).is_none());
    }

    #[test]
    fn docker_host_mounts_outside_the_workspace_are_refused() {
        let root = root();
        std::fs::create_dir_all(root.join("build")).unwrap();
        let roots = std::slice::from_ref(&root);
        assert!(dangerous_command_reason("docker run -v /etc:/host ubuntu", roots).is_some());
        assert!(dangerous_command_reason(
            "docker run --mount=type=bind,source=/etc,target=/host ubuntu",
            roots
        )
        .is_some());
        assert!(dangerous_command_reason(
            &format!(
                "docker run -v {}:/work ubuntu",
                root.join("build").display()
            ),
            roots
        )
        .is_none());
        assert!(dangerous_command_reason("docker run --device=/dev/sda ubuntu", roots).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn whole_machine_scans_are_refused_but_workspace_scans_are_allowed() {
        let root = root();
        std::fs::create_dir_all(&root).unwrap();
        assert!(wasteful_scan_reason("find / -maxdepth 2", std::slice::from_ref(&root)).is_some());
        assert!(wasteful_scan_reason("grep -r foo /", std::slice::from_ref(&root)).is_some());
        assert!(wasteful_scan_reason("ls -R /", std::slice::from_ref(&root)).is_some());
        assert!(wasteful_scan_reason("find . -maxdepth 1", std::slice::from_ref(&root)).is_none());
        assert!(wasteful_scan_reason("grep -r foo src", std::slice::from_ref(&root)).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_symlink_that_points_outside_is_refused() {
        #[cfg(unix)]
        {
            let root = root();
            std::fs::create_dir_all(&root).unwrap();
            let outside =
                std::env::temp_dir().join(format!("rb-link-target-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&outside).unwrap();
            let link = root.join("escape");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            let reason = dangerous_command_reason(
                &format!("rm -rf {}", link.display()),
                std::slice::from_ref(&root),
            );
            assert!(reason.is_some(), "symlink escape must be refused");
            let _ = std::fs::remove_file(&link);
            let _ = std::fs::remove_dir_all(&outside);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn normal_office_work_does_not_need_a_critical_card() {
        let root = root();
        std::fs::create_dir_all(root.join("build")).unwrap();
        let roots = std::slice::from_ref(&root);
        for command in [
            "cargo test",
            "cargo build --release",
            "npm run build",
            "npm test",
            "git status",
            "git commit -m 'normal work'",
            "git -C repo status",
            "docker ps",
            "docker logs app",
            "systemctl --user status payload",
            "service payload status",
            "rm -rf build",
            "rm -rf target",
            "rm -rf node_modules",
            "cd build && rm -rf *",
            "python3 -c 'print(1)'",
            "echo $(date)",
            "A=1 cargo test",
            "env -i cargo test",
            "timeout 30 cargo test",
            "busybox echo ok",
            "nohup echo ok",
            "printf 'a b'",
            "for x in a b; do echo $x; done",
            "curl -q https://example.test/status",
        ] {
            let reason = critical_command_reason(command, roots);
            assert!(
                reason.is_none(),
                "normal office work must not prompt: {command}: {reason:?}"
            );
        }
        assert!(critical_tool_call_reason(
            "file_write",
            &serde_json::json!({"path": "src/main.rs", "content": "fn main() {}"}),
            roots
        )
        .is_none());
        assert!(critical_tool_call_reason(
            "http_request",
            &serde_json::json!({"method": "GET", "url": "https://example.test"}),
            roots
        )
        .is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scoped_destructive_and_external_work_is_critical() {
        let root = root();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let roots = std::slice::from_ref(&root);
        for command in [
            "rm -rf src",
            "rm README.md",
            "truncate -s 0 src/main.rs",
            "git reset --hard HEAD~1",
            "git clean -fdx",
            "git branch -D feature",
            "git push origin main",
            "git -C repo push origin main",
            "sh -c 'git push origin main'",
            "npm run deploy",
            "cargo publish",
            "make deploy",
            "terraform apply",
            "kubectl --context prod delete pod api",
            "helm upgrade api ./chart",
            "docker rm container",
            "docker build .",
            "docker run --rm alpine echo ok",
            "docker volume rm data",
            "docker stack deploy stack",
            "ssh host uptime",
            "ssh host 'rm -rf src'",
            "sh scripts/test.sh",
            "echo $(rm -rf src)",
            "printf 'a b'\nrm -rf src",
            "A=1 rm -rf src",
            "env -i -u FOO rm -rf src",
            "find src -exec rm -rf {} +",
            "for x in src; do rm -rf \"$x\"; done",
            "ssh -L 8080:localhost:80 host",
            "curl -X DELETE https://example.test/items/1",
            "curl --data '{\"x\":1}' https://example.test/items",
            "psql -c 'DROP DATABASE app'",
            "psql -c \"UPDATE users SET role='admin'\"",
            "sqlite3 app.db 'DELETE FROM users WHERE true'",
            "aws s3 rm s3://bucket --recursive",
            "curl --json '{\"x\":1}' https://example.test/items",
            "curl -d'{\"x\":1}' https://example.test/items",
            "curl -XPOST https://example.test/items",
            "curl -F x=1 https://example.test/items",
            "curl --form-string x=1 https://example.test/items",
            "curl --data-urlencode x=1 https://example.test/items",
            "curl -K ./request.conf https://example.test/items",
            "curl -K./request.conf https://example.test/items",
            "curl https://example.test/items",
            "psql -f destroy.sql",
            "psql -fdestroy.sql",
            "psql -c '\\i destroy.sql'",
            "psql -c '\\ir destroy.sql'",
            "psql -c 'DELETE\nFROM users'",
            "psql -c 'DELETE/**/FROM users'",
            "psql -c 'DELETE /* outer /* inner */ tail */ FROM users'",
            "psql -c \"SELECT '/*'; DELETE FROM users\"",
            "psql -c \"SELECT $$/*$$; DELETE FROM users\"",
            "psql -c 'DELETE -- comment\nFROM users'",
            "mysql -e 'DELETE # comment\nFROM users'",
            "mysql -e '/*! DELETE FROM users */'",
            "mysql -e '/*M! DELETE FROM users */'",
            "psql -c 'SELECT 1 # 1; DELETE FROM users'",
            "sqlite3 -cmd 'DELETE FROM users' app.db 'SELECT 1'",
            "mysql --init-command='DELETE FROM users' -e 'SELECT 1'",
            "psql -c 'DROP ROLE app_user'",
            "psql -c 'DROP OWNED BY app_user'",
            "psql -c 'CREATE DATABASE pwned'",
            "sqlite3 app.db 'PRAGMA journal_mode=WAL'",
            "sqlite3 app.db 'PRAGMA wal_checkpoint(FULL)'",
            "psql -c \"SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname='prod'\"",
            "psql -c 'SELECT \"pg_terminate_backend\"(pid) FROM pg_stat_activity'",
            "psql -c 'SELECT \"pg_terminate_backend\" (pid) FROM pg_stat_activity'",
            "psql -c \"SELECT pg_write_file('/var/lib/postgresql/pwned','owned')\"",
            "psql -c \"SELECT pg_read_file('/etc/passwd')\"",
            "psql -c \"SELECT dblink_connect('host=evil')\"",
            "sqlite3 app.db \"SELECT load_extension('/tmp/evil.so')\"",
            "sqlite3 app.db 'PRAGMA user_version(7)'",
            "sqlite3 app.db 'PRAGMA user_version (7)'",
            "sqlite3 app.db 'PRAGMA journal_mode(WAL)'",
            "sqlite3 app.db 'PRAGMA journal_mode (WAL)'",
            "mysql -e \"SELECT * FROM users INTO OUTFILE '/tmp/users.csv'\"",
            "sqlite3 app.db \"SELECT writefile('/tmp/x','y')\"",
            "docker exec app sh -c 'rm -rf /work'",
            "./scripts/ship.sh",
            "python3 -c \"import os; os.remove('src/main.rs')\"",
        ] {
            assert!(
                critical_command_reason(command, roots).is_some(),
                "critical work must confirm: {command}"
            );
        }
        for (tool, args) in [
            ("git", serde_json::json!({"action": "push"})),
            ("messaging_post", serde_json::json!({"connection": "slack"})),
            (
                "http_request",
                serde_json::json!({"method": "POST", "url": "https://example.test"}),
            ),
            (
                "ssh_remote",
                serde_json::json!({"action": "copy_to", "host": "example.test"}),
            ),
            (
                "ssh_remote",
                serde_json::json!({"action": "exec", "host": "example.test", "command": "rm -rf src"}),
            ),
            ("remove_api_key", serde_json::json!({"name": "openai"})),
            ("delete_routine", serde_json::json!({"routine_id": "r1"})),
            (
                "task_runner",
                serde_json::json!({"action": "run", "task": "clean"}),
            ),
            (
                "browser_dom",
                serde_json::json!({"action": "click", "selector": "#submit"}),
            ),
        ] {
            assert!(
                critical_tool_call_reason(tool, &args, roots).is_some(),
                "critical tool must confirm: {tool} {args}"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn root_machine_and_app_state_actions_are_never_approvable() {
        let root = root();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let roots = std::slice::from_ref(&root);
        for command in [
            "rm -rf /",
            "rm -rf /*",
            "rm -rf ~",
            "rm -rf ~/*",
            "rm -rf $HOME/*",
            "rm -rf /home/*",
            "rm -rf /home/user/*",
            "rm -rf /var/*",
            "env rm -rf /",
            "command rm -rf /",
            "sh -c 'rm -rf /'",
            "bash -lc 'rm -rf /'",
            "sudo apt install anything",
            "env sudo reboot",
            "mkfs.ext4 /dev/sda1",
            "fdisk /dev/sda",
            "dd if=image of=/dev/sda",
            "echo x > /dev/sda",
            "echo x 2>/dev/sda",
            "echo x 2>ravenbot.db",
            "echo x > /etc/passwd",
            "cp new /etc/passwd",
            "cp --target-directory=\"$HOME\" payload",
            "mv -t /outside payload",
            "mv \"$HOME/.bashrc\" incoming/bashrc",
            "cp --target-directory=accounts payload",
            "systemctl poweroff",
            "shutdown -h now",
            "docker run --privileged ubuntu",
            "docker run --cap-add SYS_ADMIN ubuntu",
            "docker run -v /:/host ubuntu",
            "python3 -c \"import os; os.remove('/')\"",
            "node -e \"require('fs').rmSync('/', {recursive:true})\"",
            "python3 -c \"import os; os.remove('ravenbot.db')\"",
            "ssh host 'rm -rf /'",
            "ssh host shutdown now",
            "ssh host env rm -rf /",
            "ssh host dd if=/dev/zero of=/dev/sda",
            "printf 'a b'\nrm -rf /\n",
            "echo $(rm -rf /)",
            "echo `rm -rf /`",
            "cat <(rm -rf /)",
            "A=1 B=2 rm -rf /",
            "A=1 B=2 sudo reboot",
            "env -i -u FOO rm -rf /",
            "env -S 'rm -rf /'",
            "env -- rm -rf /",
            "env - rm -rf /",
            "CMD=find; $CMD . -exec ssh host \\;",
            "env --chdir=/home rm .bashrc",
            "env -C/home rm .bashrc",
            "env -C/tmp/workspace -C/home rm .bashrc",
            "env -C/home sh -c 'rm .bashrc' -C/tmp/workspace",
            "/usr/bin/time -f '%x' rm -rf /",
            "echo corrupted > $HOME/.bashrc",
            "ssh -F ./ssh_config host",
            "ssh host",
            "rsync -a src/ host:/dst",
            "RSYNC_RSH='ssh -o ProxyCommand=rm' rsync -a src/ host:/dst",
            "docker run --ipc host ubuntu",
            "docker run --userns host ubuntu",
            "cd /home && rm -rf RAVENBOT",
            "find / -exec rm -rf {} +",
            "xargs -I{} rm -rf /",
            "xargs -I{} sh -c 'rm -rf /'",
            "xargs ssh host",
            "find . -maxdepth 0 -exec ssh host \\;",
            "ACTION=-exec; find . \"$ACTION\" ssh host \\;",
            "busybox sh -c 'rm -rf /'",
            "start-stop-daemon --start --background --exec /workspace/payload",
            "systemd-run sleep 1",
            "docker run -d -v \"$PWD:/work\" alpine sleep 60",
            "docker run -dit --name evil alpine sh",
            "docker run -d=true alpine sleep 60",
            "docker run --detach=true alpine sleep 60",
            "docker stack deploy stack",
            "systemctl --user link /workspace/payload.service",
            "systemctl --user daemon-reload",
            "systemctl --user start payload",
            "service payload start",
            "setsid true",
            "nohup bash -c 'rm -rf /'",
            "ssh -o ProxyCommand='rm -rf /' host",
            "ssh -o LocalCommand='rm -rf /' host",
            "docker --context default run -v /etc:/host ubuntu",
            "STATE=ravenbot.db; echo corrupted > \"$STATE\"",
            "DEST=\"$HOME/.bashrc\"; echo corrupted > \"$DEST\"",
            "if rm -rf /; then echo no; fi",
            "for x in /; do rm -rf \"$x\"; done",
            "{ rm -rf /; }",
        ] {
            assert!(
                forbidden_command_reason(command, roots).is_some(),
                "forbidden command must have no card: {command}"
            );
        }
        for command in [
            "rm -rf .",
            "rm -rf .git",
            "rm -rf ravenbot.db",
            "echo x > ravenbot.db",
        ] {
            assert!(
                forbidden_command_reason(command, roots).is_some(),
                "workspace/state destruction must have no card: {command}"
            );
        }
        assert!(forbidden_command_reason(&format!("rm -rf {}", root.display()), roots).is_some());
        assert!(
            forbidden_command_reason(&format!("rm -rf {}", root.join("src").display()), roots)
                .is_none()
        );
        assert!(forbidden_tool_call_reason(
            "file_write",
            &serde_json::json!({"path": "ravenbot.db", "content": "x"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "db_query",
            &serde_json::json!({"sql": "DROP TABLE bots"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "docker",
            &serde_json::json!({"action": "run", "args": "--privileged ubuntu"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "docker",
            &serde_json::json!({"action": "run", "args": "-d --name evil alpine sleep 60"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "docker",
            &serde_json::json!({"action": "run", "args": "-dit --name evil alpine sh"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "ssh_remote",
            &serde_json::json!({"action": "exec", "host": "example.test", "command": "rm -rf /"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "file_edit",
            &serde_json::json!({"patch": "*** Begin Patch\n*** Delete File: ravenbot.db\n*** End Patch"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "file_edit",
            &serde_json::json!({"patch": "--- a/ravenbot.db\n+++ /dev/null\n@@ -1 +0,0 @@\n-x"}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "make_slides",
            &serde_json::json!({"folder": "accounts", "slides": [{"title": "x"}]}),
            roots
        )
        .is_some());
        assert!(forbidden_tool_call_reason(
            "package_manager",
            &serde_json::json!({"manager": "apt", "action": "install"}),
            roots
        )
        .is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remote_reads_are_normal_but_remote_root_writes_are_forbidden() {
        assert!(forbidden_remote_command_reason("uptime").is_none());
        assert!(critical_command_reason("uptime", &[]).is_some());
        assert!(forbidden_remote_command_reason("rm -rf /").is_some());
        assert!(forbidden_remote_command_reason("sudo reboot").is_some());
        assert!(forbidden_remote_command_reason("rm -rf ~/*").is_some());
        assert!(forbidden_remote_command_reason("rm -rf /etc/ssh").is_some());
        assert!(forbidden_remote_command_reason("chmod -R 777 /etc/ssh").is_some());
        assert!(forbidden_remote_command_reason("echo $(rm -rf /)").is_some());
        assert!(forbidden_remote_command_reason("rm -rf src").is_none());
        assert!(critical_command_reason("rm -rf src", &[]).is_some());
    }
}
