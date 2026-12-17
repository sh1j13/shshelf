//! CLI subcommands for unified asset management across all five asset types.
//!
//! Hand-rolled parsing (no clap) to keep dependencies minimal and consistent
//! with `main.rs`. Every subcommand loads and saves through [`JsonRepository`]
//! against the active [`Workspace`].

use std::path::PathBuf;

use anyhow::Context;

use crate::assets::{aliases, commands, compose, environment, scripts};
use crate::core::asset::{AssetData, AssetId, AssetType};
use crate::core::health;
use crate::core::keyring;
use crate::core::query::AssetFilter;
use crate::launch::shell_quote;
use crate::plugins;
use crate::storage::Workspace;
use crate::storage::backup;
use crate::storage::index;
use crate::storage::repository::{AssetRepository, JsonRepository, WorkspaceData};
use crate::ui;

const SUBCOMMAND_HELP: &str = "\
子命令（统一资产管理与工作空间）:
  asset     list|show|tag|category|fav|rm   统一管理所有五类资产
  script    import|edit|rm                  托管脚本导入、编辑与删除
  command   sync|check                      索引 PATH 命令、版本与可用性检查
  env       add|set|rm|list                 托管环境变量 CRUD（支持敏感标记与启停）
  alias     add|set|rm|list|export          托管别名 CRUD 与 aliases.sh / aliases.fish 导出
  compose   import|services|up|stop|restart|ps|logs|rm
                                            Docker Compose 项目导入、服务查看与执行
  profile   status|diff|init                Profile 目标/已加载状态、差异比较与 Shell 加载器
  doctor    [--update]                      五类资产统一健康检查
  secret    status|set|get|rm               系统密钥环凭据管理（secret-tool / security）
  plugin    list|run|history                发现、信任确认与执行 shshelf-* 插件
  theme     list|set                        列出或切换内置 TUI 主题
  lang      list|set                        列出或切换界面语言（简体中文 / English）
  workspace status|reindex                  查看全局工作空间状态与重建资产索引
  backup    create|list|preview|restore     手动备份、备份列表、恢复预览与安全恢复
";

pub fn subcommand_help() -> &'static str {
    SUBCOMMAND_HELP
}

/// Returns `true` if `arg` is a recognized subcommand name.
pub fn is_subcommand(arg: &str) -> bool {
    matches!(
        arg,
        "asset"
            | "script"
            | "command"
            | "env"
            | "alias"
            | "compose"
            | "profile"
            | "doctor"
            | "secret"
            | "plugin"
            | "theme"
            | "lang"
            | "workspace"
            | "backup"
    )
}

/// Dispatch a subcommand using the default resolved workspace.
pub fn dispatch(cmd: &str, args: &[String]) -> anyhow::Result<()> {
    let workspace = Workspace::resolve();
    workspace.init()?;
    dispatch_in(&workspace, cmd, args)
}

/// Dispatch a subcommand against an explicit workspace (testable in isolation).
pub fn dispatch_in(workspace: &Workspace, cmd: &str, args: &[String]) -> anyhow::Result<()> {
    match cmd {
        "asset" => cmd_asset(workspace, args),
        "script" => cmd_script(workspace, args),
        "command" => cmd_command(workspace, args),
        "env" => cmd_env(workspace, args),
        "alias" => cmd_alias(workspace, args),
        "compose" => cmd_compose(workspace, args),
        "profile" => cmd_profile(workspace, args),
        "doctor" => cmd_doctor(workspace, args),
        "secret" => cmd_secret(args),
        "plugin" => cmd_plugin(workspace, args),
        "theme" => cmd_theme(workspace, args),
        "lang" => cmd_lang(workspace, args),
        "workspace" => cmd_workspace(workspace, args),
        "backup" => cmd_backup(workspace, args),
        other => anyhow::bail!("未知子命令: {other}\n\n{SUBCOMMAND_HELP}"),
    }
}

fn load_repo(workspace: &Workspace) -> anyhow::Result<(JsonRepository, WorkspaceData)> {
    let repo = JsonRepository::new();
    let data = repo.load(workspace)?;
    Ok((repo, data))
}

fn parse_csv_tags(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn cmd_asset(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf asset list [--type <t>] [--category <c>] [--tag <t>] [--fav] [--managed] [--query <q>]\n  shshelf asset show <id>\n  shshelf asset tag <id> <t1,t2,...>\n  shshelf asset category <id> <category>\n  shshelf asset fav <id> [on|off]\n  shshelf asset rm <id> [--purge]"
            );
            Ok(())
        }
        "list" => {
            let mut filter = AssetFilter::all();
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--type" | "-t" => {
                        let v = rest.get(i + 1).context("--type 需要参数")?;
                        filter.asset_type =
                            Some(v.parse::<AssetType>().map_err(anyhow::Error::msg)?);
                        i += 2;
                    }
                    "--category" | "-c" => {
                        filter.category =
                            Some(rest.get(i + 1).context("--category 需要参数")?.clone());
                        i += 2;
                    }
                    "--tag" => {
                        filter.tag = Some(rest.get(i + 1).context("--tag 需要参数")?.clone());
                        i += 2;
                    }
                    "--fav" => {
                        filter.favorite_only = true;
                        i += 1;
                    }
                    "--managed" => {
                        filter.managed_only = true;
                        i += 1;
                    }
                    "--query" | "-q" => {
                        filter.query = rest.get(i + 1).context("--query 需要参数")?.clone();
                        i += 2;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let items = data.list_assets(&filter);
            if items.is_empty() {
                println!("（没有匹配的资产）");
                return Ok(());
            }
            println!(
                "{:<10} {:<22} {:<10} {:<8} {:<6} ID",
                "TYPE", "NAME", "CATEGORY", "STATUS", "MGD"
            );
            for a in items {
                let fav = if a.favorite { "★" } else { " " };
                println!(
                    "{:<10} {}{:<21} {:<10} {:<8} {:<6} {}",
                    a.asset_type().tag(),
                    fav,
                    ui::truncate(&a.name, 21),
                    ui::truncate(&a.category, 10),
                    a.status.label(),
                    if a.managed { "yes" } else { "no" },
                    a.id
                );
            }
            Ok(())
        }
        "show" => {
            let raw_id = rest.first().context("用法: shshelf asset show <id>")?;
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            let a = data
                .asset(&id)
                .ok_or_else(|| anyhow::anyhow!("找不到资产: {id}"))?;
            println!("ID:       {}", a.id);
            println!("名称:     {}", a.name);
            println!("类型:     {}", a.asset_type().label());
            println!("状态:     {}", a.status.label());
            println!("托管:     {}", if a.managed { "是" } else { "否" });
            println!("收藏:     {}", if a.favorite { "是" } else { "否" });
            if !a.category.is_empty() {
                println!("分类:     {}", a.category);
            }
            if !a.tags.is_empty() {
                println!("标签:     {}", a.tags.join(", "));
            }
            if !a.description.is_empty() {
                println!("说明:     {}", a.description);
            }
            match &a.data {
                AssetData::Script(s) => {
                    println!("路径:     {}", s.file_path.display());
                    if let Some(ref interp) = s.interpreter {
                        println!("解释器:   {interp}");
                    }
                }
                AssetData::Command(c) => {
                    println!("路径:     {}", c.executable_path.display());
                    if let Some(ref v) = c.version {
                        println!("版本:     {v}");
                    }
                }
                AssetData::Environment(e) => {
                    println!("Profile:  {}", e.profile_id);
                    println!("键:       {}", e.key);
                    println!("值:       {}", environment::display_value(e, false));
                    println!("启用:     {}", if e.enabled { "是" } else { "否" });
                    println!("敏感:     {}", if e.secret { "是" } else { "否" });
                }
                AssetData::Alias(al) => {
                    println!("别名:     {}", al.alias_name);
                    println!("命令:     {}", al.command);
                    println!(
                        "Shell:    {}",
                        if al.shell.is_empty() { "sh" } else { &al.shell }
                    );
                    println!("启用:     {}", if al.enabled { "是" } else { "否" });
                }
                AssetData::Compose(c) => {
                    println!("项目目录: {}", c.project_path.display());
                    println!(
                        "服务列表: {}",
                        if c.services.is_empty() {
                            "（无）".to_string()
                        } else {
                            c.services.join(", ")
                        }
                    );
                }
            }
            Ok(())
        }
        "tag" => {
            let raw_id = rest
                .first()
                .context("用法: shshelf asset tag <id> <t1,t2>")?;
            let tags_raw = rest
                .get(1)
                .context("用法: shshelf asset tag <id> <t1,t2>")?;
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            data.set_asset_tags(&id, parse_csv_tags(tags_raw))?;
            repo.save(workspace, &data)?;
            println!("已更新标签: {id}");
            Ok(())
        }
        "category" => {
            let raw_id = rest
                .first()
                .context("用法: shshelf asset category <id> <category>")?;
            let cat = rest
                .get(1)
                .context("用法: shshelf asset category <id> <category>")?;
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            data.set_asset_category(&id, cat)?;
            repo.save(workspace, &data)?;
            println!("已更新分类: {id} -> {cat}");
            Ok(())
        }
        "fav" => {
            let raw_id = rest
                .first()
                .context("用法: shshelf asset fav <id> [on|off]")?;
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            let target = match rest.get(1).map(String::as_str) {
                Some("on") | Some("true") | Some("1") => true,
                Some("off") | Some("false") | Some("0") => false,
                None => {
                    !data
                        .asset(&id)
                        .ok_or_else(|| anyhow::anyhow!("找不到资产: {id}"))?
                        .favorite
                }
                Some(other) => anyhow::bail!("未知收藏状态: {other}（可选 on/off）"),
            };
            let now = data.set_asset_favorite(&id, target)?;
            repo.save(workspace, &data)?;
            println!("{}: {id}", if now { "已收藏" } else { "已取消收藏" });
            Ok(())
        }
        "rm" => {
            let raw_id = rest
                .first()
                .context("用法: shshelf asset rm <id> [--purge]")?;
            let purge = rest.iter().any(|a| a == "--purge");
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            match id.asset_type {
                AssetType::Script => {
                    scripts::delete_script(workspace, &mut data, &id, purge)?;
                }
                AssetType::Compose => {
                    compose::delete_compose_project(workspace, &mut data, &id, purge)?;
                }
                _ => {
                    data.delete_asset(&id)?;
                }
            }
            repo.save(workspace, &data)?;
            println!("已删除资产: {id}");
            Ok(())
        }
        other => anyhow::bail!("未知 asset 子命令: {other}"),
    }
}

