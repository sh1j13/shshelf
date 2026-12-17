//! Rendering. Layout mirrors a yazi-style three-pane view:
//!   [ scripts list ] [ preview ] [ details/metadata ]

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus, InputKind, Mode, Tab};
use crate::model::{Kind, Meta};

use crate::theme::Theme;

pub fn draw(f: &mut Frame, app: &App) {
    let t = app.theme();
    let area = f.area();
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // header
            Constraint::Min(6),    // main
            Constraint::Length(1), // status
        ])
        .split(area);

    draw_header(f, app, outer[0], t);

    let main = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(38),
            Constraint::Percentage(34),
            Constraint::Percentage(28),
        ])
        .split(outer[1]);

    draw_list(f, app, main[0], t);
    draw_preview(f, app, main[1], t);
    draw_details(f, app, main[2], t);
    draw_status(f, app, outer[2], t);

    match &app.mode {
        Mode::Input(input) => draw_input(f, app, input, t),
        Mode::Help => draw_help(f, app, area, t),
        Mode::Onboarding => draw_onboarding(f, app, area, t),
        Mode::Confirm { message, .. } => draw_confirm(f, app, message, area, t),
        Mode::Profiles { selected } => draw_profiles(f, app, *selected, area, t),
        Mode::Trash { selected } => draw_trash(f, app, *selected, area, t),
        Mode::Normal => {}
    }
}

fn panel(title: &str, focused: bool, t: Theme) -> Block<'_> {
    let border = if focused {
        Style::default().fg(t.accent)
    } else {
        Style::default().fg(t.accent_dim)
    };
    Block::default()
        .borders(Borders::ALL)
        .border_type(if focused {
            BorderType::Thick
        } else {
            BorderType::Rounded
        })
        .border_style(border)
        .style(Style::default().bg(t.bg_panel))
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(if focused { t.accent } else { t.muted })
                .add_modifier(Modifier::BOLD),
        ))
}

fn draw_header(f: &mut Frame, app: &App, area: Rect, t: Theme) {
    let header = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(14), Constraint::Min(20)])
        .split(area);

    let lang = app.lang();
    let logo = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(" ◆ ", Style::default().fg(t.accent)),
            Span::styled(
                "shshelf",
                Style::default().fg(t.fg).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            lang.t(" 脚本 · 环境", " Scripts · Env"),
            Style::default().fg(t.muted).add_modifier(Modifier::DIM),
        )),
    ]);
    f.render_widget(logo, header[0]);

    let counts = match lang {
        crate::i18n::Lang::Zh => format!("{} / {} 项", app.filtered.len(), app.entries.len()),
        crate::i18n::Lang::En => format!("{} / {} items", app.filtered.len(), app.entries.len()),
    };

    let mut spans = vec![Span::raw(" ")];
    for (i, tab) in Tab::ALL.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        let active = *tab == app.tab;
        spans.push(Span::styled(
            format!(" {} ", tab.title_in(lang)),
            if active {
                Style::default()
                    .fg(Color::Rgb(0x11, 0x18, 0x2a))
                    .bg(t.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(t.muted)
            },
        ));
    }
    spans.push(Span::styled(
        format!("   {counts}"),
        Style::default().fg(t.muted),
    ));

    let top_row = Rect {
        x: header[1].x,
        y: header[1].y,
        width: header[1].width,
        height: 1,
    };
    f.render_widget(Paragraph::new(Line::from(spans)), top_row);

    let search = if app.search.is_empty() {
        Line::from(Span::styled(
            lang.t(
                " 搜索: 按 / 或 s 筛选  ·  h/l 切栏  ·  a 新建脚本  ·  x 导出 env.sh",
                " Search: / or s filter  ·  h/l focus  ·  a new script  ·  x export env.sh",
            ),
            Style::default().fg(t.muted).add_modifier(Modifier::DIM),
        ))
    } else {
        let count_hint = match lang {
            crate::i18n::Lang::Zh => format!("  ({} 个，按 Esc 清空)", app.filtered.len()),
            crate::i18n::Lang::En => format!("  ({} matched, Esc to clear)", app.filtered.len()),
        };
        Line::from(vec![
            Span::styled(lang.t(" 筛选 ", " Filter "), Style::default().fg(t.warn)),
            Span::styled(
                app.search.clone(),
                Style::default().fg(t.fg).add_modifier(Modifier::ITALIC),
            ),
            Span::styled(count_hint, Style::default().fg(t.muted)),
        ])
    };
    if header[1].height >= 2 {
        let bot_row = Rect {
            x: header[1].x,
            y: header[1].y + 1,
            width: header[1].width,
            height: 1,
        };
        f.render_widget(search, bot_row);
    }
}

fn kind_color(kind: Kind, t: Theme) -> Color {
    match kind {
        Kind::Script => t.ok,
        Kind::Symlink => Color::Rgb(0xbb, 0x9a, 0xf7),
        Kind::Binary => Color::Rgb(0x7d, 0xcf, 0xff),
        Kind::Directory => Color::Rgb(0x73, 0xda, 0xca),
        Kind::Variable => t.warn,
        Kind::Alias => Color::Rgb(0xf5, 0xa9, 0x7b),
    }
}

fn use_nerd_font() -> bool {
    static NERD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NERD.get_or_init(|| std::env::var_os("SHSHELF_NERD").is_some())
}

