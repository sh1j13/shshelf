//! Unified health check (`doctor`) across all five asset types.
//!
//! Uses an injected [`crate::model::Exists`] predicate so tests never depend on
//! the host's `$PATH`.

use crate::core::asset::{
    Asset, AssetData, AssetId, AssetStatus, AssetType, is_valid_alias_name, normalize_alias_shell,
};
use crate::model::{Exists, check_health, is_executable, is_valid_env_key};
use crate::storage::Workspace;
use crate::storage::repository::WorkspaceData;

/// Severity level for environment and security diagnostic checks (`doctor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckLevel {
    Pass,
    Warn,
    Fail,
    Skip,
}

impl CheckLevel {
    pub fn label(self) -> &'static str {
        match self {
            CheckLevel::Pass => "PASS",
            CheckLevel::Warn => "WARN",
            CheckLevel::Fail => "FAIL",
            CheckLevel::Skip => "SKIP",
        }
    }
}

/// Single environment or security diagnostic item produced by `check_environment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvCheck {
    pub level: CheckLevel,
    pub name: &'static str,
    pub detail: String,
    pub suggestion: Option<String>,
}

/// Run comprehensive read-only environment and security diagnostics across all
/// six domains: Workspace, Profile, Shell Integration, Secret, Plugin, and Compose.
///
/// Strictly read-only: never modifies user files or shell rc files, and never
/// outputs secret plaintext values.
pub fn check_environment(workspace: &Workspace, data: &WorkspaceData) -> Vec<EnvCheck> {
    let mut checks = Vec::new();

    // 1. Runtime & Workspace
    checks.push(EnvCheck {
        level: CheckLevel::Pass,
        name: "runtime",
        detail: format!(
            "shshelf v{} ({}/{})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        suggestion: None,
    });

    let assets_file = workspace.assets_file();
    if !assets_file.is_file() {
        checks.push(EnvCheck {
            level: CheckLevel::Warn,
            name: "workspace",
            detail: format!("工作空间数据文件尚未创建: {}", assets_file.display()),
            suggestion: Some("运行 `shshelf workspace init` 初始化工作空间".to_string()),
        });
    } else {
        let mut leftovers = Vec::new();
        for dir in [workspace.store_dir(), workspace.compose_dir()] {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with(".tmp-") || name.starts_with(".staging-") {
                        leftovers.push(entry.path().display().to_string());
                    }
                }
            }
        }
        if leftovers.is_empty() {
            checks.push(EnvCheck {
                level: CheckLevel::Pass,
                name: "workspace",
                detail: format!(
                    "工作空间正常（无残留临时/暂存文件）: {}",
                    workspace.root().display()
                ),
                suggestion: None,
            });
        } else {
            checks.push(EnvCheck {
                level: CheckLevel::Warn,
                name: "workspace",
                detail: format!("检测到 {} 个未清理的临时/暂存文件", leftovers.len()),
                suggestion: Some(
                    "检查是否存在异常中断写入，确认无误后手动清理残留 .tmp-/.staging- 文件"
                        .to_string(),
                ),
            });
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut loose_files = Vec::new();
            for path in [
                assets_file,
                workspace.env_sh_file(),
                workspace.env_fish_file(),
            ] {
                if let Ok(meta) = std::fs::metadata(&path) {
                    let mode = meta.permissions().mode() & 0o777;
                    if mode & 0o077 != 0 {
                        loose_files.push(format!("{} ({:04o})", path.display(), mode));
                    }
                }
            }
            if loose_files.is_empty() {
                checks.push(EnvCheck {
                    level: CheckLevel::Pass,
                    name: "permissions",
                    detail: "敏感数据文件权限正常（仅属主可读写 0600）".to_string(),
                    suggestion: None,
                });
            } else {
                checks.push(EnvCheck {
                    level: CheckLevel::Warn,
                    name: "permissions",
                    detail: format!("以下敏感文件权限过宽: {}", loose_files.join(", ")),
                    suggestion: Some("建议执行 `chmod 600` 收紧权限，或重新保存配置".to_string()),
                });
            }
        }
        #[cfg(not(unix))]
        {
            checks.push(EnvCheck {
                level: CheckLevel::Skip,
                name: "permissions",
                detail: "当前平台跳过 POSIX 0600 权限位检查".to_string(),
                suggestion: None,
            });
        }
    }

    // 2. Profile consistency
    let sync = crate::assets::environment::profile_sync_status(data);
    let missing_active = sync
        .target
        .as_deref()
        .map(|name| {
            !data.profiles.iter().any(|p| p.name == name)
                && crate::assets::environment::list_envs(data, Some(name)).is_empty()
        })
        .unwrap_or(false);
    if missing_active {
        checks.push(EnvCheck {
            level: CheckLevel::Fail,
            name: "profile",
            detail: format!(
                "当前激活的 Profile '{}' 不存在或为空",
                sync.target.as_deref().unwrap_or("")
            ),
            suggestion: Some("运行 `shshelf profile status` 检查并切换到有效 Profile".to_string()),
        });
    } else if !sync.in_sync() {
        checks.push(EnvCheck {
            level: CheckLevel::Warn,
            name: "profile",
            detail: format!(
                "目标 Profile ({}) 与当前终端已加载 Profile ({}) 不一致",
                sync.target.as_deref().unwrap_or("未激活"),
                sync.loaded.as_deref().unwrap_or("未加载")
            ),
            suggestion: Some(
                "在当前终端执行 `shshelf-reload` 或重新 `source` init.sh/init.fish".to_string(),
            ),
        });
    } else {
        checks.push(EnvCheck {
            level: CheckLevel::Pass,
            name: "profile",
            detail: format!(
                "Profile 状态一致（当前: {}）",
                sync.target.as_deref().unwrap_or("默认/未激活")
            ),
            suggestion: None,
        });
    }

    // 3. Shell integration (strictly read-only inspection)
    match std::env::var("SHELL") {
        Ok(sh) if !sh.trim().is_empty() => {
            checks.push(EnvCheck {
                level: CheckLevel::Pass,
                name: "shell",
                detail: format!("$SHELL = {sh}"),
                suggestion: None,
            });
            let init_exists =
                workspace.init_sh_file().is_file() || workspace.init_fish_file().is_file();
            if !init_exists {
                checks.push(EnvCheck {
                    level: CheckLevel::Skip,
                    name: "shell-loader",
                    detail: "尚未生成 Shell 统一加载器（init.sh / init.fish）".to_string(),
                    suggestion: Some(
                        "如需 Shell 集成，运行 `shshelf profile init` 生成加载器".to_string(),
                    ),
                });
            } else {
                checks.push(EnvCheck {
                    level: CheckLevel::Pass,
                    name: "shell-loader",
                    detail: "已生成 Shell 加载器文件（init.sh / init.fish）".to_string(),
                    suggestion: None,
                });
            }
        }
        _ => checks.push(EnvCheck {
            level: CheckLevel::Skip,
            name: "shell",
            detail: "未检测到 $SHELL 环境变量".to_string(),
            suggestion: Some(
                "如需 Shell 集成，可运行 `shshelf profile init` 生成加载器".to_string(),
            ),
        }),
    }

    // 4. Secret keyring & secret:// reference validation (never prints secret values)
    let backend = crate::core::keyring::detect_backend();
    if backend.is_available() {
        checks.push(EnvCheck {
            level: CheckLevel::Pass,
            name: "keyring",
            detail: format!("系统密钥环可用: {}", backend.label()),
            suggestion: None,
        });
    } else {
        checks.push(EnvCheck {
            level: CheckLevel::Skip,
            name: "keyring",
            detail: format!("系统密钥环不可用: {}", backend.label()),
            suggestion: Some(
                "如需使用 secret:// 凭据引用，Linux 请安装 libsecret-tools (secret-tool)"
                    .to_string(),
            ),
        });
    }

    let mut total_secret_refs = 0usize;
    let mut bad_secret_refs = Vec::new();
    for a in data.assets.values() {
        if let AssetData::Environment(e) = &a.data {
            if e.value.trim().starts_with("secret://") {
                total_secret_refs += 1;
                if crate::core::secret::parse_secret_ref(&e.value, &e.profile_id).is_none() {
                    bad_secret_refs.push(format!("{}:{}", e.profile_id, e.key));
                }
            }
        }
    }
    for p in &data.profiles {
        for v in &p.vars {
            if v.value.trim().starts_with("secret://") {
                total_secret_refs += 1;
                if crate::core::secret::parse_secret_ref(&v.value, &p.name).is_none() {
                    bad_secret_refs.push(format!("{}:{}", p.name, v.key));
                }
            }
        }
    }
    if !bad_secret_refs.is_empty() {
        checks.push(EnvCheck {
            level: CheckLevel::Fail,
            name: "secret-refs",
            detail: format!(
                "存在格式非法的 secret:// 引用: {}",
                bad_secret_refs.join(", ")
            ),
            suggestion: Some(
                "secret:// 引用格式应为 `secret://<key>` 或 `secret://<profile>:<key>`".to_string(),
            ),
        });
    } else if total_secret_refs > 0 && !backend.is_available() {
        checks.push(EnvCheck {
            level: CheckLevel::Warn,
            name: "secret-refs",
            detail: format!(
                "配置了 {} 个 secret:// 引用，但当前环境系统密钥环不可用",
                total_secret_refs
            ),
            suggestion: Some(
                "安装并解锁系统密钥环（Linux: secret-tool / macOS: Keychain）".to_string(),
            ),
        });
    } else {
        checks.push(EnvCheck {
            level: CheckLevel::Pass,
            name: "secret-refs",
            detail: if total_secret_refs == 0 {
                "未配置 secret:// 引用（无格式异常）".to_string()
            } else {
                format!("{} 个 secret:// 引用格式合法", total_secret_refs)
            },
            suggestion: None,
        });
    }

    // 5. Trusted plugins integrity & permissions
    if data.trusted_plugins.is_empty() {
        checks.push(EnvCheck {
            level: CheckLevel::Pass,
            name: "plugins",
            detail: "尚未记录已信任插件".to_string(),
            suggestion: None,
        });
    } else {
        let mut issues = Vec::new();
        for (name, rec) in &data.trusted_plugins {
            if crate::plugins::is_world_writable(&rec.canonical_path) {
                issues.push(format!("{name} (全局可写 o+w)"));
            }
            match crate::plugins::file_sha256_hex(&rec.canonical_path) {
                Ok(hash) if hash == rec.sha256 => {}
                Ok(_) => issues.push(format!("{name} (SHA-256 已变更)")),
                Err(_) => issues.push(format!("{name} (文件缺失或不可读)")),
            }
        }
        if issues.is_empty() {
            checks.push(EnvCheck {
                level: CheckLevel::Pass,
                name: "plugins",
                detail: format!("{} 个已信任插件校验通过", data.trusted_plugins.len()),
                suggestion: None,
            });
        } else {
            checks.push(EnvCheck {
                level: CheckLevel::Warn,
                name: "plugins",
                detail: format!("插件安全/完整性异常: {}", issues.join(", ")),
                suggestion: Some(
                    "请执行 `shshelf plugin verify <name>` 核对或 `shshelf plugin untrust <name>` 撤销信任"
                        .to_string(),
                ),
            });
        }
    }

    // 6. Compose projects YAML & risk summary
    let compose_assets: Vec<_> = data
        .assets
        .values()
        .filter_map(|a| match &a.data {
            AssetData::Compose(c) => Some(c),
            _ => None,
        })
        .collect();
    if compose_assets.is_empty() {
        checks.push(EnvCheck {
            level: CheckLevel::Skip,
            name: "compose",
            detail: "工作空间中尚未纳管 Compose 项目".to_string(),
            suggestion: None,
        });
    } else {
        let mut parse_errors = 0usize;
        let mut high_risks = 0usize;
        for c in &compose_assets {
            for r in crate::assets::compose::scan_compose_project_risks(c) {
                if r.category == "yaml-parse-error" {
                    parse_errors += 1;
                } else if r.level.requires_confirmation() {
                    high_risks += 1;
                }
            }
        }
        if parse_errors > 0 {
            checks.push(EnvCheck {
                level: CheckLevel::Fail,
                name: "compose",
                detail: format!("{} 个 Compose 配置文件存在 YAML 解析错误", parse_errors),
                suggestion: Some(
                    "运行 `shshelf compose check <name>` 查看具体解析错误".to_string(),
                ),
            });
        } else if high_risks > 0 {
            checks.push(EnvCheck {
                level: CheckLevel::Warn,
                name: "compose",
                detail: format!(
                    "{} 个 Compose 项目中检测到 {} 项 HIGH/CRITICAL 风险配置",
                    compose_assets.len(),
                    high_risks
                ),
                suggestion: Some("运行 `shshelf compose check <name>` 逐项核对风险".to_string()),
            });
        } else {
            checks.push(EnvCheck {
                level: CheckLevel::Pass,
                name: "compose",
                detail: format!(
                    "{} 个 Compose 项目解析正常且无高风险项",
                    compose_assets.len()
                ),
                suggestion: None,
            });
        }
    }

    checks
}

