//! shshelf — a terminal manager for shell scripts, symlinks and environment variables.

use std::path::PathBuf;

mod app;
mod core;
mod event;
mod launch;
mod model;
mod rcfile;
mod safety;
mod storage;
mod store;
mod ui;

use anyhow::Context;

const HELP: &str = "\
shshelf — 脚本与环境变量管理器

用法:
  shshelf [选项]

选项:
  -s, --scripts <DIR>   额外扫描的脚本目录（默认为项目内 scripts/）
  -C, --cwd <DIR>       运行脚本时的工作目录（默认当前目录）
      --list            列出发现的条目与 PATH 状态后退出（不启动 TUI）
      --list-rc         打印解析出的 shell 定义后退出
      --export-env      安全导出 .shshelf/env.sh（不修改系统 rc 文件）
      --profile <NAME>  配合 --export-env：导出指定 profile 而不改变已保存的选择
  -h, --help            显示帮助
  -V, --version         显示版本

说明:
  shshelf 只读取 ~/.zshrc、~/.bashrc 等文件用于展示，绝不修改它们。
  所有写入（备注、标签、环境变量记录、env.sh）都在项目内 .shshelf/ 目录。
";

fn main() -> anyhow::Result<()> {
    // Piping `--list` into `head` closes stdout early; treat that as success
    // rather than panicking inside println!.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info.to_string();
        if !msg.contains("Broken pipe") {
            default_hook(info);
        }
    }));

    let mut args = std::env::args().skip(1);
    let mut script_dir = default_script_dir();
    let mut cwd: Option<PathBuf> = None;
    let mut list = false;
    let mut list_rc = false;
    let mut export_env = false;
    let mut profile: Option<String> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("shshelf {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-s" | "--scripts" => {
                script_dir = PathBuf::from(args.next().context("--scripts 需要一个目录参数")?);
            }
            "-C" | "--cwd" => {
                cwd = Some(PathBuf::from(
                    args.next().context("--cwd 需要一个目录参数")?,
                ));
            }
            "--profile" => {
                profile = Some(args.next().context("--profile 需要一个名字")?);
            }
            "--config" => {
                eprintln!("--config 已移除：shshelf 的状态固定保存在项目内 .shshelf/ 目录。");
                std::process::exit(2);
            }
            "--list" => list = true,
            "--list-rc" => list_rc = true,
            "--export-env" => export_env = true,
            other => {
                eprintln!("未知参数: {other}\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }

    if list_rc {
        for path in rcfile::default_rc_files() {
            match rcfile::parse(&path) {
                Ok(rc) => {
                    println!("{}:", path.display());
                    for d in &rc.defs {
                        println!(
                            "  {:>4}  {:<6} {:<16} = {}",
                            d.line_no,
                            d.kind.label(),
                            d.name,
                            d.value
                        );
                    }
                }
                Err(e) => eprintln!("{}: {e}", path.display()),
            }
        }
        return Ok(());
    }

    if export_env {
        let app = app::App::new(script_dir, cwd)?;
        if let Some(name) = &profile {
            if app.store.profile(name).is_none() {
                eprintln!("没有名为 '{name}' 的 profile。可用的:");
                for p in &app.store.profiles {
                    eprintln!("  {}", p.name);
                }
                std::process::exit(1);
            }
        }
        let out = if let Some(name) = &profile {
            // --profile exports that profile without changing the saved state.
            app.store.export_env_sh_with_profile(
                &app.paths,
                &app.script_dir,
                &app.entries,
                Some(name),
            )?
        } else {
            app.store
                .export_env_sh(&app.paths, &app.script_dir, &app.entries)?
        };
        println!("已生成: {}", out.display());
        if let Some(name) = &profile {
            println!("使用的 profile: {name}");
        }
        println!(
            "如需在 shell 中生效，可手动将以下内容加入 ~/.zshrc 或 ~/.bashrc:\n  source {}",
            launch::shell_quote(&out.display().to_string())
        );
        return Ok(());
    }

    if list {
        let mut all = model::scan_path(&model::path_dirs(
            std::env::var_os("SHSHELF_SYSTEM").is_some(),
        ));
        all.extend(model::scan_script_dir(&script_dir));
        all.sort_by_key(|e| e.name.to_lowercase());
        println!(
            "{:<26} {:<8} {:<6} {:<10} PATH",
            "NAME", "KIND", "PATH?", "SOURCE"
        );
        for e in all {
            println!(
                "{:<26} {:<8} {:<6} {:<10} {}",
                truncate(&e.name, 26),
                e.kind.label(),
                if e.in_path { "✓" } else { "✗" },
                e.source.label(),
                e.path.display()
            );
        }
        return Ok(());
    }

    let mut app = app::App::new(script_dir, cwd)?;
    // Trash older than the retention window is purged automatically; the rest
    // stays restorable from the Trash panel.
    app.sweep_old_trash(30);
    event::run(app)
}

fn default_script_dir() -> PathBuf {
    let from_root = safety::Guard::detect_project_root().join("scripts");
    if from_root.is_dir() {
        return from_root;
    }
    std::env::current_dir()
        .ok()
        .map(|d| d.join("scripts"))
        .unwrap_or_else(|| PathBuf::from("scripts"))
}

fn truncate(s: &str, width: usize) -> String {
    if s.chars().count() <= width {
        return s.to_string();
    }
    let mut out: String = s.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}
