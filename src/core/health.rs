//! Unified health check (`doctor`) across all five asset types.
//!
//! Uses an injected [`crate::model::Exists`] predicate so tests never depend on
//! the host's `$PATH`.

use crate::core::asset::{
    Asset, AssetData, AssetId, AssetStatus, AssetType, is_valid_alias_name, normalize_alias_shell,
};
use crate::model::{Exists, check_health, is_executable, is_valid_env_key};
use crate::storage::repository::WorkspaceData;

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
}