/// Diagnostic result for a single asset, including actionable remediation hints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetCheck {
    pub id: AssetId,
    pub name: String,
    pub asset_type: AssetType,
    pub status: AssetStatus,
    pub issues: Vec<String>,
    pub suggestions: Vec<String>,
}

/// Summary report across all checked assets.
#[derive(Debug, Clone, Default)]
pub struct DoctorReport {
    pub total: usize,
    pub ready: usize,
    pub warnings: usize,
    pub unavailable: usize,
    pub items: Vec<AssetCheck>,
}

/// Check a single asset against its type-specific health rules.
pub fn check_asset(asset: &Asset, exists: &dyn Exists) -> AssetCheck {
    let mut issues = Vec::new();
    let mut suggestions = Vec::new();
    let status = match &asset.data {
        AssetData::Script(s) => {
            if !s.file_path.is_file() {
                issues.push(format!("脚本文件不存在: {}", s.file_path.display()));
                suggestions.push(format!(
                    "手动检查路径或执行 `shshelf asset rm {}` 清理失效记录",
                    asset.id
                ));
                AssetStatus::Unavailable
            } else {
                let exec = std::fs::metadata(&s.file_path)
                    .map(|m| is_executable(&m))
                    .unwrap_or(false);
                let h = check_health(&s.file_path, exec, exists);
                if h.not_executable {
                    issues.push("缺少执行权限（chmod u+x）".to_string());
                    suggestions
                        .push("可在 TUI 中选中该脚本按 X 一键修复（仅添加属主执行位）".to_string());
                }
                if let Some(ref interp) = h.missing_interpreter {
                    issues.push(format!("缺少解释器: {interp}"));
                    suggestions.push(format!("手动安装解释器 `{interp}` 或修改脚本 shebang"));
                }
                if !h.missing_deps.is_empty() {
                    issues.push(format!("缺少依赖命令: {}", h.missing_deps.join(", ")));
                    suggestions.push(format!("手动安装依赖: {}", h.missing_deps.join(", ")));
                }
                if issues.is_empty() {
                    AssetStatus::Ready
                } else {
                    AssetStatus::Warning
                }
            }
        }
        AssetData::Command(c) => {
            let file_ok = c.executable_path.is_file()
                && std::fs::metadata(&c.executable_path)
                    .map(|m| is_executable(&m))
                    .unwrap_or(false);
            if file_ok || exists.exists(&asset.name) {
                AssetStatus::Ready
            } else {
                issues.push(format!("命令不可用: {}", c.executable_path.display()));
                suggestions.push(
                    "手动确认对应软件包是否仍安装，或运行 `shshelf command sync` 刷新索引"
                        .to_string(),
                );
                AssetStatus::Unavailable
            }
        }
        AssetData::Environment(e) => {
            if !is_valid_env_key(&e.key) {
                issues.push(format!("无效的环境变量名: {}", e.key));
                suggestions.push(
                    "变量名需符合 POSIX 规范（字母/下划线开头，仅含字母数字下划线）".to_string(),
                );
                AssetStatus::Unavailable
            } else if !e.enabled {
                issues.push("已停用".to_string());
                suggestions.push(format!(
                    "如需启用，运行 `shshelf env set {} --profile {} --enable`",
                    e.key, e.profile_id
                ));
                AssetStatus::Warning
            } else {
                AssetStatus::Ready
            }
        }
        AssetData::Alias(al) => {
            if !is_valid_alias_name(&al.alias_name) {
                issues.push(format!("无效的别名名称: {}", al.alias_name));
                suggestions.push("请移除别名名称中的空格或特殊符号".to_string());
                AssetStatus::Unavailable
            } else if al.command.trim().is_empty() {
                issues.push("别名命令为空".to_string());
                suggestions.push(format!(
                    "运行 `shshelf alias set {} <command>` 补充命令",
                    al.alias_name
                ));
                AssetStatus::Unavailable
            } else if let Err(msg) = normalize_alias_shell(&al.shell) {
                issues.push(msg);
                suggestions.push("Shell 类型仅支持 sh / bash / zsh / fish".to_string());
                AssetStatus::Unavailable
            } else {
                if let Some(target_cmd) = first_command_token(&al.command) {
                    if !is_shell_builtin(target_cmd) && !exists.exists(target_cmd) {
                        issues.push(format!("目标命令不在 PATH 中: {target_cmd}"));
                        suggestions.push(format!("手动安装 `{target_cmd}` 或检查别名命令拼写"));
                    }
                }
                if !al.enabled {
                    issues.push("已停用".to_string());
                    suggestions.push(format!(
                        "如需启用，运行 `shshelf alias set {} --enable`",
                        al.alias_name
                    ));
                }
                if issues.is_empty() {
                    AssetStatus::Ready
                } else {
                    AssetStatus::Warning
                }
            }
        }
        AssetData::Compose(c) => {
            if !c.project_path.is_dir() {
                issues.push(format!("项目目录不存在: {}", c.project_path.display()));
                suggestions.push(format!(
                    "手动检查目录或执行 `shshelf compose rm {}` 清理记录",
                    c.project_name
                ));
                AssetStatus::Unavailable
            } else {
                for f in &c.compose_files {
                    let full = if f.is_absolute() {
                        f.clone()
                    } else {
                        c.project_path.join(f)
                    };
                    if !full.is_file() {
                        issues.push(format!("缺少 Compose 文件: {}", f.display()));
                        suggestions.push("手动确认 Compose 配置文件是否存在".to_string());
                    }
                }
                if c.compose_files.is_empty() {
                    issues.push("未记录 Compose 配置文件".to_string());
                }
                if !exists.exists("docker") && !exists.exists("docker-compose") {
                    issues.push("未检测到 docker / docker-compose 命令".to_string());
                    suggestions.push("手动安装 Docker 与 Docker Compose 插件".to_string());
                }
                if issues.is_empty() {
                    AssetStatus::Ready
                } else {
                    AssetStatus::Warning
                }
            }
        }
    };

    AssetCheck {
        id: asset.id.clone(),
        name: asset.name.clone(),
        asset_type: asset.asset_type(),
        status,
        issues,
        suggestions,
    }
}

