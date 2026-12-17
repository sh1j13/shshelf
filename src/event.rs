//! Keyboard/mouse event handling and the main loop.

use std::io::Stdout;
use std::time::Duration;

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind,
};
use ratatui::{Terminal, backend::CrosstermBackend};

use crate::app::{App, ConfirmAction, Focus, Input, InputKind, Mode};
use crate::model::LaunchMode;
use crate::{launch, ops, ui};

type Tui = Terminal<CrosstermBackend<Stdout>>;

pub fn run(mut app: App) -> anyhow::Result<()> {
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut Tui, app: &mut App) -> anyhow::Result<()> {
    loop {
        // Populate the preview cache before rendering so `ui::draw` stays a
        // pure read-only view of `App`.
        app.ensure_preview_loaded();
        terminal.draw(|f| ui::draw(f, app))?;

        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    handle_key(terminal, app, key)?;
                }
                Event::Mouse(mouse) => {
                    if matches!(mouse.kind, MouseEventKind::ScrollDown) {
                        match app.focus {
                            Focus::List => app.move_down(),
                            Focus::Preview => app.preview_down(),
                            Focus::Detail => app.detail_down(),
                        }
                    } else if matches!(mouse.kind, MouseEventKind::ScrollUp) {
                        match app.focus {
                            Focus::List => app.move_up(),
                            Focus::Preview => app.preview_up(),
                            Focus::Detail => app.detail_up(),
                        }
                    }
                }
                _ => {}
            }
        }

        if app.should_quit {
            return Ok(());
        }
        if let Some(t) = &app.toast {
            if t.born.elapsed().as_secs() > 4 {
                app.toast = None;
            }
        }
    }
}

fn handle_key(terminal: &mut Tui, app: &mut App, key: KeyEvent) -> anyhow::Result<()> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    match app.mode.clone() {
        Mode::Normal => handle_normal(terminal, app, key, ctrl, shift),
        Mode::Input(mut input) => {
            match key.code {
                KeyCode::Esc => {
                    app.pending_env_key = None;
                    app.mode = Mode::Normal;
                }
                KeyCode::Up if input.kind == InputKind::RunArgs => {
                    cycle_run_history(app, &mut input, true);
                    app.mode = Mode::Input(input);
                }
                KeyCode::Down if input.kind == InputKind::RunArgs => {
                    cycle_run_history(app, &mut input, false);
                    app.mode = Mode::Input(input);
                }
                KeyCode::Enter => {
                    if input.kind == InputKind::Note && shift {
                        let idx = byte_index(&input.text, input.cursor);
                        input.text.insert(idx, '\n');
                        input.cursor += 1;
                        app.mode = Mode::Input(input);
                    } else if matches!(input.kind, InputKind::EnvKey | InputKind::EnvValue) {
                        commit_env(app, input);
                    } else if input.kind == InputKind::NewProfile {
                        let name = input.text.trim().to_string();
                        app.mode = Mode::Normal;
                        if let Some(idx) = app.commit_new_profile(&name) {
                            app.mode = Mode::Profiles { selected: idx };
                        } else {
                            // Name rejected; keep the panel open for a retry.
                            app.mode = Mode::Profiles { selected: 0 };
                        }
                    } else if matches!(
                        input.kind,
                        InputKind::ProfileVarKey | InputKind::ProfileVarValue
                    ) {
                        app.mode = Mode::Input(input);
                        app.commit_input();
                        // After saving a variable, return to the panel with the
                        // same profile still selected.
                        if matches!(app.mode, Mode::Normal) {
                            let sel = app
                                .pending_profile
                                .as_ref()
                                .and_then(|n| app.data.profiles.iter().position(|p| &p.name == n))
                                .unwrap_or(0);
                            app.mode = Mode::Profiles { selected: sel };
                        }
                    } else if input.kind == InputKind::RunArgs {
                        let args = input.text.trim().to_string();
                        app.mode = Mode::Normal;
                        run_current_with_args(
                            terminal,
                            app,
                            if shift {
                                LaunchMode::Foreground
                            } else {
                                LaunchMode::Tmux
                            },
                            &args,
                        )?;
                    } else {
                        app.mode = Mode::Input(input);
                        app.commit_input();
                    }
                }
                KeyCode::Backspace => {
                    if input.cursor > 0 {
                        let idx = byte_index(&input.text, input.cursor - 1);
                        input.text.remove(idx);
                        input.cursor -= 1;
                    }
                    app.mode = Mode::Input(input);
                }
                KeyCode::Delete => {
                    if input.cursor < input.text.chars().count() {
                        let idx = byte_index(&input.text, input.cursor);
                        input.text.remove(idx);
                    }
                    app.mode = Mode::Input(input);
                }
                KeyCode::Left => {
                    input.cursor = input.cursor.saturating_sub(1);
                    app.mode = Mode::Input(input);
                }
                KeyCode::Right => {
                    if input.cursor < input.text.chars().count() {
                        input.cursor += 1;
                    }
                    app.mode = Mode::Input(input);
                }
                KeyCode::Home => {
                    input.cursor = 0;
                    app.mode = Mode::Input(input);
                }
                KeyCode::End => {
                    input.cursor = input.text.chars().count();
                    app.mode = Mode::Input(input);
                }
                KeyCode::Char('u') if ctrl => {
                    input.text.clear();
                    input.cursor = 0;
                    app.mode = Mode::Input(input);
                }
                KeyCode::Char(c) => {
                    let idx = byte_index(&input.text, input.cursor);
                    input.text.insert(idx, c);
                    input.cursor += 1;
                    app.mode = Mode::Input(input);
                }
                _ => {}
            }
            Ok(())
        }
        Mode::Confirm { action, .. } => {
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    app.mode = Mode::Normal;
                    perform_confirm(terminal, app, action)?;
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    app.mode = Mode::Normal;
                }
                _ => {}
            }
            Ok(())
        }
        Mode::Help => {
            app.mode = Mode::Normal;
            Ok(())
        }
        Mode::Onboarding => {
            match key.code {
                KeyCode::Char('M') => app.next_theme(),
                KeyCode::Char('L') => app.next_lang(),
                KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char(' ') => {
                    app.data.onboarding_seen = true;
                    app.save();
                    app.mode = Mode::Normal;
                }
                _ => {}
            }
            Ok(())
        }
        Mode::Profiles { selected } => {
            handle_profiles(app, key, selected);
            Ok(())
        }
        Mode::Trash { selected } => {
            handle_trash(app, key, selected);
            Ok(())
        }
    }
}