fn kind_icon(kind: Kind) -> &'static str {
    if use_nerd_font() {
        match kind {
            Kind::Script => "󰆍",
            Kind::Symlink => "󰌷",
            Kind::Binary => "󰡨",
            Kind::Directory => "󰉋",
            Kind::Variable => "󰑸",
            Kind::Alias => "󰓫",
        }
    } else {
        match kind {
            Kind::Script => "▸",
            Kind::Symlink => "↪",
            Kind::Binary => "⚙",
            Kind::Directory => "▤",
            Kind::Variable => "$",
            Kind::Alias => "@",
        }
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

fn draw_list(f: &mut Frame, app: &App, area: Rect, t: Theme) {
    let focused = app.focus == Focus::List;
    let block = panel("scripts", focused, t);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let items: Vec<ListItem> = app
        .filtered
        .iter()
        .filter_map(|i| app.entries.get(*i))
        .map(|e| {
            let meta = app.data.meta_for(e);
            let fav = if meta.favorite { "★" } else { " " };
            let mut line = vec![
                Span::styled(fav, Style::default().fg(t.fav)),
                Span::raw(" "),
                Span::styled(
                    format!("{} ", kind_icon(e.kind)),
                    Style::default().fg(kind_color(e.kind, t)),
                ),
                Span::styled(
                    e.name.clone(),
                    Style::default().fg(t.fg).add_modifier(Modifier::BOLD),
                ),
            ];
            if !meta.tags.is_empty() {
                for tag in meta.tags.iter().take(2) {
                    line.push(Span::styled(
                        format!(" #{tag}"),
                        Style::default().fg(t.accent_dim),
                    ));
                }
            }
            if !matches!(e.kind, Kind::Variable | Kind::Alias) {
                line.push(Span::styled(
                    if e.in_path { " ✓PATH" } else { " ✗PATH" },
                    Style::default().fg(if e.in_path { t.ok } else { t.err }),
                ));
            }
            // Health warning: the script exists but would fail when run.
            if let Some(warn) = e.health.warning() {
                line.push(Span::styled(
                    format!("  ⚠ {warn}"),
                    Style::default().fg(t.warn).add_modifier(Modifier::BOLD),
                ));
            }
            // Last run outcome, when there is one.
            if let Some(run) = &meta.last_run {
                let (mark, color) = match run.exit_code {
                    Some(0) => ("✓", t.ok),
                    Some(_) => ("✗", t.err),
                    None => ("▶", t.accent_dim),
                };
                line.push(Span::styled(
                    format!("  {mark}"),
                    Style::default().fg(color),
                ));
            }
            let preview_note = if !meta.note.is_empty() {
                Some(first_line(&meta.note))
            } else {
                e.auto_note.as_deref()
            };
            if let Some(note) = preview_note {
                if !note.is_empty() {
                    line.push(Span::styled(
                        format!("  {note}"),
                        Style::default().fg(t.muted),
                    ));
                }
            }
            ListItem::new(Line::from(line))
        })
        .collect();

    if app.filtered.is_empty() {
        let lang = app.lang();
        let mut empty = vec![Line::raw("")];
        if !app.search.trim().is_empty() {
            let msg = match lang {
                crate::i18n::Lang::Zh => format!("没有匹配「{}」的条目", app.search.trim()),
                crate::i18n::Lang::En => format!("No items matching \"{}\"", app.search.trim()),
            };
            empty.push(Line::from(Span::styled(
                msg,
                Style::default().fg(t.warn).add_modifier(Modifier::BOLD),
            )));
            empty.push(Line::raw(""));
            empty.push(Line::from(Span::styled(
                lang.t(
                    "按 / 修改搜索 · 按 Esc 清空过滤",
                    "Press / to refine · Esc to clear filter",
                ),
                Style::default().fg(t.muted),
            )));
            empty.push(Line::from(Span::styled(
                lang.t(
                    "支持 @fav @warn @no-path 与 #tag 筛选",
                    "Supports @fav @warn @no-path and #tag",
                ),
                Style::default().fg(t.muted).add_modifier(Modifier::DIM),
            )));
        } else {
            empty.push(Line::from(Span::styled(
                lang.t("当前分类下暂无条目", "No entries in this tab"),
                Style::default().fg(t.muted).add_modifier(Modifier::BOLD),
            )));
            empty.push(Line::raw(""));
            empty.push(Line::from(Span::styled(
                lang.t(
                    "按 a 新建脚本 · Tab 切换分类 · ? 查看帮助",
                    "a new script · Tab switch tab · ? help",
                ),
                Style::default().fg(t.muted),
            )));
        }
        f.render_widget(
            Paragraph::new(empty)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }

    let list = List::new(items)
        .highlight_style(Style::default().bg(t.bg_sel))
        .highlight_symbol("▐ ");
    let mut state = ListState::default().with_selected(Some(app.selected));
    f.render_stateful_widget(list, inner, &mut state);
}

fn draw_preview(f: &mut Frame, app: &App, area: Rect, t: Theme) {
    let focused = app.focus == Focus::Preview;
    let block = panel("preview", focused, t);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let lang = app.lang();
    let Some(entry) = app.current() else {
        f.render_widget(
            Paragraph::new(lang.t("没有匹配项", "No match"))
                .style(Style::default().fg(t.muted))
                .alignment(Alignment::Center),
            inner,
        );
        return;
    };

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(
            entry.name.clone(),
            Style::default()
                .fg(t.fg)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        ),
        Span::raw(" "),
        Span::styled(
            format!("[{}]", entry.kind.label()),
            Style::default().fg(kind_color(entry.kind, t)),
        ),
    ]));
    lines.push(Line::raw(""));

    let label = |s: &'static str| Span::styled(s, Style::default().fg(t.muted));

    if matches!(entry.kind, Kind::Variable | Kind::Alias) {
        lines.push(Line::from(vec![
            label(lang.t("值    ", "Value  ")),
            Span::styled(entry.path.display().to_string(), Style::default().fg(t.ok)),
        ]));
        if let Some(origin) = &entry.origin {
            let loc = match entry.line_no {
                Some(no) => format!("{}:{no}", origin.display()),
                None => origin.display().to_string(),
            };
            lines.push(Line::from(vec![
                label(lang.t("位置  ", "Where  ")),
                Span::styled(loc, Style::default().fg(Color::Rgb(0xbb, 0x9a, 0xf7))),
            ]));
        }
        if let Some(raw) = &entry.raw_def {
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled(
                lang.t("原始定义", "Definition"),
                Style::default()
                    .fg(t.accent_dim)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                format!("  {raw}"),
                Style::default().fg(t.fg),
            )));
        }
    } else {
        lines.push(Line::from(vec![
            label(lang.t("路径  ", "Path   ")),
            Span::styled(entry.path.display().to_string(), Style::default().fg(t.ok)),
        ]));
        if let Some(origin) = &entry.origin {
            lines.push(Line::from(vec![
                label(lang.t("链接  ", "Link   ")),
                Span::styled(
                    origin.display().to_string(),
                    Style::default().fg(Color::Rgb(0xbb, 0x9a, 0xf7)),
                ),
            ]));
        }
        lines.push(Line::from(vec![
            label(lang.t("来源  ", "Source ")),
            Span::styled(entry.source.label(), Style::default().fg(t.fg)),
            Span::raw("   "),
            label("PATH  "),
            Span::styled(
                if entry.in_path {
                    lang.t("✓ 已加入", "✓ in PATH")
                } else {
                    lang.t("✗ 未加入", "✗ not in PATH")
                },
                Style::default().fg(if entry.in_path { t.ok } else { t.err }),
            ),
        ]));
        if let Some(dir) = &entry.path_dir {
            lines.push(Line::from(vec![
                label(lang.t("目录  ", "Dir    ")),
                Span::styled(dir.display().to_string(), Style::default().fg(t.muted)),
            ]));
        }
        lines.push(Line::from(vec![
            label(lang.t("大小  ", "Size   ")),
            Span::styled(
                crate::model::human_size(entry.size),
                Style::default().fg(t.fg),
            ),
            Span::raw("   "),
            label(lang.t("权限  ", "Mode   ")),
            Span::styled(
                if entry.executable {
                    lang.t("可执行", "executable")
                } else {
                    lang.t("不可执行", "not executable")
                },
                Style::default().fg(if entry.executable { t.ok } else { t.warn }),
            ),
        ]));
    }

    if let Some(ts) = entry.modified {
        if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
            let local = dt.with_timezone(&chrono::Local);
            lines.push(Line::from(vec![
                label(lang.t("修改  ", "Mtime  ")),
                Span::styled(
                    local.format("%Y-%m-%d %H:%M").to_string(),
                    Style::default().fg(t.fg),
                ),
            ]));
        }
    }

    if matches!(entry.kind, Kind::Script | Kind::Symlink | Kind::Binary) && entry.path.is_file() {
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            lang.t(
                "内容预览（h/l 切到此栏后 j/k 滚动）",
                "Preview (h/l focus, j/k scroll)",
            ),
            Style::default()
                .fg(t.accent_dim)
                .add_modifier(Modifier::BOLD),
        )));
        match app.preview_cache.as_ref().and_then(|c| c.lines.as_ref()) {
            Some(preview_lines) => {
                for (idx, l) in preview_lines.iter().enumerate() {
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("{:>3} │ ", idx + 1),
                            Style::default().fg(Color::Rgb(0x45, 0x47, 0x5a)),
                        ),
                        Span::styled(l.as_str(), Style::default().fg(t.muted)),
                    ]));
                }
                if app.preview_cache.as_ref().is_some_and(|c| c.truncated) {
                    lines.push(Line::raw(""));
                    lines.push(Line::from(Span::styled(
                        lang.t(
                            "  ……（已截断，仅预览前 120 行，按 e 在编辑器查看完整内容）",
                            "  ... (truncated to first 120 lines; press o to open in $EDITOR)",
                        ),
                        Style::default().fg(t.warn).add_modifier(Modifier::ITALIC),
                    )));
                }
            }
            None => lines.push(Line::from(Span::styled(
                lang.t(
                    "  (二进制文件，无法文本预览)",
                    "  (binary file, no text preview)",
                ),
                Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
            ))),
        }
    }

    f.render_widget(
        Paragraph::new(lines)
            .scroll((app.preview_scroll, 0))
            .wrap(Wrap { trim: false }),
        inner,
    );
}