fn cmd_script(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf script import <path> [--move] [--as <rel>] [--category <c>] [--tags <t1,t2>]\n  shshelf script edit <id> [--desc <d>] [--category <c>] [--tags <t1,t2>] [--workdir <dir>]\n  shshelf script rm <id> [--purge]"
            );
            Ok(())
        }
        "import" => {
            let src = PathBuf::from(
                rest.first()
                    .context("用法: shshelf script import <path> [--move]")?,
            );
            let mut mode = scripts::ImportMode::Copy;
            let mut target_rel: Option<String> = None;
            let mut category: Option<String> = None;
            let mut tags: Vec<String> = Vec::new();
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--move" => {
                        mode = scripts::ImportMode::Move;
                        i += 1;
                    }
                    "--as" => {
                        target_rel = Some(rest.get(i + 1).context("--as 需要相对路径")?.clone());
                        i += 2;
                    }
                    "--category" | "-c" => {
                        category = Some(rest.get(i + 1).context("--category 需要参数")?.clone());
                        i += 2;
                    }
                    "--tags" => {
                        tags = parse_csv_tags(rest.get(i + 1).context("--tags 需要参数")?);
                        i += 2;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let asset = scripts::import_script(
                workspace,
                &mut data,
                &src,
                mode,
                target_rel.as_deref(),
                category.as_deref(),
                tags,
            )?;
            repo.save(workspace, &data)?;
            println!("已导入托管脚本: {}", asset.id);
            Ok(())
        }
        "edit" => {
            let raw_id = rest.first().context("用法: shshelf script edit <id> ...")?;
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            let mut desc: Option<String> = None;
            let mut cat: Option<String> = None;
            let mut tags: Option<Vec<String>> = None;
            let mut workdir: Option<Option<PathBuf>> = None;
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--desc" => {
                        desc = Some(rest.get(i + 1).context("--desc 需要参数")?.clone());
                        i += 2;
                    }
                    "--category" | "-c" => {
                        cat = Some(rest.get(i + 1).context("--category 需要参数")?.clone());
                        i += 2;
                    }
                    "--tags" => {
                        tags = Some(parse_csv_tags(rest.get(i + 1).context("--tags 需要参数")?));
                        i += 2;
                    }
                    "--workdir" => {
                        let v = rest.get(i + 1).context("--workdir 需要参数")?;
                        workdir = Some(if v.is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(v))
                        });
                        i += 2;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            scripts::edit_script(&mut data, &id, desc, cat, tags, workdir)?;
            repo.save(workspace, &data)?;
            println!("已更新脚本: {id}");
            Ok(())
        }
        "rm" => {
            let raw_id = rest
                .first()
                .context("用法: shshelf script rm <id> [--purge]")?;
            let purge = rest.iter().any(|a| a == "--purge");
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            scripts::delete_script(workspace, &mut data, &id, purge)?;
            repo.save(workspace, &data)?;
            println!(
                "已删除脚本: {id}{}",
                if purge {
                    ""
                } else {
                    "（托管文件已移入回收站）"
                }
            );
            Ok(())
        }
        other => anyhow::bail!("未知 script 子命令: {other}"),
    }
}

fn cmd_command(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf command sync [--system] [--probe-version]\n  shshelf command check <id>"
            );
            Ok(())
        }
        "sync" => {
            let include_system = rest.iter().any(|a| a == "--system");
            let probe_ver = rest.iter().any(|a| a == "--probe-version");
            let mut discovered = commands::discover_commands(include_system);
            if probe_ver {
                for a in &mut discovered {
                    if let AssetData::Command(ref mut c) = a.data {
                        c.version = commands::probe_version(&c.executable_path);
                    }
                }
            }
            let (added, updated) = commands::sync_commands(&mut data, discovered);
            repo.save(workspace, &data)?;
            println!("命令同步完成: 新增 {added}，更新 {updated}");
            Ok(())
        }
        "check" => {
            let raw_id = rest.first().context("用法: shshelf command check <id>")?;
            let id: AssetId = raw_id.parse().map_err(anyhow::Error::msg)?;
            let exists = |name: &str| crate::model::command_exists(name);
            let mut status_label = "";
            let mut version_out: Option<String> = None;
            data.update_asset(&id, |a| {
                let status = commands::check_availability(a, &exists);
                status_label = status.label();
                if let AssetData::Command(ref mut c) = a.data {
                    if status.is_ok() {
                        c.version = commands::probe_version(&c.executable_path);
                        version_out = c.version.clone();
                    }
                }
                Ok(())
            })?;
            repo.save(workspace, &data)?;
            println!("状态: {status_label}");
            if let Some(v) = version_out {
                println!("版本: {v}");
            }
            Ok(())
        }
        other => anyhow::bail!("未知 command 子命令: {other}"),
    }
}

