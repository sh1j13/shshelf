//! Running an entry or external editor, safely suspending/restoring the TUI.

use std::io::Write;
use std::path::Path;

use ratatui::{Terminal, backend::CrosstermBackend};

use crate::model::{Entry, Meta};

pub const TMUX_SESSION: &str = "shshelf";

type Tui = Terminal<CrosstermBackend<std::io::Stdout>>;

/// Build the shell command for an entry, honouring a user-defined command
/// override, enabled per-entry environment variables, an active profile, and
/// optional arguments.
pub fn build_command_with_args(
    entry: &Entry,
    meta: &Meta,
    args: &str,
    profile_vars: &[(String, String)],
) -> String {
    let mut env_prefix = String::new();
    // Profile variables come first so a per-entry variable of the same name
    // wins (it is exported later). Skip invalid identifiers defensively in case
    // store.json was hand-edited.
    for (k, v) in profile_vars {
        if crate::model::is_valid_env_key(k) {
            env_prefix.push_str(&format!("export {}={} ; ", k, shell_quote(v)));
        }
    }
    for e in meta
        .env
        .iter()
        .filter(|e| e.enabled && crate::model::is_valid_env_key(&e.key))
    {
        env_prefix.push_str(&format!("export {}={} ; ", e.key, shell_quote(&e.value)));
    }

    let base = if !meta.command.trim().is_empty() {
        meta.command.clone()
    } else {
        match entry.kind {
            crate::model::Kind::Alias => entry.path.display().to_string(),
            crate::model::Kind::Variable => {
                format!(
                    "echo {}={}",
                    entry.name,
                    shell_quote(&entry.path.display().to_string())
                )
            }
            _ => shell_quote(&entry.path.display().to_string()),
        }
    };
    // Arguments are appended raw: the user typed them, and quoting here would
    // break intentional shell syntax like `--flag 'a b'` or `| grep x`.
    let args = args.trim();
    if args.is_empty() {
        format!("{env_prefix}{base}")
    } else {
        format!("{env_prefix}{base} {args}")
    }
}

/// Build the command with no extra arguments and no profile.
pub fn build_command(entry: &Entry, meta: &Meta) -> String {
    build_command_with_args(entry, meta, "", &[])
}