fn draw_details(f: &mut Frame, app: &App, area: Rect, t: Theme) {
    let focused = app.focus == Focus::Detail;
    let block = panel("meta", focused, t);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(entry) = app.current() else {
        return;
    };
    let meta: Meta = app.data.meta_for(entry);
    let asset = entry
        .id
        .parse::<crate::core::asset::AssetId>()
        .ok()
        .and_then(|id| app.data.asset(&id))
        .or_else(|| app.data.asset(&crate::core::convert::asset_id(entry)));
    let mut lines: Vec<Line> = Vec::new();
    let wrap_w = (inner.width as usize).saturating_sub(2);

    let lang = app.lang();
    if let Some(a) = asset {
        let mut badge = vec![Span::styled(
            if a.managed {
                lang.t("托管", "Managed")
            } else {
                lang.t("索引", "Indexed")
            },
            Style::default()
                .fg(if a.managed { t.ok } else { t.muted })
                .add_modifier(Modifier::BOLD),
        )];
        if !a.category.is_empty() {
            badge.push(Span::styled(
                lang.t(" · 分类: ", " · Category: "),
                Style::default().fg(t.muted),
            ));
            badge.push(Span::styled(
                a.category.clone(),
                Style::default().fg(t.accent),
            ));
        }
        lines.push(Line::from(badge));
        lines.push(Line::raw(""));
    }

    lines.push(Line::from(Span::styled(
        lang.t("备注", "Notes"),
        Style::default()
            .fg(t.accent_dim)
            .add_modifier(Modifier::BOLD),
    )));
    if !meta.note.is_empty() {
        for l in textwrap(&meta.note, wrap_w) {
            lines.push(Line::from(Span::styled(
                format!("  {l}"),
                Style::default().fg(t.fg),
            )));
        }
    } else if let Some(auto) = &entry.auto_note {
        for l in textwrap(auto, wrap_w) {
            lines.push(Line::from(Span::styled(
                format!("  {l}"),
                Style::default().fg(t.muted),
            )));
        }
        lines.push(Line::from(Span::styled(
            lang.t(
                "  (自动提取自脚本注释，按 n 编辑)",
                "  (extracted from script comment, press n to edit)",
            ),
            Style::default()
                .fg(t.muted)
                .add_modifier(Modifier::DIM | Modifier::ITALIC),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            lang.t("  未添加 — 按 n 编辑", "  None — press n to edit"),
            Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
        )));
    }
    lines.push(Line::raw(""));

    lines.push(Line::from(Span::styled(
        lang.t("启动命令", "Launch Command"),
        Style::default()
            .fg(t.accent_dim)
            .add_modifier(Modifier::BOLD),
    )));
    let cmd = crate::launch::build_command(entry, &meta);
    for l in textwrap(&cmd, wrap_w) {
        lines.push(Line::from(Span::styled(
            format!("  {l}"),
            Style::default().fg(t.ok),
        )));
    }
    lines.push(Line::raw(""));

    // Health: only shown when something is wrong, plus the concrete fix.
    if !entry.health.is_ok() {
        lines.push(Line::from(Span::styled(
            lang.t("健康检查", "Health Check"),
            Style::default().fg(t.warn).add_modifier(Modifier::BOLD),
        )));
        if entry.health.not_executable {
            lines.push(Line::from(vec![
                Span::styled(
                    lang.t("  ⚠ 缺少执行权限", "  ⚠ Missing +x permission"),
                    Style::default().fg(t.warn),
                ),
                Span::styled(lang.t("   按 ", "   press "), Style::default().fg(t.muted)),
                Span::styled(
                    "X",
                    Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
                ),
                Span::styled(lang.t(" 一键修复", " to fix"), Style::default().fg(t.muted)),
            ]));
        }
        if let Some(interp) = &entry.health.missing_interpreter {
            lines.push(Line::from(vec![
                Span::styled(
                    lang.t("  ⚠ 解释器不在 PATH: ", "  ⚠ Missing interpreter: "),
                    Style::default().fg(t.warn),
                ),
                Span::styled(interp.clone(), Style::default().fg(t.err)),
            ]));
        }
        if !entry.health.missing_deps.is_empty() {
            lines.push(Line::from(vec![
                Span::styled(
                    lang.t("  ⚠ 缺少依赖: ", "  ⚠ Missing deps: "),
                    Style::default().fg(t.warn),
                ),
                Span::styled(
                    entry.health.missing_deps.join(", "),
                    Style::default().fg(t.err),
                ),
            ]));
        }
        lines.push(Line::raw(""));
    }

    // Run history: time, duration, exit status.
    if let Some(run) = &meta.last_run {
        lines.push(Line::from(Span::styled(
            lang.t("上次运行", "Last Run"),
            Style::default()
                .fg(t.accent_dim)
                .add_modifier(Modifier::BOLD),
        )));
        let when = chrono::DateTime::from_timestamp(run.at, 0)
            .map(|dt| {
                dt.with_timezone(&chrono::Local)
                    .format("%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_else(|| "-".to_string());
        let (status, color) = match run.exit_code {
            Some(0) => (lang.t("✓ 成功", "✓ ok").to_string(), t.ok),
            Some(code) => (
                match lang {
                    crate::i18n::Lang::Zh => format!("✗ 退出码 {code}"),
                    crate::i18n::Lang::En => format!("✗ exit {code}"),
                },
                t.err,
            ),
            None => (
                lang.t("▶ tmux 运行中", "▶ running in tmux").to_string(),
                t.accent_dim,
            ),
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  {when}  "), Style::default().fg(t.fg)),
            Span::styled(status, Style::default().fg(color)),
            Span::styled(
                format!("  {:.1}s", run.duration_ms as f64 / 1000.0),
                Style::default().fg(t.muted),
            ),
        ]));
        if !run.args.trim().is_empty() {
            lines.push(Line::from(vec![
                Span::styled(lang.t("  参数  ", "  Args  "), Style::default().fg(t.muted)),
                Span::styled(run.args.clone(), Style::default().fg(t.warn)),
            ]));
        }
        if !meta.param_history.is_empty() {
            lines.push(Line::from(vec![
                Span::styled(lang.t("  历史  ", "  Hist  "), Style::default().fg(t.muted)),
                Span::styled(
                    meta.param_history
                        .iter()
                        .take(3)
                        .map(|a| truncate(a, 18))
                        .collect::<Vec<_>>()
                        .join("  ·  "),
                    Style::default().fg(t.muted).add_modifier(Modifier::DIM),
                ),
            ]));
        }
        lines.push(Line::raw(""));
    }

    // Declared dependencies, pre-checked during scan so drawing stays I/O-free.
    if !entry.health.deps.is_empty() {
        lines.push(Line::from(Span::styled(
            lang.t("依赖 (# deps:)", "Deps (# deps:)"),
            Style::default()
                .fg(t.accent_dim)
                .add_modifier(Modifier::BOLD),
        )));
        let spans: Vec<Span> = entry
            .health
            .deps
            .iter()
            .map(|(d, ok)| {
                Span::styled(
                    format!(" {d}{} ", if *ok { "" } else { " ✗" }),
                    Style::default()
                        .fg(if *ok { t.ok } else { t.err })
                        .bg(t.bg_panel),
                )
            })
            .collect();
        lines.push(Line::from(spans));
        lines.push(Line::raw(""));
    }

    lines.push(Line::from(Span::styled(
        lang.t("标签", "Tags"),
        Style::default()
            .fg(t.accent_dim)
            .add_modifier(Modifier::BOLD),
    )));
    if meta.tags.is_empty() {
        lines.push(Line::from(Span::styled(
            lang.t("  未设置 — 按 t 添加", "  None — press t to add"),
            Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
        )));
    } else {
        lines.push(Line::from(
            meta.tags
                .iter()
                .map(|tag| {
                    Span::styled(
                        format!(" #{tag} "),
                        Style::default().fg(t.accent).bg(t.bg_panel),
                    )
                })
                .collect::<Vec<_>>(),
        ));
    }
    lines.push(Line::raw(""));

    lines.push(Line::from(Span::styled(
        lang.t("环境变量", "Environment"),
        Style::default()
            .fg(t.accent_dim)
            .add_modifier(Modifier::BOLD),
    )));
    if meta.env.is_empty() {
        lines.push(Line::from(Span::styled(
            lang.t("  无 — 按 E 添加", "  None — press E to add"),
            Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
        )));
    } else {
        for (idx, e) in meta.env.iter().enumerate() {
            let is_sel = focused && idx == app.env_selected;
            let mark = if e.enabled { "●" } else { "○" };
            let prefix = if is_sel { "▸ " } else { "  " };
            let color = if e.enabled { t.ok } else { t.muted };
            let row_style = if is_sel {
                Style::default().bg(t.bg_sel)
            } else {
                Style::default()
            };
            lines.push(Line::from(vec![
                Span::styled(prefix, row_style.fg(t.accent)),
                Span::styled(format!("{mark} "), row_style.fg(color)),
                Span::styled(e.key.clone(), row_style.fg(t.warn)),
                Span::styled("=", row_style.fg(t.fg)),
                Span::styled(
                    e.value.clone(),
                    row_style.fg(if e.enabled { t.fg } else { t.muted }),
                ),
            ]));
        }
        if focused {
            lines.push(Line::from(Span::styled(
                lang.t(
                    "  Space 开关 · e 改值 · d 删除 · E 新增",
                    "  Space toggle · e edit · d del · E add",
                ),
                Style::default().fg(t.muted).add_modifier(Modifier::DIM),
            )));
        }
    }

    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "─────────────────────",
        Style::default().fg(Color::Rgb(0x3a, 0x3a, 0x55)),
    )));
    lines.push(Line::from(vec![
        Span::styled("id  ", Style::default().fg(t.muted)),
        Span::styled(
            truncate(&entry.id, (inner.width as usize).saturating_sub(4)),
            Style::default().fg(t.muted).add_modifier(Modifier::DIM),
        ),
    ]));

    f.render_widget(
        Paragraph::new(lines)
            .scroll((app.detail_scroll, 0))
            .wrap(Wrap { trim: false }),
        inner,
    );
}