fn cmd_env(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf env add <key> <value> [--profile <p>] [--desc <d>] [--disabled]\n  shshelf env add <key> --secret [--stdin] [--profile <p>] [--desc <d>] [--disabled]\n  shshelf env set <key> [<value>] [--profile <p>] [--desc <d>] [--secret|--no-secret] [--stdin|--prompt] [--enable|--disable]\n  shshelf env rm <key> [--profile <p>]\n  shshelf env list [--profile <p>] [--reveal]"
            );
            Ok(())
        }
        "add" => {
            let key = rest
                .first()
                .context("用法: shshelf env add <key> <value>（敏感变量请使用 --secret，不要在参数中传入明文）")?;
            let mut positional_value: Option<String> = None;
            let mut profile: Option<String> = None;
            let mut desc = String::new();
            let mut secret = false;
            let mut from_stdin = false;
            let mut enabled = true;
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--profile" | "-p" => {
                        profile = Some(rest.get(i + 1).context("--profile 需要参数")?.clone());
                        i += 2;
                    }
                    "--desc" => {
                        desc = rest.get(i + 1).context("--desc 需要参数")?.clone();
                        i += 2;
                    }
                    "--secret" => {
                        secret = true;
                        i += 1;
                    }
                    "--stdin" => {
                        from_stdin = true;
                        i += 1;
                    }
                    "--disabled" => {
                        enabled = false;
                        i += 1;
                    }
                    other if !other.starts_with('-') && positional_value.is_none() => {
                        positional_value = Some(other.to_string());
                        i += 1;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }

            let asset = if secret {
                if positional_value.is_some() {
                    anyhow::bail!(
                        "出于安全考虑，添加敏感环境变量（--secret）禁止通过命令行位置参数传递明文值；请省略值以交互式无回显输入，或使用 --stdin 从管道传入（例如：printf '%s\\n' \"$SECRET\" | shshelf env add {key} --secret --stdin）"
                    );
                }
                let secret_val = if from_stdin {
                    let stdin = std::io::stdin();
                    let mut locked = stdin.lock();
                    crate::core::keyring::read_secret_from_reader(&mut locked)?
                } else {
                    crate::core::keyring::read_secret_interactive(&format!(
                        "请输入敏感环境变量 {key} 的值（输入不会回显）: "
                    ))?
                };
                environment::create_env(
                    &mut data,
                    profile.as_deref(),
                    key,
                    secret_val.expose(),
                    &desc,
                    true,
                    enabled,
                )?
            } else {
                if from_stdin && positional_value.is_some() {
                    anyhow::bail!("不能同时通过位置参数和 --stdin 提供环境变量值");
                }
                let value = if from_stdin {
                    let stdin = std::io::stdin();
                    let mut locked = stdin.lock();
                    let mut raw = String::new();
                    use std::io::BufRead;
                    locked.read_line(&mut raw)?;
                    raw.trim_end_matches(&['\r', '\n'][..]).to_string()
                } else {
                    positional_value.context("用法: shshelf env add <key> <value>")?
                };
                environment::create_env(
                    &mut data,
                    profile.as_deref(),
                    key,
                    &value,
                    &desc,
                    false,
                    enabled,
                )?
            };
            repo.save(workspace, &data)?;
            println!("已添加环境变量: {}", asset.id);
            Ok(())
        }
        "set" => {
            let key = rest.first().context("用法: shshelf env set <key> ...")?;
            let mut positional_value: Option<String> = None;
            let mut profile: Option<String> = None;
            let mut desc: Option<String> = None;
            let mut secret: Option<bool> = None;
            let mut from_stdin = false;
            let mut prompt_secret = false;
            let mut enabled: Option<bool> = None;
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--profile" | "-p" => {
                        profile = Some(rest.get(i + 1).context("--profile 需要参数")?.clone());
                        i += 2;
                    }
                    "--desc" => {
                        desc = Some(rest.get(i + 1).context("--desc 需要参数")?.clone());
                        i += 2;
                    }
                    "--secret" => {
                        secret = Some(true);
                        i += 1;
                    }
                    "--no-secret" => {
                        secret = Some(false);
                        i += 1;
                    }
                    "--stdin" => {
                        from_stdin = true;
                        i += 1;
                    }
                    "--prompt" => {
                        prompt_secret = true;
                        i += 1;
                    }
                    "--enable" => {
                        enabled = Some(true);
                        i += 1;
                    }
                    "--disable" => {
                        enabled = Some(false);
                        i += 1;
                    }
                    other if !other.starts_with('-') && positional_value.is_none() => {
                        positional_value = Some(other.to_string());
                        i += 1;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }

            let target_profile = profile
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("default");
            let existing_is_secret = data
                .asset(&AssetId::environment(target_profile, key))
                .and_then(|a| match &a.data {
                    AssetData::Environment(e) => Some(e.secret),
                    _ => None,
                })
                .unwrap_or(false);
            let effective_secret = secret.unwrap_or(existing_is_secret);

            if effective_secret && positional_value.is_some() {
                anyhow::bail!(
                    "出于安全考虑，设置敏感环境变量的值禁止通过命令行位置参数传递明文；请使用 --stdin 从管道传入，或使用 --prompt 进行交互式无回显输入"
                );
            }
            if from_stdin && positional_value.is_some() {
                anyhow::bail!("不能同时通过位置参数和 --stdin 提供环境变量值");
            }
            if from_stdin && prompt_secret {
                anyhow::bail!("不能同时指定 --stdin 和 --prompt");
            }

            let value = if from_stdin {
                let stdin = std::io::stdin();
                let mut locked = stdin.lock();
                if effective_secret {
                    let s = crate::core::keyring::read_secret_from_reader(&mut locked)?;
                    Some(s.expose().to_string())
                } else {
                    let mut raw = String::new();
                    use std::io::BufRead;
                    locked.read_line(&mut raw)?;
                    Some(raw.trim_end_matches(&['\r', '\n'][..]).to_string())
                }
            } else if prompt_secret {
                let s = crate::core::keyring::read_secret_interactive(&format!(
                    "请输入敏感环境变量 {key} 的新值（输入不会回显）: "
                ))?;
                Some(s.expose().to_string())
            } else {
                positional_value
            };

            let asset = environment::update_env(
                &mut data,
                profile.as_deref(),
                key,
                value,
                desc,
                secret,
                enabled,
            )?;
            repo.save(workspace, &data)?;
            println!("已更新环境变量: {}", asset.id);
            Ok(())
        }
        "rm" => {
            let key = rest
                .first()
                .context("用法: shshelf env rm <key> [--profile <p>]")?;
            let mut profile: Option<String> = None;
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--profile" | "-p" => {
                        profile = Some(rest.get(i + 1).context("--profile 需要参数")?.clone());
                        i += 2;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let removed = environment::delete_env(&mut data, profile.as_deref(), key)?;
            repo.save(workspace, &data)?;
            println!("已删除环境变量: {}", removed.id);
            Ok(())
        }
        "list" => {
            let mut profile: Option<String> = None;
            let mut reveal = false;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--profile" | "-p" => {
                        profile = Some(rest.get(i + 1).context("--profile 需要参数")?.clone());
                        i += 2;
                    }
                    "--reveal" => {
                        reveal = true;
                        i += 1;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let envs = environment::list_envs(&data, profile.as_deref());
            if envs.is_empty() {
                println!("（没有环境变量资产）");
                return Ok(());
            }
            println!(
                "{:<12} {:<22} {:<6} {:<6} VALUE",
                "PROFILE", "KEY", "ON", "SEC"
            );
            for a in envs {
                if let AssetData::Environment(e) = &a.data {
                    println!(
                        "{:<12} {:<22} {:<6} {:<6} {}",
                        ui::truncate(&e.profile_id, 12),
                        ui::truncate(&e.key, 22),
                        if e.enabled { "✓" } else { "✗" },
                        if e.secret { "✓" } else { "-" },
                        environment::display_value(e, reveal)
                    );
                }
            }
            Ok(())
        }
        other => anyhow::bail!("未知 env 子命令: {other}"),
    }
}