fn handle_profiles(app: &mut App, key: KeyEvent, selected: usize) {
    let count = app.data.profiles.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.mode = Mode::Normal,
        KeyCode::Char('j') | KeyCode::Down => {
            let next = (selected + 1).min(count.saturating_sub(1));
            app.mode = Mode::Profiles { selected: next };
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.mode = Mode::Profiles {
                selected: selected.saturating_sub(1),
            };
        }
        KeyCode::Enter => {
            if let Some(p) = app.data.profiles.get(selected) {
                let name = p.name.clone();
                app.switch_profile(&name);
            }
        }
        // `n` means "no profile": clear the active one.
        KeyCode::Char('n') => app.clear_profile(),
        KeyCode::Char('a') => {
            app.mode = Mode::Input(Input {
                kind: InputKind::NewProfile,
                env_index: None,
                text: String::new(),
                cursor: 0,
                history_index: None,
            });
        }
        KeyCode::Char('d') => {
            if let Some(p) = app.data.profiles.get(selected) {
                let name = p.name.clone();
                app.mode = Mode::Confirm {
                    message: format!("删除 profile '{name}'？（不影响已导出的 env.sh）"),
                    action: ConfirmAction::DeleteProfile { name },
                };
            }
        }
        KeyCode::Char('v') => {
            if let Some(p) = app.data.profiles.get(selected) {
                app.pending_profile = Some(p.name.clone());
                app.mode = Mode::Input(Input {
                    kind: InputKind::ProfileVarKey,
                    env_index: None,
                    text: String::new(),
                    cursor: 0,
                    history_index: None,
                });
            }
        }
        _ => {}
    }
}

