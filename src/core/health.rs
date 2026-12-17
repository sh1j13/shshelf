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

/// Run environment and security diagnostics across runtime version, shell,
/// workspace file permissions, OS keyring availability, and trusted plugin integrity.
pub fn check_environment(workspace: &Workspace, data: &WorkspaceData) -> Vec<EnvCheck> {
    let mut checks = Vec::new();

    // 1. Version & platform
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

    // 2. Active shell
    match std::env::var("SHELL") {
        Ok(sh) if !sh.trim().is_empty() => checks.push(EnvCheck {
            level: CheckLevel::Pass,
            name: "shell",
            detail: format!("$SHELL = {sh}"),
            suggestion: None,
        }),
        _ => checks.push(EnvCheck {
            level: CheckLevel::Skip,
            name: "shell",
            detail: "未检测到 $SHELL 环境变量".to_string(),
            suggestion: Some(
                "如需 Shell 集成，可运行 `shshelf profile init` 生成加载器".to_string(),
            ),
        }),
    }

    // 3. Workspace & assets.json permissions
    let assets_file = workspace.assets_file();
    if !assets_file.is_file() {
        checks.push(EnvCheck {
            level: CheckLevel::Warn,
            name: "workspace",
            detail: format!("工作空间数据文件尚未创建: {}", assets_file.display()),
            suggestion: Some("运行 `shshelf workspace init` 初始化工作空间".to_string()),
        });
    } else {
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

    // 4. OS Keyring backend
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

    // 5. Trusted plugins integrity
    if data.trusted_plugins.is_empty() {
        checks.push(EnvCheck {
            level: CheckLevel::Pass,
            name: "plugins",
            detail: "尚未记录已信任插件".to_string(),
            suggestion: None,
        });
    } else {
        let mut tampered = Vec::new();
        for (name, rec) in &data.trusted_plugins {
            match crate::plugins::file_sha256_hex(&rec.canonical_path) {
                Ok(hash) if hash == rec.sha256 => {}
                Ok(_) => tampered.push(format!("{name} (SHA-256 已变更)")),
                Err(_) => tampered.push(format!("{name} (文件缺失或不可读)")),
            }
        }
        if tampered.is_empty() {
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
                detail: format!("插件完整性异常: {}", tampered.join(", ")),
                suggestion: Some(
                    "请执行 `shshelf plugin verify <name>` 核对或 `shshelf plugin untrust <name>` 撤销信任"
                        .to_string(),
                ),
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

        let _ = std::fs::remove_dir_all(&root);
    }
}