fn cmd_alias(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf alias add <name> <command> [--shell <sh|bash|zsh>] [--desc <d>] [--disabled]\n  shshelf alias set <name> [<command>] [--shell <sh|bash|zsh>] [--desc <d>] [--enable|--disable]\n  shshelf alias rm <name> [--shell <sh|bash|zsh>]\n  shshelf alias list\n  shshelf alias export"
            );
            Ok(())
        }
        "add" => {
            let name = rest
                .first()
                .context("用法: shshelf alias add <name> <command>")?;
            let command = rest
                .get(1)
                .context("用法: shshelf alias add <name> <command>")?;
            let mut shell = "sh".to_string();
            let mut desc = String::new();
            let mut enabled = true;
            let mut i = 2;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--shell" => {
                        shell = rest.get(i + 1).context("--shell 需要参数")?.clone();
                        i += 2;
                    }
                    "--desc" => {
                        desc = rest.get(i + 1).context("--desc 需要参数")?.clone();
                        i += 2;
                    }
                    "--disabled" => {
                        enabled = false;
                        i += 1;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let asset = aliases::create_alias(&mut data, &shell, name, command, &desc, enabled)?;
            repo.save(workspace, &data)?;
            println!("已添加别名: {}", asset.id);
            Ok(())
        }
        "set" => {
            let name = rest.first().context("用法: shshelf alias set <name> ...")?;
            let mut i = 1;
            let mut command: Option<String> = None;
            if let Some(next) = rest.get(1) {
                if !next.starts_with("--") {
                    command = Some(next.clone());
                    i = 2;
                }
            }
            let mut shell = "sh".to_string();
            let mut desc: Option<String> = None;
            let mut enabled: Option<bool> = None;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--shell" => {
                        shell = rest.get(i + 1).context("--shell 需要参数")?.clone();
                        i += 2;
                    }
                    "--desc" => {
                        desc = Some(rest.get(i + 1).context("--desc 需要参数")?.clone());
                        i += 2;
                    }
                    "--enable" => {
                        enabled = Some(true);
                        i += 1;
                    }
                    "--disable" => {
                        enabled = Some(false);
                        i += 1;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let asset = aliases::update_alias(&mut data, &shell, name, command, desc, enabled)?;
            repo.save(workspace, &data)?;
            println!("已更新别名: {}", asset.id);
            Ok(())
        }
        "rm" => {
            let name = rest
                .first()
                .context("用法: shshelf alias rm <name> [--shell <sh|bash|zsh>]")?;
            let mut shell = "sh".to_string();
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--shell" => {
                        shell = rest.get(i + 1).context("--shell 需要参数")?.clone();
                        i += 2;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let removed = aliases::delete_alias(&mut data, &shell, name)?;
            repo.save(workspace, &data)?;
            println!("已删除别名: {}", removed.id);
            Ok(())
        }
        "list" => {
            let list = aliases::list_aliases(&data);
            if list.is_empty() {
                println!("（没有别名资产）");
                return Ok(());
            }
            println!("{:<8} {:<16} {:<6} COMMAND", "SHELL", "ALIAS", "ON");
            for a in list {
                if let AssetData::Alias(al) = &a.data {
                    println!(
                        "{:<8} {:<16} {:<6} {}",
                        if al.shell.is_empty() { "sh" } else { &al.shell },
                        ui::truncate(&al.alias_name, 16),
                        if al.enabled { "✓" } else { "✗" },
                        al.command
                    );
                }
            }
            Ok(())
        }
        "export" => {
            let fish = rest.iter().any(|a| a == "--fish");
            if fish {
                let out = aliases::export_aliases_fish(&data, workspace)?;
                println!("已生成: {}", out.display());
                println!(
                    "如需在 Fish 中生效，可加入 ~/.config/fish/config.fish:\n  source {}",
                    shell_quote(&out.display().to_string())
                );
            } else {
                let out = aliases::export_aliases_sh(&data, workspace)?;
                println!("已生成: {}", out.display());
                println!(
                    "如需在 shell 中生效，可手动将以下内容加入 ~/.zshrc 或 ~/.bashrc:\n  source {}",
                    shell_quote(&out.display().to_string())
                );
            }
            Ok(())
        }
        other => anyhow::bail!("未知 alias 子命令: {other}"),
    }
}

fn cmd_compose(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf compose import <dir> [--name <name>] [--category <c>] [--tags <t1,t2>]\n  shshelf compose services <id|name>\n  shshelf compose up|stop|restart|ps|logs <id|name> [extra args...]\n  shshelf compose rm <id|name> [--delete-files]"
            );
            Ok(())
        }
        "import" => {
            let dir = PathBuf::from(
                rest.first()
                    .context("用法: shshelf compose import <dir> [--name <name>]")?,
            );
            let mut name: Option<String> = None;
            let mut category: Option<String> = None;
            let mut tags: Vec<String> = Vec::new();
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--name" | "-n" => {
                        name = Some(rest.get(i + 1).context("--name 需要参数")?.clone());
                        i += 2;
                    }
                    "--category" | "-c" => {
                        category = Some(rest.get(i + 1).context("--category 需要参数")?.clone());
                        i += 2;
                    }
                    "--tags" => {
                        tags = parse_csv_tags(rest.get(i + 1).context("--tags 需要参数")?);
                        i += 2;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let asset = compose::import_compose_project(
                workspace,
                &mut data,
                &dir,
                name.as_deref(),
                category.as_deref(),
                tags,
            )?;
            repo.save(workspace, &data)?;
            println!("已导入 Compose 项目: {}", asset.id);
            if let AssetData::Compose(c) = &asset.data {
                println!(
                    "服务列表: {}",
                    if c.services.is_empty() {
                        "（无）".to_string()
                    } else {
                        c.services.join(", ")
                    }
                );
            }
            Ok(())
        }
        "services" => {
            let target = rest
                .first()
                .context("用法: shshelf compose services <id|name>")?;
            let asset = compose::resolve_compose_asset(&data, target)?;
            if let AssetData::Compose(c) = &asset.data {
                if c.services.is_empty() {
                    println!("（未解析到服务）");
                } else {
                    for s in &c.services {
                        println!("{s}");
                    }
                }
            }
            Ok(())
        }
        "check" => {
            let target = rest
                .first()
                .context("用法: shshelf compose check <id|name>")?;
            let asset = compose::resolve_compose_asset(&data, target)?;
            if let AssetData::Compose(c) = &asset.data {
                let risks = compose::scan_compose_project_risks(c);
                if risks.is_empty() {
                    println!("静态风险检查通过（未发现已知高/中风险配置，非完整安全审计）。");
                } else {
                    println!("静态风险提示（共 {} 项，非完整安全审计）：", risks.len());
                    for r in &risks {
                        println!(
                            "  [{}] {}:{} [{}] {}",
                            r.level.label(),
                            r.file,
                            r.line_no,
                            r.category,
                            r.detail
                        );
                    }
                }
            }
            Ok(())
        }
        "up" | "stop" | "restart" | "ps" | "logs" => {
            let target = rest.first().context(format!(
                "用法: shshelf compose {sub} <id|name> [extra args...]"
            ))?;
            let action = match sub {
                "up" => compose::ComposeAction::Up,
                "stop" => compose::ComposeAction::Stop,
                "restart" => compose::ComposeAction::Restart,
                "ps" => compose::ComposeAction::Ps,
                "logs" => compose::ComposeAction::Logs,
                _ => unreachable!(),
            };
            let asset = compose::resolve_compose_asset(&data, target)?.clone();
            let raw_extra = if rest.len() > 1 { &rest[1..] } else { &[] };
            let mut auto_yes = false;
            let mut extra: Vec<String> = Vec::with_capacity(raw_extra.len());
            for arg in raw_extra {
                if arg == "--yes" || arg == "-y" {
                    auto_yes = true;
                } else {
                    extra.push(arg.clone());
                }
            }

            if action == compose::ComposeAction::Up {
                if let AssetData::Compose(ref c) = asset.data {
                    let risks = compose::scan_compose_project_risks(c);
                    if !risks.is_empty() {
                        eprintln!(
                            "⚠ Compose 静态风险提示（项目 {}，共 {} 项；此为静态提示，非完整安全审计）：",
                            c.project_name,
                            risks.len()
                        );
                        for r in &risks {
                            eprintln!(
                                "  [{}] {}:{} [{}] {}",
                                r.level.label(),
                                r.file,
                                r.line_no,
                                r.category,
                                r.detail
                            );
                        }
                        let has_high = risks.iter().any(|r| r.level.requires_confirmation());
                        if has_high && !auto_yes {
                            use std::io::{IsTerminal, Write};
                            if !std::io::stdin().is_terminal() {
                                anyhow::bail!(
                                    "检测到高风险 Compose 配置，非交互模式拒绝直接启动（确认风险后请追加 --yes）"
                                );
                            }
                            eprint!("检测到高风险配置，仍要执行 docker compose up 吗？[y/N]: ");
                            let _ = std::io::stderr().flush();
                            let mut ans = String::new();
                            std::io::stdin().read_line(&mut ans)?;
                            if !matches!(ans.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                                anyhow::bail!("已取消启动 Compose 项目 '{}'", c.project_name);
                            }
                        }
                    }
                }
            }

            let record = compose::run_compose_action(&asset, action, &extra)?;
            let exit = record.exit_code;
            data.update_asset(&asset.id, |a| {
                a.record_run(record, 10);
                Ok(())
            })?;
            repo.save(workspace, &data)?;
            if let Some(code) = exit {
                if code != 0 {
                    anyhow::bail!("docker compose {sub} 退出码: {code}");
                }
            }
            Ok(())
        }
        "rm" => {
            let target = rest
                .first()
                .context("用法: shshelf compose rm <id|name> [--delete-files]")?;
            let delete_files = rest.iter().any(|a| a == "--delete-files" || a == "--purge");
            let id = compose::resolve_compose_asset(&data, target)?.id.clone();
            compose::delete_compose_project(workspace, &mut data, &id, delete_files)?;
            repo.save(workspace, &data)?;
            println!("已删除 Compose 项目: {id}");
            Ok(())
        }
        other => anyhow::bail!("未知 compose 子命令: {other}"),
    }
}