fn handle_trash(app: &mut App, key: KeyEvent, selected: usize) {
    let count = app.data.trash.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.mode = Mode::Normal,
        KeyCode::Char('j') | KeyCode::Down => {
            let next = (selected + 1).min(count.saturating_sub(1));
            app.mode = Mode::Trash { selected: next };
        }
        KeyCode::Char('k') | KeyCode::Up => {
            app.mode = Mode::Trash {
                selected: selected.saturating_sub(1),
            };
        }
        KeyCode::Enter | KeyCode::Char('r') => {
            if let Some(item) = app.data.trash.get(selected) {
                let id = item.id.clone();
                match ops::restore_trashed(&mut app.data, &app.workspace, &id) {
                    Ok(path) => {
                        app.save();
                        let _ = app.reload();
                        app.mode = Mode::Normal;
                        app.notify(format!("已恢复: {}", path.display()), false);
                    }
                    Err(e) => app.notify(format!("恢复失败: {e}"), true),
                }
            }
        }
        KeyCode::Char('d') => {
            if let Some(item) = app.data.trash.get(selected) {
                let id = item.id.clone();
                let name = item.display_name();
                app.mode = Mode::Confirm {
                    message: format!("永久删除 '{name}'？此操作不可撤销。"),
                    action: ConfirmAction::PurgeTrash { id },
                };
            }
        }
        _ => {}
    }
}

fn handle_normal(
    terminal: &mut Tui,
    app: &mut App,
    key: KeyEvent,
    ctrl: bool,
    shift: bool,
) -> anyhow::Result<()> {
    if ctrl && matches!(key.code, KeyCode::Char('c')) {
        app.should_quit = true;
        return Ok(());
    }
    match key.code {
        KeyCode::Char('q') => app.should_quit = true,
        KeyCode::Char('h') | KeyCode::Left => app.focus_left(),
        KeyCode::Char('l') | KeyCode::Right => app.focus_right(),
        KeyCode::Char('j') | KeyCode::Down => match app.focus {
            Focus::List => app.move_down(),
            Focus::Preview => app.preview_down(),
            Focus::Detail => app.detail_down(),
        },
        KeyCode::Char('k') | KeyCode::Up => match app.focus {
            Focus::List => app.move_up(),
            Focus::Preview => app.preview_up(),
            Focus::Detail => app.detail_up(),
        },
        KeyCode::Char('g') => match app.focus {
            Focus::List => app.move_top(),
            Focus::Preview => app.preview_scroll = 0,
            Focus::Detail => {
                app.env_selected = 0;
                app.detail_scroll = 0;
            }
        },
        KeyCode::Char('G') => {
            if app.focus == Focus::List {
                app.move_bottom();
            }
        }
        KeyCode::Tab => app.next_tab(),
        KeyCode::BackTab => app.prev_tab(),
        KeyCode::Char('/') | KeyCode::Char('s') => app.start_input(InputKind::Search),
        KeyCode::Char('n') => app.start_input(InputKind::Note),
        KeyCode::Char('t') => app.start_input(InputKind::Tags),
        KeyCode::Char('c') => app.start_input(InputKind::Command),
        KeyCode::Char('a') => app.start_input(InputKind::NewScript),
        KeyCode::Char('x') => export_env_sh(app),
        KeyCode::Char('X') => app.fix_permissions(),
        KeyCode::Char('R') => start_run_args(app),
        KeyCode::Char('P') => app.mode = Mode::Profiles { selected: 0 },
        KeyCode::Char('T') => app.mode = Mode::Trash { selected: 0 },
        KeyCode::Char('D') => start_trash_current(app),
        KeyCode::Char('p') => app.next_profile(),
        KeyCode::Char('M') => app.next_theme(),
        KeyCode::Char('L') => app.next_lang(),
        KeyCode::Char('?') => app.mode = Mode::Help,
        KeyCode::Char('r') => match app.reload() {
            Ok(()) => app.notify("已刷新", false),
            Err(e) => app.notify(format!("刷新失败: {e}"), true),
        },
        KeyCode::Char('f') => app.toggle_favorite(),
        KeyCode::Char('E') => start_add_env(app),
        KeyCode::Char('e') if app.focus == Focus::Detail => start_edit_env(app),
        KeyCode::Char(' ') if app.focus == Focus::Detail => app.toggle_selected_env(),
        KeyCode::Char('d') => delete_env(app),
        KeyCode::Char('y') => copy_path(app),
        KeyCode::Char('o') => open_editor(terminal, app)?,
        KeyCode::Enter => {
            if app.focus == Focus::Detail && !app.current_meta().env.is_empty() {
                start_edit_env(app);
            } else {
                run_current(
                    terminal,
                    app,
                    if shift {
                        LaunchMode::Foreground
                    } else {
                        LaunchMode::Tmux
                    },
                )?;
            }
        }
        KeyCode::Esc => {
            if !app.search.is_empty() {
                app.search.clear();
                app.refilter();
            } else if app.focus != Focus::List {
                app.focus = Focus::List;
            }
        }
        _ => {}
    }
    Ok(())
}