fn draw_status(f: &mut Frame, app: &App, area: Rect, t: Theme) {
    let lang = app.lang();
    let keys = match &app.mode {
        Mode::Input(_) => lang.t(
            "Enter 确认   Esc 取消   Ctrl+U 清空",
            "Enter confirm   Esc cancel   Ctrl+U clear",
        ),
        Mode::Help => lang.t("任意键关闭帮助", "Press any key to close"),
        Mode::Onboarding => lang.t(
            "Enter / Esc 开始使用   M 切换主题   L 切换语言",
            "Enter / Esc start   M cycle theme   L toggle language",
        ),
        Mode::Confirm { .. } => lang.t("y 确认   n / Esc 取消", "y confirm   n / Esc cancel"),
        Mode::Profiles { .. } => lang.t(
            "j/k 选择   Enter 激活   a 新建   d 删除   n 停用   Esc 关闭",
            "j/k select   Enter activate   a new   d delete   n clear   Esc close",
        ),
        Mode::Trash { .. } => lang.t(
            "j/k 选择   Enter 恢复   d 永久删除   Esc 关闭",
            "j/k select   Enter restore   d purge   Esc close",
        ),
        Mode::Normal => match app.focus {
            Focus::List => lang.t(
                "j/k 移动  Enter 运行  R 带参  X 修权限  P profile  M 主题  L 语言  / 搜索  ? 帮助  q 退出",
                "j/k move  Enter run  R args  X chmod  P profile  M theme  L lang  / search  ? help  q quit",
            ),
            Focus::Preview => lang.t(
                "j/k 滚动预览  h 返回列表  l 进入元数据  o 编辑  y 复制路径  ? 帮助  q 退出",
                "j/k scroll  h list  l meta  o edit  y copy path  ? help  q quit",
            ),
            Focus::Detail => lang.t(
                "j/k 选择环境变量  Space 开关  e 改值  d 删除  E 新增  h 返回预览  ? 帮助  q 退出",
                "j/k select env  Space toggle  e edit  d del  E add  h preview  ? help  q quit",
            ),
        },
    };

    let mut spans = Vec::new();
    if let Some(toast) = &app.toast {
        if toast.born.elapsed().as_secs() < 4 {
            spans.push(Span::styled(
                format!(" {} ", toast.text),
                if toast.is_error {
                    Style::default().fg(Color::Rgb(0x11, 0x18, 0x2a)).bg(t.err)
                } else {
                    Style::default().fg(Color::Rgb(0x11, 0x18, 0x2a)).bg(t.ok)
                },
            ));
            spans.push(Span::raw("  "));
        }
    }
    spans.push(Span::styled(keys, Style::default().fg(t.muted)));
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(Color::Rgb(0x18, 0x18, 0x25))),
        area,
    );
}