fn cmd_workspace(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf workspace init\n  shshelf workspace status\n  shshelf workspace reindex"
            );
            Ok(())
        }
        "init" => {
            workspace.init()?;
            let _ = load_repo(workspace)?;
            let (init_sh, init_fish) = crate::ops::export_shell_init(workspace)?;
            println!("✓ 全局工作空间已就绪: {}", workspace.display());
            println!("  资产边界说明:");
            println!(
                "    - Managed（托管）: 导入的脚本、环境变量、别名与 Compose 项目保存在工作空间内"
            );
            println!(
                "    - Indexed（索引）: $PATH 系统命令与 ~/.zshrc 等仅只读索引，绝不复制或修改"
            );
            println!("  Shell 加载器已生成（shshelf 不会自动修改你的 rc 文件）：");
            println!(
                "    Bash / Zsh: source {}",
                shell_quote(&init_sh.display().to_string())
            );
            println!(
                "    Fish:       source {}",
                shell_quote(&init_fish.display().to_string())
            );
            println!("  下一步: 直接运行 `shshelf` 启动 TUI（按 ? 查看帮助，M 换主题，L 切语言）");
            Ok(())
        }
        "status" => {
            let (_, data) = load_repo(workspace)?;
            let idx =
                index::load_index(workspace)?.unwrap_or_else(|| index::AssetIndex::build(&data));
            let backups = backup::list_backups(workspace)?;
            println!("工作空间: {}", workspace.display());
            println!("数据文件: {}", workspace.assets_file().display());
            #[cfg(unix)]
            if let Ok(meta) = std::fs::metadata(workspace.assets_file()) {
                use std::os::unix::fs::PermissionsExt;
                println!("文件权限: {:04o}", meta.permissions().mode() & 0o777);
            }
            println!("Schema:   v{}", data.schema_version);
            println!("资产总数: {}", idx.total_assets);
            for t in AssetType::ALL {
                let n = idx.counts_by_type.get(&t).copied().unwrap_or(0);
                println!("  - {:<8} {}", t.label(), n);
            }
            println!("Profiles: {}", data.profiles.len());
            println!("备份数量: {}", backups.len());
            Ok(())
        }
        "reindex" => {
            let (_, data) = load_repo(workspace)?;
            let idx = index::save_index(workspace, &data)?;
            println!(
                "已重建资产索引: {}（共 {} 项）",
                workspace.index_file().display(),
                idx.total_assets
            );
            Ok(())
        }
        other => anyhow::bail!("未知 workspace 子命令: {other}"),
    }
}

fn cmd_backup(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("--help");
    let rest = if args.is_empty() { &[] } else { &args[1..] };

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf backup create [--label <name>]\n  shshelf backup list\n  shshelf backup preview <id>\n  shshelf backup restore <id> --yes"
            );
            Ok(())
        }
        "create" => {
            // Ensure assets.json exists even on a fresh workspace.
            let _ = load_repo(workspace)?;
            let mut label = "manual".to_string();
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--label" | "-l" => {
                        label = rest.get(i + 1).context("--label 需要参数")?.clone();
                        i += 2;
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let info = backup::create_backup(workspace, &label)?;
            println!("已创建备份: {}", info.id);
            println!("路径:       {}", info.data_file.display());
            if let Some(n) = info.asset_count {
                println!("包含资产:   {n}");
            }
            Ok(())
        }
        "list" => {
            let list = backup::list_backups(workspace)?;
            if list.is_empty() {
                println!("（当前没有备份）");
                return Ok(());
            }
            println!(
                "{:<28} {:<14} {:<8} {:<8} {:<6} SIZE",
                "ID", "LABEL", "SCHEMA", "ASSETS", "VALID"
            );
            for b in list {
                let schema = b
                    .schema_version
                    .map(|v| format!("v{v}"))
                    .unwrap_or_else(|| "-".into());
                let assets = b
                    .asset_count
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".into());
                println!(
                    "{:<28} {:<14} {:<8} {:<8} {:<6} {}",
                    ui::truncate(&b.id, 28),
                    ui::truncate(&b.label, 14),
                    schema,
                    assets,
                    if b.valid { "✓" } else { "✗" },
                    crate::model::human_size(b.size)
                );
            }
            Ok(())
        }
        "preview" => {
            let id = rest.first().context("用法: shshelf backup preview <id>")?;
            let p = backup::preview_restore(workspace, id)?;
            println!("恢复预览: {}", p.backup_id);
            println!(
                "Schema:   v{}{}",
                p.schema_version,
                if p.needs_migration {
                    "（恢复时自动迁移）"
                } else {
                    ""
                }
            );
            println!(
                "资产变化: 备份 {} 项 vs 当前 {} 项（+{} 新增 / -{} 移除 / {} 保留）",
                p.backup_assets, p.current_assets, p.added, p.removed, p.unchanged
            );
            println!(
                "Profiles: 备份 {} 个 vs 当前 {} 个",
                p.backup_profiles, p.current_profiles
            );
            Ok(())
        }
        "restore" => {
            let id = rest
                .first()
                .context("用法: shshelf backup restore <id> --yes")?;
            let confirmed = rest.iter().any(|a| a == "--yes" || a == "-y");
            let p = backup::preview_restore(workspace, id)?;
            if !confirmed {
                println!("恢复预览: {}", p.backup_id);
                println!(
                    "资产变化: 备份 {} 项 vs 当前 {} 项（+{} 新增 / -{} 移除 / {} 保留）",
                    p.backup_assets, p.current_assets, p.added, p.removed, p.unchanged
                );
                anyhow::bail!("请追加 --yes 确认恢复（恢复前会自动备份当前数据）");
            }
            let res = backup::restore_backup(workspace, id)?;
            if let Some(pre) = res.pre_restore_backup_id {
                println!("已自动备份当前状态: {pre}");
            }
            println!(
                "已从 {} 恢复（{} 项资产，{} 个 profile）",
                res.backup_id, res.restored_assets, res.restored_profiles
            );
            Ok(())
        }
        other => anyhow::bail!("未知 backup 子命令: {other}"),
    }
}