fn run_current(terminal: &mut Tui, app: &mut App, mode: LaunchMode) -> anyhow::Result<()> {
    run_current_with_args(terminal, app, mode, "")
}

fn run_current_with_args(
    terminal: &mut Tui,
    app: &mut App,
    mode: LaunchMode,
    args: &str,
) -> anyhow::Result<()> {
    let Some(entry) = app.current().cloned() else {
        return Ok(());
    };
    let meta = app.data.meta_for(&entry);
    // Prevent running directories or read-only definitions as shell binaries
    // unless the user explicitly configured a custom launch command.
    if meta.command.trim().is_empty() {
        match entry.kind {
            crate::model::Kind::Directory => {
                app.notify(
                    "目录条目无法直接运行（按 c 可配置自定义启动命令，Compose 请用 shshelf compose up）",
                    true,
                );
                return Ok(());
            }
            crate::model::Kind::Variable => {
                app.notify("环境变量定义无法直接运行（可用 --export-env 导出）", true);
                return Ok(());
            }
            _ => {}
        }
    }
    let raw_profile_vars = app.data.active_profile_vars();
    let default_prof = app
        .data
        .active_profile
        .as_deref()
        .unwrap_or(crate::assets::environment::DEFAULT_PROFILE);
    let backend = crate::core::keyring::detect_backend();
    let profile_vars =
        match crate::core::secret::resolve_secret_vars(&raw_profile_vars, default_prof, |p, k| {
            crate::core::keyring::get_secret(backend, p, k)
        }) {
            Ok(v) => v,
            Err(e) => {
                app.notify(format!("密钥解析失败: {e}"), true);
                return Ok(());
            }
        };
    let command = launch::build_command_with_args(&entry, &meta, args, &profile_vars);

    match mode {
        LaunchMode::Tmux => {
            if which("tmux").is_none() {
                app.notify("未找到 tmux，请安装或改用 Shift+Enter 前台运行", true);
                return Ok(());
            }
            let started = std::time::Instant::now();
            match launch::run_tmux(&command, &entry.name, app.cwd.as_deref()) {
                Ok(msg) => {
                    // A detached tmux run has no exit code we can observe, so
                    // record it as in-flight rather than claiming success.
                    app.data.record_run(
                        &entry,
                        crate::model::RunRecord {
                            at: now_unix(),
                            duration_ms: started.elapsed().as_millis() as u64,
                            exit_code: None,
                            args: args.to_string(),
                        },
                    );
                    app.save();
                    app.notify(msg, false);
                }
                Err(e) => app.notify(format!("启动失败: {e}"), true),
            }
        }
        LaunchMode::Foreground => {
            let cwd = app.cwd.clone();
            match launch::run_foreground(terminal, &command, cwd.as_deref()) {
                Ok(outcome) => {
                    app.data.record_run(
                        &entry,
                        crate::model::RunRecord {
                            at: now_unix(),
                            duration_ms: outcome.duration_ms,
                            exit_code: Some(outcome.exit_code),
                            args: args.to_string(),
                        },
                    );
                    app.save();
                    let ok = outcome.exit_code == 0;
                    app.notify(
                        format!(
                            "{} · 退出码 {} · {:.1}s",
                            if ok { "✓ 成功" } else { "✗ 失败" },
                            outcome.exit_code,
                            outcome.duration_ms as f64 / 1000.0
                        ),
                        !ok,
                    );
                    app.reload().ok();
                    app.select_by_id(&entry.id);
                }
                Err(e) => app.notify(format!("执行失败: {e}"), true),
            }
        }
    }
    Ok(())
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn perform_confirm(terminal: &mut Tui, app: &mut App, action: ConfirmAction) -> anyhow::Result<()> {
    match action {
        ConfirmAction::DeleteEnv { index } => {
            if let Some(entry) = app.current().cloned() {
                let mut meta = app.data.meta_for(&entry);
                if index < meta.env.len() {
                    let removed = meta.env.remove(index);
                    app.data.set_env(&entry, meta.env);
                    app.save();
                    app.clamp_env_selected();
                    app.notify(format!("已删除环境变量 {}", removed.key), false);
                }
            }
        }
        ConfirmAction::OpenExternal(path) => {
            if let Err(e) = launch::run_editor(terminal, &path) {
                app.notify(format!("打开失败: {e}"), true);
            } else {
                app.reload().ok();
            }
        }
        ConfirmAction::TrashFile { path } => match app.trash_current_file(&path) {
            Ok(msg) => app.notify(msg, false),
            Err(e) => app.notify(format!("移入回收站失败: {e}"), true),
        },
        ConfirmAction::PurgeTrash { id } => {
            app.purge_trash(&id);
            app.mode = Mode::Trash { selected: 0 };
        }
        ConfirmAction::DeleteProfile { name } => {
            app.delete_profile(&name);
            app.mode = Mode::Profiles { selected: 0 };
        }
    }
    Ok(())
}

fn start_add_env(app: &mut App) {
    if app.current_id().is_none() {
        return;
    }
    app.pending_env_key = None;
    app.mode = Mode::Input(Input {
        kind: InputKind::EnvKey,
        env_index: None,
        text: String::new(),
        cursor: 0,
        history_index: None,
    });
}

/// Ask before moving the selected script to the trash.
fn start_trash_current(app: &mut App) {
    let Some(entry) = app.current() else { return };
    if !matches!(entry.source, crate::model::Source::ScriptDir(_)) {
        app.notify("只能删除项目 scripts/ 下的文件", true);
        return;
    }
    let path = entry.origin.clone().unwrap_or_else(|| entry.path.clone());
    app.mode = Mode::Confirm {
        message: format!("把 {} 移入回收站？（可按 T 恢复）", entry.name),
        action: ConfirmAction::TrashFile { path },
    };
}

fn start_run_args(app: &mut App) {
    if !matches!(app.focus, Focus::List) {
        return;
    }
    let Some(entry) = app.current() else {
        return;
    };
    if !matches!(
        entry.kind,
        crate::model::Kind::Script | crate::model::Kind::Alias | crate::model::Kind::Binary
    ) {
        app.notify("这一项不能带参数运行", true);
        return;
    }
    let text = app.last_run_args();
    let cursor = text.chars().count();
    app.mode = Mode::Input(Input {
        kind: InputKind::RunArgs,
        env_index: None,
        text,
        cursor,
        history_index: None,
    });
}

/// Cycle through the args history with Up/Down while editing.
fn cycle_run_history(app: &mut App, input: &mut Input, up: bool) {
    let Some(entry) = app.current().cloned() else {
        return;
    };
    let history = app.data.param_history(&entry);
    if history.is_empty() {
        return;
    }
    let next = match input.history_index {
        None => Some(if up { history.len() - 1 } else { 0 }),
        Some(i) if up => Some((i + history.len() - 1) % history.len()),
        Some(i) => Some((i + 1) % history.len()),
    };
    if let Some(i) = next {
        input.text = history[i].clone();
        input.cursor = input.text.chars().count();
        input.history_index = Some(i);
    }
}

fn start_edit_env(app: &mut App) {
    let meta = app.current_meta();
    let Some(var) = meta.env.get(app.env_selected) else {
        app.notify("没有可编辑的环境变量，按 E 添加", true);
        return;
    };
    let cursor = var.value.chars().count();
    app.mode = Mode::Input(Input {
        kind: InputKind::EnvValue,
        env_index: Some(app.env_selected),
        text: var.value.clone(),
        cursor,
        history_index: None,
    });
}

fn commit_env(app: &mut App, input: Input) {
    let Some(entry) = app.current().cloned() else {
        app.mode = Mode::Normal;
        return;
    };
    match input.kind {
        InputKind::EnvKey => {
            let key_name = input.text.trim().to_string();
            if key_name.is_empty() {
                app.mode = Mode::Normal;
                return;
            }
            if !crate::model::is_valid_env_key(&key_name) {
                app.notify(
                    "变量名不合法（仅允许字母、数字和下划线，且不能以数字开头）",
                    true,
                );
                app.mode = Mode::Normal;
                return;
            }
            app.pending_env_key = Some(key_name);
            app.mode = Mode::Input(Input {
                kind: InputKind::EnvValue,
                env_index: None,
                text: String::new(),
                cursor: 0,
                history_index: None,
            });
        }
        InputKind::EnvValue => {
            let mut meta = app.data.meta_for(&entry);
            if let Some(idx) = input.env_index {
                if let Some(var) = meta.env.get_mut(idx) {
                    var.value = input.text.trim().to_string();
                    let key_name = var.key.clone();
                    app.data.set_env(&entry, meta.env);
                    app.save();
                    app.notify(format!("已更新环境变量 {key_name}"), false);
                }
            } else {
                let key_name = app.pending_env_key.take().unwrap_or_default();
                if !key_name.is_empty() {
                    meta.env.push(crate::model::EnvVar {
                        key: key_name.clone(),
                        value: input.text.trim().to_string(),
                        enabled: true,
                    });
                    let new_idx = meta.env.len() - 1;
                    app.data.set_env(&entry, meta.env);
                    app.save();
                    app.env_selected = new_idx;
                    app.notify(format!("已添加环境变量 {key_name}"), false);
                }
            }
            app.mode = Mode::Normal;
        }
        _ => {
            app.mode = Mode::Normal;
        }
    }
}

fn delete_env(app: &mut App) {
    let Some(entry) = app.current().cloned() else {
        return;
    };
    let meta = app.data.meta_for(&entry);
    if meta.env.is_empty() {
        app.notify("没有可删除的环境变量", true);
        return;
    }
    let idx = if app.focus == Focus::Detail && app.env_selected < meta.env.len() {
        app.env_selected
    } else {
        meta.env.len() - 1
    };
    let target = &meta.env[idx];
    app.mode = Mode::Confirm {
        message: format!("删除环境变量 {}={} ？", target.key, target.value),
        action: ConfirmAction::DeleteEnv { index: idx },
    };
}

fn export_env_sh(app: &mut App) {
    match ops::export_env_sh(&app.data, &app.workspace, &app.script_dir, &app.entries) {
        Ok(path) => app.notify(format!("已生成 {}（可手动 source）", path.display()), false),
        Err(e) => app.notify(format!("导出失败: {e}"), true),
    }
}

fn copy_path(app: &mut App) {
    let Some(entry) = app.current() else { return };
    let text = entry.origin.clone().unwrap_or_else(|| entry.path.clone());
    match write_clipboard(&text.display().to_string()) {
        Ok(()) => app.notify("已复制路径", false),
        Err(e) => app.notify(format!("复制失败: {e}"), true),
    }
}

fn write_clipboard(text: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["-b", "-i"]),
        ("pbcopy", &[]),
    ];
    for (cmd, args) in candidates {
        if which(cmd).is_some() {
            let mut child = std::process::Command::new(cmd)
                .args(*args)
                .stdin(std::process::Stdio::piped())
                .spawn()?;
            if let Some(stdin) = child.stdin.as_mut() {
                stdin.write_all(text.as_bytes())?;
            }
            child.wait()?;
            return Ok(());
        }
    }
    anyhow::bail!("未找到 wl-copy/xclip/xsel/pbcopy")
}

fn open_editor(terminal: &mut Tui, app: &mut App) -> anyhow::Result<()> {
    let Some(entry) = app.current().cloned() else {
        return Ok(());
    };
    let target = entry.origin.clone().unwrap_or_else(|| entry.path.clone());
    if !app.workspace.guard().allows(&target) {
        app.mode = Mode::Confirm {
            message: format!("在 $EDITOR 打开项目外文件 {}？", target.display()),
            action: ConfirmAction::OpenExternal(target),
        };
        return Ok(());
    }
    if let Err(e) = launch::run_editor(terminal, &target) {
        app.notify(format!("打开失败: {e}"), true);
    } else {
        app.reload().ok();
    }
    Ok(())
}

pub fn which(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| {
            p.is_file()
                && std::fs::metadata(p)
                    .map(|m| crate::model::is_executable(&m))
                    .unwrap_or(false)
        })
}

fn byte_index(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}