fn draw_input(f: &mut Frame, app: &App, input: &crate::app::Input, t: Theme) {
    let area = f.area();
    let lang = app.lang();
    let title = match input.kind {
        InputKind::Search => lang.t(
            "搜索：名称模糊匹配，@no-path/@warn/@fav 过滤，#标签",
            "Search: fuzzy name, @no-path/@warn/@fav flags, #tag",
        ),
        InputKind::Note => lang.t(
            "编辑备注（支持多行，Enter 保存，Shift+Enter 换行）",
            "Edit notes (multiline: Enter save, Shift+Enter newline)",
        ),
        InputKind::Tags => lang.t(
            "编辑标签（逗号分隔，Enter 保存）",
            "Edit tags (comma-separated, Enter save)",
        ),
        InputKind::Command => lang.t(
            "启动命令（留空则使用默认路径）",
            "Launch command (leave empty for default)",
        ),
        InputKind::EnvKey => lang.t("新增环境变量 — 输入变量名", "Add env var — key"),
        InputKind::EnvValue => {
            if input.env_index.is_some() {
                lang.t("修改环境变量 — 输入新值", "Edit env var — new value")
            } else {
                lang.t("新增环境变量 — 输入变量值", "Add env var — value")
            }
        }
        InputKind::NewScript => lang.t(
            "新建脚本（相对 scripts/ 路径，如 net/check.sh）",
            "New script (relative to scripts/, e.g. net/check.sh)",
        ),
        InputKind::RunArgs => lang.t(
            "运行参数（↑/↓ 调出历史参数，Enter 运行，Shift+Enter 前台）",
            "Run args (↑/↓ history, Enter tmux, Shift+Enter foreground)",
        ),
        InputKind::NewProfile => lang.t(
            "新建 profile（名字，如 dev / prod / staging）",
            "New profile (name, e.g. dev / prod / staging)",
        ),
        InputKind::ProfileVarKey => lang.t(
            "profile 变量 — 输入变量名（如 API_URL）",
            "Profile var — key (e.g. API_URL)",
        ),
        InputKind::ProfileVarValue => lang.t("profile 变量 — 输入值", "Profile var — value"),
    };
    let height = if input.kind == InputKind::Note { 12 } else { 5 };
    let popup = centered(area, 70, height.min(area.height));
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Thick)
        .border_style(Style::default().fg(t.accent))
        .style(Style::default().bg(Color::Rgb(0x1a, 0x1a, 0x28)))
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let mut lines: Vec<Line> = input
        .text
        .split('\n')
        .map(|l| Line::from(Span::styled(l.to_string(), Style::default().fg(t.fg))))
        .collect();
    lines.push(Line::raw(""));
    if input.kind == InputKind::NewScript {
        let dest = match lang {
            crate::i18n::Lang::Zh => format!("→ 将创建于 {}/", app.script_dir.display()),
            crate::i18n::Lang::En => format!("→ Will create under {}/", app.script_dir.display()),
        };
        lines.push(Line::from(Span::styled(
            dest,
            Style::default().fg(t.muted).add_modifier(Modifier::DIM),
        )));
    } else if let Some(hint) = app.current().map(|e| format!("→ {}", e.name)) {
        lines.push(Line::from(Span::styled(
            hint,
            Style::default().fg(t.muted).add_modifier(Modifier::DIM),
        )));
    }
    f.render_widget(Paragraph::new(lines), inner);

    // Cursor placement using terminal display width (handles CJK correctly).
    let before = &input.text[..char_byte_index(&input.text, input.cursor)];
    let row = before.matches('\n').count() as u16;
    let current_line_before = before.rsplit('\n').next().unwrap_or("");
    let col = UnicodeWidthStr::width(current_line_before) as u16;
    let cx = inner.x + col.min(inner.width.saturating_sub(1));
    let cy = inner.y + row.min(inner.height.saturating_sub(1));
    f.set_cursor_position((cx, cy));
}