fn cmd_profile(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { &[] } else { &args[1..] };

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf profile status\n  shshelf profile check [<profile>]\n  shshelf profile diff <p1> <p2> [--reveal]\n  shshelf profile init\n\n示例:\n  shshelf profile check prod\n  shshelf profile diff dev prod\n  shshelf profile init"
            );
            Ok(())
        }
        "check" => {
            let (_, data) = load_repo(workspace)?;
            let target = rest.first().map(String::as_str);
            let report = environment::check_profile_consistency(&data, target);
            println!(
                "Profile 一致性检查: {}（共 {} 项变量，{} 项 secret:// 引用）",
                report.profile, report.var_count, report.secret_ref_count
            );
            for w in &report.warnings {
                println!("  [WARN] {w}");
            }
            for e in &report.errors {
                println!("  [FAIL] {e}");
            }
            if !report.is_ok() {
                anyhow::bail!(
                    "Profile '{}' 检查发现 {} 项错误",
                    report.profile,
                    report.errors.len()
                );
            }
            println!("  [PASS] Profile 配置一致且无格式错误");
            Ok(())
        }
        "status" => {
            let (_, data) = load_repo(workspace)?;
            let st = environment::profile_sync_status(&data);
            println!(
                "目标 Profile（工作空间保存）: {}",
                st.target.as_deref().unwrap_or("（未激活）")
            );
            println!(
                "当前终端已加载 Profile:       {}",
                st.loaded.as_deref().unwrap_or("（未加载）")
            );
            if st.in_sync() {
                println!("状态: 一致");
            } else {
                println!(
                    "状态: 不一致 — 请在当前终端执行 `source {}`（或 `shshelf-reload`）同步",
                    workspace.init_sh_file().display()
                );
            }
            Ok(())
        }
        "diff" => {
            let left = rest
                .first()
                .context("用法: shshelf profile diff <p1> <p2> [--reveal]")?;
            let right = rest
                .get(1)
                .context("用法: shshelf profile diff <p1> <p2> [--reveal]")?;
            let reveal = rest.iter().any(|a| a == "--reveal");
            let (_, data) = load_repo(workspace)?;
            let diff = environment::diff_profiles(&data, left, right);
            if diff.items.is_empty() {
                println!("两个 profile 均无有效变量。");
                return Ok(());
            }
            println!("对比 profile: {}  vs  {}", diff.left_name, diff.right_name);
            for (key, kind) in &diff.items {
                match kind {
                    environment::DiffKind::OnlyLeft(v) => {
                        let shown = crate::core::secret::mask_if_secret(&v.value, v.secret, reveal);
                        println!("  - {key}={shown}  (仅 {})", diff.left_name);
                    }
                    environment::DiffKind::OnlyRight(v) => {
                        let shown = crate::core::secret::mask_if_secret(&v.value, v.secret, reveal);
                        println!("  + {key}={shown}  (仅 {})", diff.right_name);
                    }
                    environment::DiffKind::Changed {
                        left: lv,
                        right: rv,
                    } => {
                        let ls = crate::core::secret::mask_if_secret(&lv.value, lv.secret, reveal);
                        let rs = crate::core::secret::mask_if_secret(&rv.value, rv.secret, reveal);
                        println!("  ~ {key}: {ls} -> {rs}");
                    }
                    environment::DiffKind::Unchanged(v) => {
                        let shown = crate::core::secret::mask_if_secret(&v.value, v.secret, reveal);
                        println!("    {key}={shown}");
                    }
                }
            }
            Ok(())
        }
        "init" => {
            let (init_sh, init_fish) = crate::ops::export_shell_init(workspace)?;
            println!("已生成 bash/zsh 加载器: {}", init_sh.display());
            println!("已生成 Fish 加载器:     {}", init_fish.display());
            println!(
                "在 ~/.zshrc 或 ~/.bashrc 中添加:\n  source {}",
                shell_quote(&init_sh.display().to_string())
            );
            println!(
                "在 ~/.config/fish/config.fish 中添加:\n  source {}",
                shell_quote(&init_fish.display().to_string())
            );
            Ok(())
        }
        other => anyhow::bail!("未知 profile 子命令: {other}"),
    }
}

fn cmd_doctor(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("用法:\n  shshelf doctor [--update]");
        return Ok(());
    }
    let update = args.iter().any(|a| a == "--update");
    let (repo, mut data) = load_repo(workspace)?;
    let exists = |name: &str| crate::model::command_exists(name);
    let env_checks = health::check_environment(workspace, &data);
    let report = health::run_doctor(&mut data, &exists, update);
    if update {
        repo.save(workspace, &data)?;
    }

    println!("环境与安全诊断:");
    for chk in &env_checks {
        println!("  [{}] {:<12} {}", chk.level.label(), chk.name, chk.detail);
        if let Some(ref tip) = chk.suggestion {
            println!("      建议: {tip}");
        }
    }
    println!();

    println!(
        "健康检查完成: 共 {} 项 — 可用 {} / 警告 {} / 不可用 {}",
        report.total, report.ready, report.warnings, report.unavailable
    );
    for item in &report.items {
        if !item.issues.is_empty() {
            println!(
                "  [{}] {:<8} {} -> {}",
                item.status.label(),
                item.asset_type.tag(),
                item.name,
                item.issues.join("; ")
            );
            for tip in &item.suggestions {
                println!("      建议: {tip}");
            }
        }
    }
    Ok(())
}

fn cmd_secret(args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let backend = keyring::detect_backend();

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf secret status\n  shshelf secret set <key> [--profile <p>] [--stdin]\n  shshelf secret get <key> [--profile <p>]\n  shshelf secret rm <key> [--profile <p>]"
            );
            Ok(())
        }
        "status" => {
            println!("系统密钥环后端: {}", backend.label());
            Ok(())
        }
        "set" => {
            let key = rest
                .first()
                .context("用法: shshelf secret set <key> [--profile <p>] [--stdin]")?;
            let mut profile = environment::DEFAULT_PROFILE.to_string();
            let mut from_stdin = false;
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--profile" | "-p" => {
                        profile = rest.get(i + 1).context("--profile 需要参数")?.clone();
                        i += 2;
                    }
                    "--stdin" => {
                        from_stdin = true;
                        i += 1;
                    }
                    other if !other.starts_with('-') => {
                        anyhow::bail!(
                            "出于安全考虑，禁止通过命令行参数传递明文 Secret。请省略密码值以终端无回显输入，或使用 --stdin 从标准输入读取。"
                        );
                    }
                    other => anyhow::bail!("未知参数: {other}"),
                }
            }
            let secret = if from_stdin {
                let stdin = std::io::stdin();
                let mut locked = stdin.lock();
                keyring::read_secret_from_reader(&mut locked)?
            } else {
                keyring::read_secret_interactive(&format!("请输入 {profile}:{key} 的 Secret 值: "))?
            };
            keyring::store_secret(backend, &profile, key, secret.expose())?;
            println!("已存入系统密钥环: {}:{}", profile, key);
            Ok(())
        }
        "get" => {
            let key = rest
                .first()
                .context("用法: shshelf secret get <key> [--profile <p>]")?;
            let profile = parse_profile_flag(&rest[1..])?;
            let value = keyring::get_secret(backend, &profile, key)?;
            println!("{value}");
            Ok(())
        }
        "rm" => {
            let key = rest
                .first()
                .context("用法: shshelf secret rm <key> [--profile <p>]")?;
            let profile = parse_profile_flag(&rest[1..])?;
            keyring::delete_secret(backend, &profile, key)?;
            println!("已从系统密钥环删除: {}:{}", profile, key);
            Ok(())
        }
        other => anyhow::bail!("未知 secret 子命令: {other}"),
    }
}

fn parse_profile_flag(rest: &[String]) -> anyhow::Result<String> {
    let mut profile = environment::DEFAULT_PROFILE.to_string();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--profile" | "-p" => {
                profile = rest.get(i + 1).context("--profile 需要参数")?.clone();
                i += 2;
            }
            other => anyhow::bail!("未知参数: {other}"),
        }
    }
    Ok(profile)
}