/// Run health checks across every asset in `WorkspaceData`.
/// When `update_status` is true, each asset's `status` field is updated in place.
pub fn run_doctor(
    data: &mut WorkspaceData,
    exists: &dyn Exists,
    update_status: bool,
) -> DoctorReport {
    let checks: Vec<AssetCheck> = data
        .assets
        .values()
        .map(|a| check_asset(a, exists))
        .collect();

    let mut report = DoctorReport {
        total: checks.len(),
        ..Default::default()
    };

    for check in checks {
        match check.status {
            AssetStatus::Ready => report.ready += 1,
            AssetStatus::Warning => report.warnings += 1,
            AssetStatus::Unavailable => report.unavailable += 1,
            AssetStatus::Unknown => {}
        }
        if update_status {
            if let Some(a) = data.asset_mut(&check.id) {
                a.status = check.status;
            }
        }
        report.items.push(check);
    }

    report
}

fn first_command_token(cmd: &str) -> Option<&str> {
    for tok in cmd.split_whitespace() {
        // Skip leading inline env assignments like `FOO=1 git status`.
        if tok.contains('=') && !tok.starts_with('=') && !tok.starts_with('-') {
            continue;
        }
        let clean = tok.trim_matches(|c| matches!(c, '\'' | '"' | ';'));
        if !clean.is_empty() {
            return Some(clean);
        }
    }
    None
}