fn char_byte_index(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

fn draw_help(f: &mut Frame, app: &App, area: Rect, t: Theme) {
    let lang = app.lang();
    let popup = centered(area, 70, 34);
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Thick)
        .border_style(Style::default().fg(t.accent))
        .style(Style::default().bg(Color::Rgb(0x1a, 0x1a, 0x28)))
        .title(Span::styled(
            lang.t(" 帮助 ", " Help "),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let rows = [
        (
            "j / k / ↑ / ↓",
            lang.t(
                "列表移动 / 预览滚动 / 选择环境变量",
                "Move list / scroll preview / select env var",
            ),
        ),
        (
            "h / l / ← / →",
            lang.t(
                "在 列表 / 预览 / 元数据 三栏间切换焦点",
                "Switch focus across List / Preview / Meta",
            ),
        ),
        ("g / G", lang.t("跳到首项 / 末项", "Jump to top / bottom")),
        (
            "Tab / Shift+Tab",
            lang.t("切换顶部标签页", "Switch top tab"),
        ),
        (
            "Enter",
            lang.t("在 tmux 窗口运行（不破坏当前界面）", "Run in tmux window"),
        ),
        (
            "Shift+Enter",
            lang.t("前台运行，退出后返回", "Run in foreground"),
        ),
        (
            "R",
            lang.t(
                "带参数运行（↑/↓ 调出历史参数）",
                "Run with args (↑/↓ history)",
            ),
        ),
        (
            "X",
            lang.t("一键添加执行权限（chmod +x）", "Fix execute bit (chmod +x)"),
        ),
        ("f", lang.t("收藏 / 取消收藏", "Toggle favorite")),
        (
            "n / t / c",
            lang.t(
                "编辑备注 / 标签 / 自定义启动命令",
                "Edit notes / tags / custom command",
            ),
        ),
        ("E", lang.t("添加环境变量", "Add env var")),
        (
            "Space / e / d",
            lang.t(
                "（在元数据栏）开关 / 修改 / 删除选中环境变量",
                "(in Meta) toggle / edit / delete selected env var",
            ),
        ),
        (
            "a",
            lang.t("在项目 scripts/ 下新建可执行脚本", "Create new script"),
        ),
        (
            "x",
            lang.t(
                "导出 env.sh + bin 软链到工作空间（不改系统 rc 文件）",
                "Export env.sh + bin symlinks (never edits rc files)",
            ),
        ),
        (
            "P / p",
            lang.t(
                "环境 profile 面板 / 快速切到下一个",
                "Profiles overlay / cycle next profile",
            ),
        ),
        (
            "T",
            lang.t(
                "回收站面板（恢复或永久删除）",
                "Trash overlay (restore/purge)",
            ),
        ),
        (
            "D",
            lang.t(
                "把选中脚本移入回收站（可恢复，不是直接删除）",
                "Move selected script to trash",
            ),
        ),
        (
            "/ / s",
            lang.t(
                "模糊搜索；@no-path @warn @fav 过滤；#标签",
                "Fuzzy search; @no-path @warn @fav; #tag",
            ),
        ),
        ("r", lang.t("重新扫描", "Rescan workspace")),
        ("y", lang.t("复制路径到剪贴板", "Copy path to clipboard")),
        (
            "o",
            lang.t(
                "在 $EDITOR 中打开（挂起并恢复 TUI）",
                "Open in $EDITOR (suspends TUI)",
            ),
        ),
        ("M", lang.t("切换内置主题", "Cycle built-in theme")),
        (
            "L",
            lang.t(
                "切换界面语言（简体中文 / English）",
                "Toggle language (zh / en)",
            ),
        ),
        ("? / q", lang.t("帮助 / 退出", "Help / Quit")),
    ];
    let mut lines = Vec::new();
    lines.push(Line::raw(""));
    for (k, d) in rows {
        lines.push(Line::from(vec![
            Span::styled(format!("  {k:<18}"), Style::default().fg(t.accent)),
            Span::styled(d, Style::default().fg(t.fg)),
        ]));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_onboarding(f: &mut Frame, app: &App, area: Rect, t: Theme) {
    let lang = app.lang();
    let popup = centered(area, 74, 24.min(area.height.saturating_sub(2)).max(8));
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(t.accent))
        .style(Style::default().bg(Color::Rgb(0x1a, 0x1a, 0x28)))
        .title(Span::styled(
            lang.t(" ◆ 欢迎使用 shshelf ", " ◆ Welcome to shshelf "),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let ws_line = match lang {
        crate::i18n::Lang::Zh => format!("  工作空间: {}", app.workspace.display()),
        crate::i18n::Lang::En => format!("  Workspace: {}", app.workspace.display()),
    };
    let init_sh = app.workspace.init_sh_file().display().to_string();
    let theme_line = match lang {
        crate::i18n::Lang::Zh => format!("  当前主题: {}   当前语言: {}", t.label, lang.label()),
        crate::i18n::Lang::En => format!("  Theme: {}   Language: {}", t.label, lang.label()),
    };

    let lines = vec![
        Line::raw(""),
        Line::from(Span::styled(
            lang.t(
                "  个人开发者环境管理器 — 统一管理脚本、命令、环境变量、别名与 Compose。",
                "  Your Personal Developer Environment Manager — scripts, commands, env, aliases & Compose.",
            ),
            Style::default().fg(t.fg).add_modifier(Modifier::BOLD),
        )),
        Line::raw(""),
        Line::from(Span::styled(ws_line, Style::default().fg(t.ok))),
        Line::from(Span::styled(
            lang.t(
                "  • 托管 (Managed): 导入的脚本/环境变量/别名/Compose 保存在工作空间（0600 权限）",
                "  • Managed: imported scripts, env vars, aliases & Compose live in workspace (0600)",
            ),
            Style::default().fg(t.fg),
        )),
        Line::from(Span::styled(
            lang.t(
                "  • 索引 (Indexed): $PATH 命令与 ~/.zshrc/~/.bashrc 仅只读解析，绝不修改系统配置",
                "  • Indexed: $PATH binaries & ~/.zshrc/~/.bashrc are strictly read-only, never edited",
            ),
            Style::default().fg(t.fg),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            lang.t("  Shell 可选接入（手动加入 ~/.zshrc 或 ~/.bashrc）：", "  Optional shell integration (add to ~/.zshrc or ~/.bashrc):"),
            Style::default().fg(t.accent_dim).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            format!("    source {init_sh}"),
            Style::default().fg(t.warn),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            lang.t("  常用快捷键：", "  Quick keys:"),
            Style::default().fg(t.accent_dim).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            lang.t(
                "    j/k 移动  h/l 切栏  / 搜索  Enter 运行  P Profile  a 新建  ? 帮助",
                "    j/k move  h/l focus  / search  Enter run  P profiles  a new  ? help",
            ),
            Style::default().fg(t.fg),
        )),
        Line::raw(""),
        Line::from(Span::styled(theme_line, Style::default().fg(t.muted))),
        Line::raw(""),
        Line::from(Span::styled(
            lang.t(
                "      [M] 切换主题    [L] 切换语言    [Enter / Esc] 开始使用",
                "      [M] Cycle theme    [L] Toggle language    [Enter / Esc] Start",
            ),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        )),
    ];

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn draw_profiles(f: &mut Frame, app: &App, selected: usize, area: Rect, t: Theme) {
    let lang = app.lang();
    let h = (app.data.profiles.len() as u16 + 8).min(area.height.saturating_sub(2));
    let popup = centered(area, 66, h.max(10));
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Thick)
        .border_style(Style::default().fg(t.accent))
        .style(Style::default().bg(Color::Rgb(0x1a, 0x1a, 0x28)))
        .title(Span::styled(
            lang.t(" 环境 profile ", " Profiles "),
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::raw(""));
    if app.data.profiles.is_empty() {
        lines.push(Line::from(Span::styled(
            lang.t(
                "  还没有 profile — 按 a 新建一个（比如 dev / prod）",
                "  No profiles yet — press a to create one (e.g. dev / prod)",
            ),
            Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
        )));
    }
    for (i, p) in app.data.profiles.iter().enumerate() {
        let active = app.data.active_profile.as_deref() == Some(p.name.as_str());
        let marker = if active { "●" } else { "○" };
        let cursor = if i == selected { "▐ " } else { "  " };
        let var_count = match lang {
            crate::i18n::Lang::Zh => format!("  {} 个变量", p.vars.len()),
            crate::i18n::Lang::En => format!("  {} vars", p.vars.len()),
        };
        let mut spans = vec![
            Span::styled(cursor, Style::default().fg(t.accent)),
            Span::styled(
                format!("{marker} "),
                Style::default().fg(if active { t.ok } else { t.muted }),
            ),
            Span::styled(
                p.name.clone(),
                Style::default()
                    .fg(if active { t.fg } else { t.muted })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(var_count, Style::default().fg(t.muted)),
        ];
        if !p.description.is_empty() {
            spans.push(Span::styled(
                format!("  {}", p.description),
                Style::default().fg(t.accent_dim),
            ));
        }
        let row_style = if i == selected {
            Style::default().bg(t.bg_sel)
        } else {
            Style::default()
        };
        lines.push(Line::from(spans).style(row_style));
    }
    lines.push(Line::raw(""));
    if let Some(p) = app.data.active_profile() {
        let active_label = match lang {
            crate::i18n::Lang::Zh => format!("  当前激活: {}", p.name),
            crate::i18n::Lang::En => format!("  Active: {}", p.name),
        };
        lines.push(Line::from(Span::styled(
            active_label,
            Style::default().fg(t.ok),
        )));
        for v in p.active_vars().take(5) {
            lines.push(Line::from(vec![
                Span::styled("    ", Style::default()),
                Span::styled(v.key.clone(), Style::default().fg(t.warn)),
                Span::styled("=", Style::default().fg(t.fg)),
                Span::styled(
                    crate::core::secret::mask_if_secret(&v.value, v.secret, false).to_string(),
                    Style::default().fg(if v.secret { t.muted } else { t.fg }),
                ),
            ]));
        }
    } else {
        lines.push(Line::from(Span::styled(
            lang.t("  当前没有激活的 profile", "  No active profile"),
            Style::default().fg(t.muted),
        )));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        lang.t(
            "  j/k 选择   Enter 激活   a 新建   v 加变量   d 删除   n 停用   Esc 关闭",
            "  j/k select   Enter activate   a new   v add var   d del   n clear   Esc close",
        ),
        Style::default().fg(t.muted),
    )));
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_trash(f: &mut Frame, app: &App, selected: usize, area: Rect, t: Theme) {
    let lang = app.lang();
    let h = (app.data.trash.len() as u16 + 8).min(area.height.saturating_sub(2));
    let popup = centered(area, 72, h.max(10));
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Thick)
        .border_style(Style::default().fg(t.warn))
        .style(Style::default().bg(Color::Rgb(0x1a, 0x1a, 0x28)))
        .title(Span::styled(
            lang.t(" 回收站 ", " Trash "),
            Style::default().fg(t.warn).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::raw(""));
    if app.data.trash.is_empty() {
        lines.push(Line::from(Span::styled(
            lang.t(
                "  空的 — 按 D 把选中的脚本移到这里，而不是直接删除",
                "  Empty — press D to move a script here instead of deleting it",
            ),
            Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
        )));
    }
    for (i, item) in app.data.trash.iter().enumerate() {
        let when = chrono::DateTime::from_timestamp(item.at, 0)
            .map(|dt| {
                dt.with_timezone(&chrono::Local)
                    .format("%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "-".into());
        let cursor = if i == selected { "▐ " } else { "  " };
        let row = Line::from(vec![
            Span::styled(cursor, Style::default().fg(t.warn)),
            Span::styled(
                format!("{:<20}", truncate(&item.display_name(), 20)),
                Style::default().fg(t.fg),
            ),
            Span::styled(format!("  {when}"), Style::default().fg(t.muted)),
            Span::styled(
                format!("  {}", crate::model::human_size(item.size)),
                Style::default().fg(t.muted),
            ),
        ]);
        lines.push(if i == selected {
            row.style(Style::default().bg(t.bg_sel))
        } else {
            row
        });
        lines.push(Line::from(Span::styled(
            format!(
                "      ← {}",
                truncate(&item.original.display().to_string(), 52)
            ),
            Style::default().fg(t.muted).add_modifier(Modifier::DIM),
        )));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        lang.t(
            "  Enter 恢复   d 永久删除（不可撤销）   Esc 关闭",
            "  Enter restore   d purge (irreversible)   Esc close",
        ),
        Style::default().fg(t.muted),
    )));
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_confirm(f: &mut Frame, app: &App, message: &str, area: Rect, t: Theme) {
    let lang = app.lang();
    let popup = centered(area, 60, 7);
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(t.warn))
        .style(Style::default().bg(Color::Rgb(0x1a, 0x1a, 0x28)))
        .title(Span::styled(
            lang.t(" 确认 ", " Confirm "),
            Style::default().fg(t.warn).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup);
    f.render_widget(block, popup);
    f.render_widget(
        Paragraph::new(vec![
            Line::raw(""),
            Line::from(Span::styled(
                format!("  {message}"),
                Style::default().fg(t.fg),
            )),
            Line::raw(""),
            Line::from(Span::styled(
                lang.t(
                    "            [y] 确认        [n / Esc] 取消",
                    "            [y] Confirm     [n / Esc] Cancel",
                ),
                Style::default().fg(t.muted),
            )),
        ])
        .wrap(Wrap { trim: false }),
        inner,
    );
}

pub fn centered(area: Rect, percent_x: u16, height: u16) -> Rect {
    let w = (area.width * percent_x / 100).max(20).min(area.width);
    let h = height.min(area.height);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn textwrap(s: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![s.to_string()];
    }
    let mut out = Vec::new();
    for raw in s.split('\n') {
        let mut line = String::new();
        let mut w = 0usize;
        for ch in raw.chars() {
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1);
            if w + cw > width && !line.is_empty() {
                out.push(std::mem::take(&mut line));
                w = 0;
            }
            line.push(ch);
            w += cw;
        }
        out.push(line);
    }
    out
}

pub fn truncate(s: &str, max_width: usize) -> String {
    if UnicodeWidthStr::width(s) <= max_width {
        return s.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let budget = max_width - 1;
    let mut out = String::new();
    let mut w = 0usize;
    for ch in s.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw > budget {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_respects_display_width() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello world", 5), "hell…");
        // Each CJK char has display width 2; max_width 5 fits 2 chars (width 4) + '…' (width 1).
        assert_eq!(truncate("备份数据库脚本", 5), "备份…");
        assert_eq!(truncate("ab中文cd", 5), "ab中…");
        assert_eq!(truncate("hello", 1), "…");
        assert_eq!(truncate("hello", 0), "");
    }

    #[test]
    fn draw_never_panics_on_narrow_terminals_across_all_modes() {
        use ratatui::{Terminal, backend::TestBackend};

        let base = std::env::temp_dir().join(format!("shshelf-ui-narrow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let ws = crate::storage::Workspace::at(base.join("ws"));
        let scripts = base.join("scripts");
        std::fs::create_dir_all(&scripts).unwrap();

        let mut app = App::with_workspace(ws, scripts, None).unwrap();
        app.entries.clear();
        app.search = "nonexistent-query".into();
        app.refilter();

        let modes = [
            Mode::Normal,
            Mode::Help,
            Mode::Onboarding,
            Mode::Profiles { selected: 0 },
            Mode::Trash { selected: 0 },
            Mode::Confirm {
                message: "确认删除这个条目吗？".into(),
                action: crate::app::ConfirmAction::DeleteEnv { index: 0 },
            },
            Mode::Input(crate::app::Input {
                kind: crate::app::InputKind::Search,
                env_index: None,
                text: "中文搜索".into(),
                cursor: 4,
                history_index: None,
            }),
        ];

        for lang in crate::i18n::Lang::ALL {
            app.data.lang = lang.id().to_string();
            for theme in crate::theme::ALL {
                app.data.theme = theme.id.to_string();
                for (w, h) in [(16, 6), (20, 8), (40, 12), (100, 30), (16, 6), (80, 24)] {
                    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
                    for mode in &modes {
                        app.mode = mode.clone();
                        term.draw(|f| draw(f, &app)).unwrap();
                    }
                }
            }
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