fn cmd_plugin(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[] } else { &args[1..] };

    match sub {
        "-h" | "--help" | "help" => {
            println!(
                "用法:\n  shshelf plugin list\n  shshelf plugin run <name> [--restricted] [--trust|--yes] [--] [args...]\n  shshelf plugin trust <name> [--yes]\n  shshelf plugin untrust <name>\n  shshelf plugin verify <name>\n  shshelf plugin history\n\n说明:\n  --restricted  使用受限沙箱模式执行（Linux Bubblewrap 原型；沙箱不可用时失败关闭，绝不静默降级）\n  --trust       非交互模式下核对后显式信任并运行"
            );
            Ok(())
        }
        "list" => {
            let (_, data) = load_repo(workspace)?;
            let list = plugins::list_plugins(workspace);
            if list.is_empty() {
                println!(
                    "（未发现插件 — 可将可执行文件 shshelf-<name> 放入 {}）",
                    workspace.plugins_dir().display()
                );
                return Ok(());
            }
            println!(
                "{:<16} {:<10} {:<10} {:<14} {:<16} PATH",
                "PLUGIN", "SOURCE", "TRUST", "SHA256", "LAST RUN"
            );
            for p in list {
                let (trust, short_sha) = match plugins::file_sha256_hex(&p.canonical_path) {
                    Ok(h) => {
                        let t = plugins::check_trust(&data, &p, &h).label();
                        let short = h.get(..12).unwrap_or(&h).to_string();
                        (t, short)
                    }
                    Err(_) => ("✗ 不可读", "-".to_string()),
                };
                let last_run = data
                    .plugin_history
                    .iter()
                    .find(|r| r.plugin == p.name)
                    .map(|r| format!("exit={} ({}ms)", r.exit_code, r.duration_ms))
                    .unwrap_or_else(|| "-".to_string());
                println!(
                    "{:<16} {:<10} {:<10} {:<14} {:<16} {}",
                    p.name,
                    p.source,
                    trust,
                    short_sha,
                    last_run,
                    p.canonical_path.display()
                );
            }
            Ok(())
        }
        "run" => {
            let name = rest
                .first()
                .context("用法: shshelf plugin run <name> [--restricted] [--trust|--yes] [args...]")?;
            let mut auto_trust = false;
            let mut exec_mode = plugins::ExecutionMode::Normal;
            let mut idx = 1;
            while idx < rest.len() {
                match rest[idx].as_str() {
                    "--trust" | "--yes" | "-y" => {
                        auto_trust = true;
                        idx += 1;
                    }
                    "--restricted" => {
                        exec_mode = plugins::ExecutionMode::Restricted;
                        idx += 1;
                    }
                    "--" => {
                        idx += 1;
                        break;
                    }
                    _ => break,
                }
            }
            let extra = &rest[idx..];

            let (repo, mut data) = load_repo(workspace)?;
            let plugin = plugins::find_plugin(workspace, name)?;
            let current_hash = plugins::file_sha256_hex(&plugin.canonical_path)?;
            let trust = plugins::check_trust(&data, &plugin, &current_hash);

            match &trust {
                plugins::TrustStatus::Trusted => {}
                plugins::TrustStatus::Untrusted | plugins::TrustStatus::Changed { .. } => {
                    eprintln!("⚠ 插件安全提示（插件将以当前用户的完整权限运行）：");
                    eprintln!("  名称:    {}", plugin.name);
                    eprintln!("  来源:    {}", plugin.source);
                    eprintln!("  路径:    {}", plugin.canonical_path.display());
                    eprintln!("  SHA-256: {}", current_hash);
                    if let plugins::TrustStatus::Changed {
                        prev_path,
                        prev_sha256,
                    } = &trust
                    {
                        eprintln!("  注意:    该插件自上次信任后已发生变化！");
                        if prev_path != &plugin.canonical_path {
                            eprintln!("  原路径:  {}", prev_path.display());
                        }
                        if prev_sha256 != &current_hash {
                            eprintln!("  原摘要:  {}", prev_sha256);
                        }
                    }

                    if !auto_trust {
                        use std::io::{IsTerminal, Write};
                        if !std::io::stdin().is_terminal() {
                            anyhow::bail!(
                                "拒绝在非交互模式下运行未信任插件 '{}'（核对路径与摘要后请追加 --trust 确认）",
                                plugin.name
                            );
                        }
                        eprint!("确认信任并运行该插件吗？[y/N]: ");
                        let _ = std::io::stderr().flush();
                        let mut answer = String::new();
                        std::io::stdin().read_line(&mut answer)?;
                        let ok = matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes");
                        if !ok {
                            anyhow::bail!("已取消运行插件 '{}'", plugin.name);
                        }
                    }
                    plugins::record_trust(&mut data, &plugin, &current_hash);
                    repo.save(workspace, &data)?;
                }
            }

            let rec = plugins::run_verified_plugin_with_mode(
                workspace,
                &plugin,
                &current_hash,
                extra,
                exec_mode,
            )?;
            let code = rec.exit_code;
            plugins::record_run(&mut data, rec);
            repo.save(workspace, &data)?;
            if code != 0 {
                anyhow::bail!("插件 '{name}' 退出码: {code}");
            }
            Ok(())
        }
        "trust" => {
            let name = rest
                .first()
                .context("用法: shshelf plugin trust <name> [--yes]")?;
            let auto_yes = rest[1..].iter().any(|a| a == "--yes" || a == "-y");
            let (repo, mut data) = load_repo(workspace)?;
            let plugin = plugins::find_plugin(workspace, name)?;
            let current_hash = plugins::file_sha256_hex(&plugin.canonical_path)?;

            eprintln!("插件信任核对：");
            eprintln!("  名称:    {}", plugin.name);
            eprintln!("  来源:    {}", plugin.source);
            eprintln!("  路径:    {}", plugin.canonical_path.display());
            eprintln!("  SHA-256: {}", current_hash);

            if !auto_yes {
                use std::io::{IsTerminal, Write};
                if !std::io::stdin().is_terminal() {
                    anyhow::bail!(
                        "非交互模式下信任插件 '{}' 请核对路径与摘要后追加 --yes",
                        plugin.name
                    );
                }
                eprint!("确认信任该插件吗？[y/N]: ");
                let _ = std::io::stderr().flush();
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    anyhow::bail!("已取消信任插件 '{}'", plugin.name);
                }
            }

            plugins::record_trust(&mut data, &plugin, &current_hash);
            repo.save(workspace, &data)?;
            println!("已信任插件: {} ({})", plugin.name, current_hash);
            Ok(())
        }
        "untrust" => {
            let name = rest
                .first()
                .context("用法: shshelf plugin untrust <name>")?;
            let (repo, mut data) = load_repo(workspace)?;
            if plugins::revoke_trust(&mut data, name) {
                repo.save(workspace, &data)?;
                println!("已撤销插件信任: {name}");
            } else {
                println!("插件 '{name}' 当前不在信任列表中");
            }
            Ok(())
        }
        "verify" => {
            let name = rest.first().context("用法: shshelf plugin verify <name>")?;
            let (_, data) = load_repo(workspace)?;
            let plugin = plugins::find_plugin(workspace, name)?;
            let current_hash = plugins::file_sha256_hex(&plugin.canonical_path)?;
            let status = plugins::check_trust(&data, &plugin, &current_hash);

            println!("插件校验结果:");
            println!("  名称:     {}", plugin.name);
            println!("  来源:     {}", plugin.source);
            println!("  入口路径: {}", plugin.path.display());
            println!("  规范路径: {}", plugin.canonical_path.display());
            println!("  SHA-256:  {}", current_hash);
            println!("  信任状态: {}", status.label());
            println!("  签名状态: 未签名（仅 SHA-256 内容校验）");
            if plugins::is_world_writable(&plugin.canonical_path) {
                println!("  权限告警: ⚠ 文件具有全局可写权限（o+w），执行前将被拒绝");
            }
            if let Some(m) = plugins::load_plugin_manifest(&plugin.canonical_path) {
                println!("  清单元数据（仅供参考，不代表数字签名）:");
                if !m.version.is_empty() {
                    println!("    版本: {}", m.version);
                }
                if !m.author.is_empty() {
                    println!("    作者: {}", m.author);
                }
                if !m.source.is_empty() {
                    println!("    来源: {}", m.source);
                }
                if !m.required_permissions.is_empty() {
                    println!("    声明权限: {}", m.required_permissions.join(", "));
                }
            }
            if let plugins::TrustStatus::Changed {
                prev_path,
                prev_sha256,
            } = status
            {
                println!("  原路径:   {}", prev_path.display());
                println!("  原摘要:   {}", prev_sha256);
                anyhow::bail!(
                    "插件 '{}' 的路径或内容已发生变化，已拒绝视为可信（核对后可重新执行 `shshelf plugin trust {}`）",
                    plugin.name,
                    plugin.name
                );
            }
            Ok(())
        }
        "history" => {
            let (_, data) = load_repo(workspace)?;
            if data.plugin_history.is_empty() {
                println!("（暂无插件执行历史）");
                return Ok(());
            }
            println!(
                "{:<16} {:<10} {:<6} {:<8} PATH",
                "PLUGIN", "SOURCE", "EXIT", "MS"
            );
            for rec in data.plugin_history.iter().take(20) {
                println!(
                    "{:<16} {:<10} {:<6} {:<8} {}",
                    rec.plugin,
                    rec.source,
                    rec.exit_code,
                    rec.duration_ms,
                    rec.path.display()
                );
            }
            Ok(())
        }
        other => anyhow::bail!("未知 plugin 子命令: {other}"),
    }
}

