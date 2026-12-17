//! shshelf — a terminal manager for shell scripts, symlinks and environment variables.

use std::path::PathBuf;

mod app;
mod assets;
mod cli;
mod core;
mod event;
mod i18n;
mod launch;
mod model;
mod ops;
mod plugins;
mod rcfile;
mod safety;
mod storage;
mod theme;
mod ui;

use anyhow::Context;

const HELP: &str = "\
shshelf — 个人开发者环境管理器（脚本、命令、环境变量、别名与 Compose）

用法:
  shshelf [选项]
  shshelf <子命令> [参数...]

选项:
  -s, --scripts <DIR>   额外扫描的脚本目录（默认为项目内 scripts/）
  -C, --cwd <DIR>       运行脚本时的工作目录（默认当前目录）
      --list            列出发现的条目与 PATH 状态后退出（不启动 TUI）
      --list-rc         打印解析出的 shell 定义后退出
      --export-env      安全导出工作空间 env.sh（不修改系统 rc 文件）
      --export-fish     安全导出 Fish 格式的 env.fish 与 aliases.fish
      --export-aliases  安全导出工作空间 aliases.sh（不修改系统 rc 文件）
      --profile <NAME>  配合 --export-env/--export-fish：导出指定 profile 而不改变已保存的选择
  -h, --help            显示帮助
  -V, --version         显示版本

说明:
  shshelf 只读取 ~/.zshrc、~/.bashrc 等文件用于展示，绝不修改它们。
  所有写入都在全局工作空间（默认 ../shshelf-workspace，可用 $SHSHELF_WORKSPACE 覆盖）。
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

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = raw_args.first() {
        if cli::is_subcommand(first) {
            return cli::dispatch(first, &raw_args[1..]);
        }
    }

    let mut args = raw_args.into_iter();
    let mut script_dir = default_script_dir();
    let mut cwd: Option<PathBuf> = None;
    let mut list = false;
    let mut list_rc = false;
    let mut export_env = false;
    let mut export_fish = false;
    let mut export_aliases = false;
    let mut profile: Option<String> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}\n{}", cli::subcommand_help());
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
            "--export-fish" => export_fish = true,
            "--export-aliases" => export_aliases = true,
            other => {
                eprintln!("未知参数: {other}\n\n{HELP}\n{}", cli::subcommand_help());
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
            if app.data.profile(name).is_none() {
                eprintln!("没有名为 '{name}' 的 profile。可用的:");
                for p in &app.data.profiles {
                    eprintln!("  {}", p.name);
                }
                std::process::exit(1);
            }
        }
        let out = if let Some(name) = &profile {
            // --profile exports that profile without changing the saved state.
            ops::export_env_sh_with_profile(
                &app.data,
                &app.workspace,
                &app.script_dir,
                &app.entries,
                Some(name),
            )?
        } else {
            ops::export_env_sh(&app.data, &app.workspace, &app.script_dir, &app.entries)?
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

    if export_fish {
        let app = app::App::new(script_dir, cwd)?;
        let env_out = ops::export_env_fish_with_profile(
            &app.data,
            &app.workspace,
            &app.script_dir,
            &app.entries,
            profile.as_deref(),
        )?;
        let al_out = assets::aliases::export_aliases_fish(&app.data, &app.workspace)?;
        println!("已生成: {}", env_out.display());
        println!("已生成: {}", al_out.display());
        println!(
            "如需在 Fish 中生效，可加入 ~/.config/fish/config.fish:\n  source {}\n  source {}",
            launch::shell_quote(&env_out.display().to_string()),
            launch::shell_quote(&al_out.display().to_string())
        );
        return Ok(());
    }

    if export_aliases {
        return cli::dispatch("alias", &["export".to_string()]);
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
                ui::truncate(&e.name, 26),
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