fn is_shell_builtin(cmd: &str) -> bool {
    matches!(
        cmd,
        "cd" | "echo"
            | "export"
            | "source"
            | "."
            | "alias"
            | "unalias"
            | "set"
            | "unset"
            | "pwd"
            | "eval"
            | "exec"
            | "builtin"
            | "command"
            | "type"
            | "history"
            | "jobs"
            | "fg"
            | "bg"
            | "clear"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::asset::{AliasData, CommandData, ComposeData, EnvironmentData, ScriptData};

    #[test]
    fn doctor_checks_all_five_asset_types_with_injected_exists() {
        let mut data = WorkspaceData::new();

        data.create_asset(Asset::new(
            AssetId::script("/nonexistent/missing.sh"),
            "missing.sh",
            AssetData::Script(ScriptData {
                file_path: "/nonexistent/missing.sh".into(),
                ..Default::default()
            }),
        ))
        .unwrap();

        data.create_asset(Asset::new(
            AssetId::command("/usr/bin/git"),
            "git",
            AssetData::Command(CommandData {
                executable_path: "/nonexistent/git".into(),
                ..Default::default()
            }),
        ))
        .unwrap();

        data.create_asset(Asset::new(
            AssetId::environment("prod", "API_KEY"),
            "API_KEY",
            AssetData::Environment(EnvironmentData {
                key: "API_KEY".into(),
                value: "x".into(),
                profile_id: "prod".into(),
                enabled: false,
                ..Default::default()
            }),
        ))
        .unwrap();

        data.create_asset(Asset::new(
            AssetId::alias("sh", "gs"),
            "gs",
            AssetData::Alias(AliasData {
                alias_name: "gs".into(),
                command: "git status".into(),
                shell: String::new(),
                enabled: true,
            }),
        ))
        .unwrap();

        data.create_asset(Asset::new(
            AssetId::alias("sh", "missing_alias"),
            "missing_alias",
            AssetData::Alias(AliasData {
                alias_name: "missing_alias".into(),
                command: "no_such_bin --flag".into(),
                shell: String::new(),
                enabled: true,
            }),
        ))
        .unwrap();

        data.create_asset(Asset::new(
            AssetId::compose("/nonexistent/stack"),
            "stack",
            AssetData::Compose(ComposeData {
                project_name: "stack".into(),
                project_path: "/nonexistent/stack".into(),
                compose_files: vec!["compose.yaml".into()],
                services: vec!["web".into()],
            }),
        ))
        .unwrap();

        let exists = |cmd: &str| cmd == "git";
        let report = run_doctor(&mut data, &exists, true);
        assert_eq!(report.total, 6);
        assert_eq!(report.ready, 2); // git command + gs alias
        assert_eq!(report.warnings, 2); // disabled env + missing_alias
        assert_eq!(report.unavailable, 2); // missing script + missing compose dir
        assert_eq!(
            data.asset(&AssetId::alias("sh", "gs")).unwrap().status,
            AssetStatus::Ready
        );
    }

    #[cfg(unix)]
    #[test]
    fn check_environment_detects_loose_permissions_and_tampered_plugins() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("shshelf-doctor-env-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ws = Workspace::at(root.clone());
        ws.init().unwrap();

        use crate::storage::repository::AssetRepository;
        let repo = crate::storage::repository::JsonRepository::new();
        let mut data = WorkspaceData::new();
        // Record a trusted plugin pointing to a file we then tamper with.
        let plug_path = ws.plugins_dir().join("shshelf-demo");
        ws.guard()
            .write(&plug_path, b"#!/bin/sh\necho v1\n")
            .unwrap();
        let orig_hash = crate::plugins::file_sha256_hex(&plug_path).unwrap();
        let info = crate::plugins::PluginInfo {
            name: "demo".into(),
            path: plug_path.clone(),
            canonical_path: std::fs::canonicalize(&plug_path).unwrap(),
            source: "workspace",
        };
        crate::plugins::record_trust(&mut data, &info, &orig_hash);
        repo.save(&ws, &data).unwrap();

        // Initially permissions are 0600 and plugin matches -> both PASS.
        let ok_checks = check_environment(&ws, &data);
        assert!(
            ok_checks
                .iter()
                .any(|c| c.name == "permissions" && c.level == CheckLevel::Pass)
        );
        assert!(
            ok_checks
                .iter()
                .any(|c| c.name == "plugins" && c.level == CheckLevel::Pass)
        );

        // Loosen assets.json permissions to 0644 and tamper with plugin -> both WARN.
        std::fs::set_permissions(ws.assets_file(), std::fs::Permissions::from_mode(0o644)).unwrap();
        ws.guard()
            .write(&plug_path, b"#!/bin/sh\necho tampered\n")
            .unwrap();

        let warn_checks = check_environment(&ws, &data);
        assert!(
            warn_checks
                .iter()
                .any(|c| c.name == "permissions" && c.level == CheckLevel::Warn)
        );
        assert!(
            warn_checks
                .iter()
                .any(|c| c.name == "plugins" && c.level == CheckLevel::Warn)
        );

        // Inject leftover .tmp file, malformed secret:// ref, and nonexistent active profile.
        std::fs::write(ws.store_dir().join(".tmp-stale"), b"leftover").unwrap();
        data.active_profile = Some("ghost-profile".into());
        data.create_asset(Asset::new(
            AssetId::environment("prod", "BAD_REF"),
            "BAD_REF",
            AssetData::Environment(EnvironmentData {
                key: "BAD_REF".into(),
                value: "secret://".into(),
                profile_id: "prod".into(),
                secret: true,
                enabled: true,
                ..Default::default()
            }),
        ))
        .unwrap();

        let deep_checks = check_environment(&ws, &data);
        assert!(
            deep_checks
                .iter()
                .any(|c| c.name == "workspace" && c.level == CheckLevel::Warn)
        );
        assert!(
            deep_checks
                .iter()
                .any(|c| c.name == "profile" && c.level == CheckLevel::Fail)
        );
        assert!(
            deep_checks
                .iter()
                .any(|c| c.name == "secret-refs" && c.level == CheckLevel::Fail)
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