fn cmd_theme(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!("用法:\n  shshelf theme list\n  shshelf theme set <name>");
            Ok(())
        }
        "list" => {
            let active = crate::theme::Theme::resolve(&data.theme);
            println!("内置主题（TUI 内按 M 可循环切换，也可设置 $SHSHELF_THEME）：");
            for t in crate::theme::ALL {
                let mark = if t.id == active.id { "●" } else { " " };
                println!("  {mark} {:<18} {}", t.id, t.label);
            }
            Ok(())
        }
        "set" => {
            let name = rest.first().context("用法: shshelf theme set <name>")?;
            let chosen = crate::theme::Theme::by_name(name).ok_or_else(|| {
                let valid: Vec<&str> = crate::theme::ALL.iter().map(|t| t.id).collect();
                anyhow::anyhow!("未知主题: {name}（可选: {}）", valid.join(", "))
            })?;
            data.theme = chosen.id.to_string();
            repo.save(workspace, &data)?;
            println!("已设置主题: {} ({})", chosen.label, chosen.id);
            Ok(())
        }
        other => anyhow::bail!("未知 theme 子命令: {other}"),
    }
}

fn cmd_lang(workspace: &Workspace, args: &[String]) -> anyhow::Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let (repo, mut data) = load_repo(workspace)?;

    match sub {
        "-h" | "--help" | "help" => {
            println!("用法:\n  shshelf lang list\n  shshelf lang set <zh|en>");
            Ok(())
        }
        "list" => {
            let active = crate::i18n::Lang::resolve(&data.lang);
            println!("可选语言（TUI 内按 L 可快速切换，也可设置 $SHSHELF_LANG）：");
            for l in crate::i18n::Lang::ALL {
                let mark = if l == active { "●" } else { " " };
                println!("  {mark} {:<6} {}", l.id(), l.label());
            }
            Ok(())
        }
        "set" => {
            let name = rest.first().context("用法: shshelf lang set <zh|en>")?;
            let chosen = crate::i18n::Lang::by_name(name)
                .ok_or_else(|| anyhow::anyhow!("不支持的语言: {name}（可选: zh, en）"))?;
            data.lang = chosen.id().to_string();
            repo.save(workspace, &data)?;
            println!("已设置语言: {} ({})", chosen.label(), chosen.id());
            Ok(())
        }
        other => anyhow::bail!("未知 lang 子命令: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempCli {
        ws: Workspace,
        ext: PathBuf,
    }

    impl TempCli {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let base =
                std::env::temp_dir().join(format!("shshelf-cli-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let ws = Workspace::at(base.join("ws"));
            ws.init().unwrap();
            let ext = base.join("ext");
            std::fs::create_dir_all(&ext).unwrap();
            Self { ws, ext }
        }
    }

    impl Drop for TempCli {
        fn drop(&mut self) {
            if let Some(parent) = self.ws.root().parent() {
                let _ = std::fs::remove_dir_all(parent);
            }
        }
    }

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn cli_end_to_end_across_script_env_alias_compose_and_asset() {
        let env = TempCli::new("e2e");

        // 1. Script import
        let script = env.ext.join("deploy.sh");
        std::fs::write(&script, "#!/usr/bin/env bash\n# 部署脚本\necho deploy\n").unwrap();
        dispatch_in(
            &env.ws,
            "script",
            &s(&[
                "import",
                &script.display().to_string(),
                "--category",
                "ops",
                "--tags",
                "deploy,ci",
            ]),
        )
        .unwrap();

        // 2. Env add + set (non-secret positional works; --secret rejects positional plaintext)
        let err = dispatch_in(
            &env.ws,
            "env",
            &s(&[
                "add",
                "DB_PASS",
                "topsecret-should-not-leak",
                "--profile",
                "prod",
                "--secret",
            ]),
        )
        .unwrap_err();
        assert!(!err.to_string().contains("topsecret-should-not-leak"));

        dispatch_in(
            &env.ws,
            "env",
            &s(&["add", "APP_MODE", "production", "--profile", "prod"]),
        )
        .unwrap();
        dispatch_in(
            &env.ws,
            "env",
            &s(&[
                "set",
                "APP_MODE",
                "--profile",
                "prod",
                "--secret",
                "--disable",
            ]),
        )
        .unwrap();
        // Once marked secret, passing a positional plaintext value via `env set` is also rejected.
        let set_err = dispatch_in(
            &env.ws,
            "env",
            &s(&["set", "APP_MODE", "leaked-secret", "--profile", "prod"]),
        )
        .unwrap_err();
        assert!(!set_err.to_string().contains("leaked-secret"));

        // 3. Alias add + export
        dispatch_in(
            &env.ws,
            "alias",
            &s(&["add", "gs", "git status", "--shell", "zsh"]),
        )
        .unwrap();
        dispatch_in(&env.ws, "alias", &s(&["export"])).unwrap();
        assert!(env.ws.aliases_sh_file().is_file());

        // 4. Compose import + services
        let comp = env.ext.join("stack");
        std::fs::create_dir_all(&comp).unwrap();
        std::fs::write(
            comp.join("compose.yaml"),
            "services:\n  web:\n    image: nginx\n  db:\n    image: postgres\n",
        )
        .unwrap();
        dispatch_in(
            &env.ws,
            "compose",
            &s(&["import", &comp.display().to_string(), "--category", "infra"]),
        )
        .unwrap();
        dispatch_in(&env.ws, "compose", &s(&["services", "stack"])).unwrap();

        // 5. Unified asset metadata + query via repository
        let (_, data) = load_repo(&env.ws).unwrap();
        assert_eq!(data.list_assets(&AssetFilter::all()).len(), 4);
        assert_eq!(
            data.list_assets(&AssetFilter::of_type(AssetType::Script))
                .len(),
            1
        );
        assert_eq!(
            data.list_assets(&AssetFilter::of_type(AssetType::Environment))
                .len(),
            1
        );
        assert_eq!(
            data.list_assets(&AssetFilter::of_type(AssetType::Alias))
                .len(),
            1
        );
        assert_eq!(
            data.list_assets(&AssetFilter::of_type(AssetType::Compose))
                .len(),
            1
        );

        // Toggle favorite via unified `asset fav`
        dispatch_in(&env.ws, "asset", &s(&["fav", "alias:zsh:gs", "on"])).unwrap();
        let (_, data2) = load_repo(&env.ws).unwrap();
        assert!(data2.asset(&AssetId::alias("zsh", "gs")).unwrap().favorite);

        // 6. Workspace status/reindex + backup create/list/preview/restore
        dispatch_in(&env.ws, "workspace", &s(&["status"])).unwrap();
        dispatch_in(&env.ws, "workspace", &s(&["reindex"])).unwrap();
        assert!(env.ws.index_file().is_file());

        dispatch_in(&env.ws, "backup", &s(&["create", "--label", "e2e"])).unwrap();
        let snaps = backup::list_backups(&env.ws).unwrap();
        assert_eq!(snaps.len(), 1);
        let snap_id = snaps[0].id.clone();

        // Remove alias, then restore from backup.
        dispatch_in(&env.ws, "alias", &s(&["rm", "gs", "--shell", "zsh"])).unwrap();
        dispatch_in(&env.ws, "backup", &s(&["preview", &snap_id])).unwrap();
        assert!(dispatch_in(&env.ws, "backup", &s(&["restore", &snap_id])).is_err());
        dispatch_in(&env.ws, "backup", &s(&["restore", &snap_id, "--yes"])).unwrap();

        let (_, restored) = load_repo(&env.ws).unwrap();
        assert!(restored.asset(&AssetId::alias("zsh", "gs")).is_some());
    }
}