pub fn shell_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-:+@%=".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Run in a tmux window without corrupting the active TUI.
/// - If already inside tmux (`$TMUX` is set): opens a new window in the current session.
/// - If outside tmux: starts/reuses a detached `shshelf` session and tells the user how to attach.
pub fn run_tmux(command: &str, title: &str, cwd: Option<&Path>) -> anyhow::Result<String> {
    let inside_tmux = std::env::var_os("TMUX").is_some();
    let shell_cmd = format!("{command}; exec bash");

    if inside_tmux {
        let mut cmd = std::process::Command::new("tmux");
        cmd.args(["new-window", "-n", title]);
        if let Some(dir) = cwd {
            cmd.arg("-c").arg(dir);
        }
        let out = cmd.args(["bash", "-lc", &shell_cmd]).output()?;
        if !out.status.success() {
            anyhow::bail!("tmux: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        return Ok(format!("已在当前 tmux 新窗口启动 '{title}'"));
    }

    let have_session = std::process::Command::new("tmux")
        .args(["has-session", "-t", TMUX_SESSION])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let mut cmd = std::process::Command::new("tmux");
    if !have_session {
        cmd.args(["new-session", "-d", "-s", TMUX_SESSION, "-n", title]);
    } else {
        cmd.args(["new-window", "-t", TMUX_SESSION, "-n", title]);
    }
    if let Some(dir) = cwd {
        cmd.arg("-c").arg(dir);
    }
    let out = cmd.args(["bash", "-lc", &shell_cmd]).output()?;
    if !out.status.success() {
        anyhow::bail!("tmux: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(format!(
        "已在后台 tmux '{TMUX_SESSION}' 启动（运行 tmux attach -t {TMUX_SESSION} 查看）"
    ))
}

/// Run in the foreground, properly suspending and restoring the terminal.
/// What a foreground run produced, so the caller can record it.
#[derive(Debug, Clone, Copy)]
pub struct RunOutcome {
    pub exit_code: i32,
    pub duration_ms: u64,
}

pub fn run_foreground(
    terminal: &mut Tui,
    command: &str,
    cwd: Option<&Path>,
) -> anyhow::Result<RunOutcome> {
    use ratatui::backend::Backend;
    terminal.backend_mut().show_cursor()?;
    ratatui::restore();

    let started = std::time::Instant::now();
    let status = std::process::Command::new("bash")
        .arg("-lc")
        .arg(command)
        .current_dir(cwd.unwrap_or_else(|| Path::new(".")))
        .status();
    let duration_ms = started.elapsed().as_millis() as u64;

    print!("\n[shshelf] 进程已退出，按 Enter 返回...");
    std::io::stdout().flush().ok();
    let mut buf = String::new();
    std::io::stdin().read_line(&mut buf).ok();

    *terminal = ratatui::init();
    terminal.clear()?;

    let status = status?;
    Ok(RunOutcome {
        exit_code: status.code().unwrap_or(-1),
        duration_ms,
    })
}

/// Split `$EDITOR` / `$VISUAL` into program + extra args, respecting simple
/// single/double quotes so values like `code --wait` or `"/path/with space" -w` work.
fn split_editor_command(editor: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in editor.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

/// Open a file in `$EDITOR` / `$VISUAL` / `vi`, properly suspending and restoring the TUI.
pub fn run_editor(terminal: &mut Tui, path: &Path) -> anyhow::Result<()> {
    use ratatui::backend::Backend;
    let editor = std::env::var("EDITOR")
        .or_else(|_| std::env::var("VISUAL"))
        .unwrap_or_else(|_| "vi".to_string());
    let parts = split_editor_command(&editor);
    let Some((prog, extra_args)) = parts.split_first() else {
        anyhow::bail!("$EDITOR 为空");
    };

    terminal.backend_mut().show_cursor()?;
    ratatui::restore();

    let status = std::process::Command::new(prog)
        .args(extra_args)
        .arg(path)
        .status();

    *terminal = ratatui::init();
    terminal.clear()?;

    let status = status?;
    if status.success() {
        Ok(())
    } else {
        anyhow::bail!("{editor} 以非零状态退出")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EnvVar, Kind, Source};
    use std::path::PathBuf;

    #[test]
    fn quotes_special_strings() {
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("/usr/local/bin/foo"), "/usr/local/bin/foo");
        assert_eq!(shell_quote("hello world"), "'hello world'");
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn build_command_respects_enabled_env() {
        let entry = Entry {
            id: "script:test".into(),
            name: "test.sh".into(),
            kind: Kind::Script,
            path: PathBuf::from("/tmp/my script.sh"),
            origin: None,
            executable: true,
            in_path: false,
            size: 10,
            modified: None,
            path_dir: None,
            source: Source::ScriptDir(PathBuf::from("/tmp")),
            auto_note: None,
            line_no: None,
            raw_def: None,
            health: Default::default(),
        };
        let meta = Meta {
            env: vec![
                EnvVar {
                    key: "A".into(),
                    value: "1".into(),
                    enabled: true,
                },
                EnvVar {
                    key: "B".into(),
                    value: "2".into(),
                    enabled: false,
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            build_command(&entry, &meta),
            "export A=1 ; '/tmp/my script.sh'"
        );
    }

    #[test]
    fn build_command_skips_invalid_env_keys() {
        let entry = Entry {
            id: "script:test".into(),
            name: "test.sh".into(),
            kind: Kind::Script,
            path: PathBuf::from("/tmp/test.sh"),
            origin: None,
            executable: true,
            in_path: false,
            size: 10,
            modified: None,
            path_dir: None,
            source: Source::ScriptDir(PathBuf::from("/tmp")),
            auto_note: None,
            line_no: None,
            raw_def: None,
            health: Default::default(),
        };
        let meta = Meta {
            env: vec![
                EnvVar {
                    key: "GOOD_KEY".into(),
                    value: "ok".into(),
                    enabled: true,
                },
                EnvVar {
                    key: "BAD; echo pwned".into(),
                    value: "1".into(),
                    enabled: true,
                },
            ],
            ..Default::default()
        };
        let profile = vec![
            ("PROF_OK".into(), "yes".into()),
            ("1INVALID".into(), "no".into()),
        ];
        assert_eq!(
            build_command_with_args(&entry, &meta, "", &profile),
            "export PROF_OK=yes ; export GOOD_KEY=ok ; /tmp/test.sh"
        );
    }

    #[test]
    fn splits_editor_with_args_and_quotes() {
        assert_eq!(split_editor_command("nvim"), vec!["nvim"]);
        assert_eq!(
            split_editor_command("code --wait --reuse-window"),
            vec!["code", "--wait", "--reuse-window"]
        );
        assert_eq!(
            split_editor_command("\"/Applications/Sublime Text/subl\" -w"),
            vec!["/Applications/Sublime Text/subl", "-w"]
        );
        assert!(split_editor_command("   ").is_empty());
    }
}
