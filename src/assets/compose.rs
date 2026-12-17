//! Managed Docker Compose projects: directory import, compose file and service
//! parsing, and lifecycle execution (`up` / `stop` / `restart` / `ps` / `logs`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::core::asset::{
    Asset, AssetData, AssetId, AssetStatus, AssetType, ComposeData, RunRecord,
};
use crate::core::query::AssetFilter;
use crate::storage::Workspace;
use crate::storage::repository::WorkspaceData;

/// Standard Docker Compose filenames, in precedence order.
pub const COMPOSE_FILENAMES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeAction {
    Up,
    Stop,
    Restart,
    Ps,
    Logs,
}

impl ComposeAction {
    pub fn label(self) -> &'static str {
        match self {
            ComposeAction::Up => "up",
            ComposeAction::Stop => "stop",
            ComposeAction::Restart => "restart",
            ComposeAction::Ps => "ps",
            ComposeAction::Logs => "logs",
        }
    }
}

/// Find standard compose files directly inside `dir`.
pub fn find_compose_files(dir: &Path) -> Vec<PathBuf> {
    COMPOSE_FILENAMES
        .iter()
        .map(PathBuf::from)
        .filter(|name| dir.join(name).is_file())
        .collect()
}

/// Parse top-level `services:` keys from a Docker Compose YAML file without
/// pulling in a full YAML crate.
///
/// Recognizes the `services:` top-level mapping and collects its direct child
/// keys based on the indentation of the first child entry.
pub fn parse_services_from_yaml(content: &str) -> Vec<String> {
    let mut in_services = false;
    let mut child_indent: Option<usize> = None;
    let mut services = BTreeSet::new();

    for raw_line in content.lines() {
        let stripped = strip_yaml_comment(raw_line);
        let trimmed = stripped.trim();
        if trimmed.is_empty() || trimmed == "---" || trimmed == "..." {
            continue;
        }
        let indent = raw_line.chars().take_while(|c| *c == ' ').count();

        if indent == 0 {
            if let Some(rest) = trimmed.strip_prefix("services:") {
                in_services = rest.trim().is_empty();
                child_indent = None;
            } else {
                in_services = false;
                child_indent = None;
            }
            continue;
        }

        if !in_services {
            continue;
        }

        let target_indent = *child_indent.get_or_insert(indent);
        if indent == target_indent {
            if let Some((key_raw, _)) = trimmed.split_once(':') {
                let key = key_raw.trim().trim_matches('"').trim_matches('\'');
                if !key.is_empty() && !key.starts_with('-') && !key.starts_with("<<") {
                    services.insert(key.to_string());
                }
            }
        }
    }

    services.into_iter().collect()
}

fn strip_yaml_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' if !in_single && !in_double && (i == 0 || bytes[i - 1].is_ascii_whitespace()) => {
                return &line[..i];
            }
            _ => {}
        }
    }
    line
}

/// Read all compose files in `dir` and return the deduplicated, sorted list of
/// service names.
pub fn collect_services(dir: &Path, compose_files: &[PathBuf]) -> Vec<String> {
    let mut all = BTreeSet::new();
    for rel in compose_files {
        let full = if rel.is_absolute() {
            rel.clone()
        } else {
            dir.join(rel)
        };
        if let Ok(text) = std::fs::read_to_string(&full) {
            for svc in parse_services_from_yaml(&text) {
                all.insert(svc);
            }
        }
    }
    all.into_iter().collect()
}

/// Import a Docker Compose project directory into `<workspace>/assets/compose/<name>/`.
///
/// Copies the full directory tree (preserving `.env`, sub-configs, relative
/// paths) through `workspace.guard()`, and refuses symlinks that point outside
/// the source directory.
pub fn import_compose_project(
    workspace: &Workspace,
    data: &mut WorkspaceData,
    source_dir: &Path,
    project_name: Option<&str>,
    category: Option<&str>,
    tags: Vec<String>,
) -> anyhow::Result<Asset> {
    if !source_dir.is_dir() {
        anyhow::bail!("Compose 项目路径不是目录: {}", source_dir.display());
    }
    let compose_files = find_compose_files(source_dir);
    if compose_files.is_empty() {
        anyhow::bail!(
            "目录 {} 中未找到 compose.yaml / docker-compose.yml",
            source_dir.display()
        );
    }

    let name = match project_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => validate_project_name(n)?,
        None => {
            let derived = source_dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .ok_or_else(|| anyhow::anyhow!("无法从路径推断项目名: {}", source_dir.display()))?;
            validate_project_name(&derived)?
        }
    };

    let dest_dir = workspace.compose_dir().join(&name);
    if dest_dir.exists() {
        anyhow::bail!("托管目录中已存在同名 Compose 项目: {}", dest_dir.display());
    }

    let canonical_src =
        std::fs::canonicalize(source_dir).map_err(|e| anyhow::anyhow!("解析源目录失败: {e}"))?;
    let guard = workspace.guard();

    // Stage the entire directory tree in a hidden temporary sibling directory
    // first so any failure mid-copy rolls back cleanly without leaving a
    // half-imported project behind.
    static STAGE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = STAGE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let staging_dir = workspace
        .compose_dir()
        .join(format!(".staging-{name}-{}-{seq}", std::process::id()));

    let staged = (|| -> anyhow::Result<Asset> {
        copy_dir_guarded(&guard, &canonical_src, &canonical_src, &staging_dir)?;
        let staged_files = find_compose_files(&staging_dir);
        if staged_files.is_empty() {
            anyhow::bail!("导入校验失败：暂存目录中缺少 Compose 配置文件");
        }
        let services = collect_services(&staging_dir, &staged_files);

        guard
            .rename(&staging_dir, &dest_dir)
            .map_err(|d| anyhow::anyhow!("提交 Compose 目录失败: {d}"))?;

        let canonical_dest = std::fs::canonicalize(&dest_dir).unwrap_or_else(|_| dest_dir.clone());
        let mut asset = Asset::new(
            AssetId::compose(&canonical_dest),
            name.clone(),
            AssetData::Compose(ComposeData {
                project_name: name.clone(),
                project_path: canonical_dest,
                compose_files: staged_files,
                services,
            }),
        );
        asset.category = category.unwrap_or_default().trim().to_string();
        asset.tags = tags
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        asset.managed = true;
        asset.status = AssetStatus::Ready;

        match data.create_asset(asset) {
            Ok(created) => Ok(created.clone()),
            Err(e) => {
                let _ = guard.remove_tree(&dest_dir);
                Err(e)
            }
        }
    })();

    if staged.is_err() {
        let _ = guard.remove_tree(&staging_dir);
    }
    staged
}

fn validate_project_name(raw: &str) -> anyhow::Result<String> {
    if raw.is_empty()
        || raw == "."
        || raw == ".."
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains('\0')
    {
        anyhow::bail!("无效的 Compose 项目名: {raw}");
    }
    Ok(raw.to_string())
}

fn copy_dir_guarded(
    guard: &crate::safety::Guard,
    root_src: &Path,
    current_src: &Path,
    dest_dir: &Path,
) -> anyhow::Result<()> {
    guard
        .create_dir(dest_dir)
        .map_err(|d| anyhow::anyhow!("创建 Compose 目录失败: {d}"))?;

    let entries = std::fs::read_dir(current_src)
        .map_err(|e| anyhow::anyhow!("读取目录 {} 失败: {e}", current_src.display()))?;
    for entry in entries {
        let entry = entry?;
        let file_name = entry.file_name();
        if file_name == ".git" {
            continue;
        }
        let src_path = entry.path();
        let dest_path = dest_dir.join(&file_name);
        let meta = std::fs::symlink_metadata(&src_path)?;

        if meta.file_type().is_symlink() {
            let resolved = std::fs::canonicalize(&src_path)
                .map_err(|e| anyhow::anyhow!("解析符号链接 {} 失败: {e}", src_path.display()))?;
            if !resolved.starts_with(root_src) {
                anyhow::bail!("拒绝导入指向项目目录之外的符号链接: {}", src_path.display());
            }
            if resolved.is_dir() {
                copy_dir_guarded(guard, root_src, &resolved, &dest_path)?;
            } else {
                let bytes = std::fs::read(&resolved)?;
                guard
                    .write(&dest_path, &bytes)
                    .map_err(|d| anyhow::anyhow!("写入 Compose 文件失败: {d}"))?;
            }
        } else if meta.is_dir() {
            copy_dir_guarded(guard, root_src, &src_path, &dest_path)?;
        } else if meta.is_file() {
            let bytes = std::fs::read(&src_path)?;
            let is_env_file =
                file_name == ".env" || file_name.to_string_lossy().starts_with(".env.");
            let write_res = if is_env_file {
                // Keep .env files owner-only (0600) so secrets are never widened.
                guard.write_atomic_private(&dest_path, &bytes)
            } else {
                guard.write(&dest_path, &bytes)
            };
            write_res.map_err(|d| anyhow::anyhow!("写入 Compose 文件失败: {d}"))?;
        }
    }
    Ok(())
}

/// Remove a Compose asset from the repository, optionally deleting its managed
/// directory tree through `Guard::remove_tree`.
pub fn delete_compose_project(
    workspace: &Workspace,
    data: &mut WorkspaceData,
    id: &AssetId,
    delete_files: bool,
) -> anyhow::Result<Asset> {
    let existing = data
        .asset(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("找不到 Compose 资产: {id}"))?;
    let project_path = match &existing.data {
        AssetData::Compose(c) => c.project_path.clone(),
        _ => anyhow::bail!("资产 {id} 不是 Compose 类型"),
    };

    if existing.managed && delete_files && project_path.exists() {
        workspace
            .guard()
            .remove_tree(&project_path)
            .map_err(|d| anyhow::anyhow!("删除 Compose 目录失败: {d}"))?;
    }

    data.delete_asset(id)
}

/// Find a Compose asset either by exact `AssetId` string or by `project_name`.
pub fn resolve_compose_asset<'a>(
    data: &'a WorkspaceData,
    target: &str,
) -> anyhow::Result<&'a Asset> {
    if let Ok(id) = target.parse::<AssetId>() {
        if let Some(a) = data.asset(&id) {
            if a.asset_type() == AssetType::Compose {
                return Ok(a);
            }
        }
    }
    let matches: Vec<&Asset> = data
        .list_assets(&AssetFilter::of_type(AssetType::Compose))
        .into_iter()
        .filter(|a| match &a.data {
            AssetData::Compose(c) => c.project_name == target || a.name == target,
            _ => false,
        })
        .collect();
    match matches.len() {
        1 => Ok(matches[0]),
        0 => anyhow::bail!("找不到 Compose 项目: {target}"),
        _ => anyhow::bail!("存在多个名为 '{target}' 的 Compose 项目，请使用完整资产 ID"),
    }
}

/// Build the argv for executing a Docker Compose lifecycle action.
///
/// `use_plugin` selects `docker compose` (v2 plugin) vs `docker-compose` (v1).
pub fn build_compose_argv(
    compose: &ComposeData,
    action: ComposeAction,
    extra_args: &[String],
    use_plugin: bool,
) -> (String, Vec<String>) {
    let (program, mut args) = if use_plugin {
        ("docker".to_string(), vec!["compose".to_string()])
    } else {
        ("docker-compose".to_string(), Vec::new())
    };

    for f in &compose.compose_files {
        args.push("-f".to_string());
        args.push(f.display().to_string());
    }

    args.push(action.label().to_string());

    if action == ComposeAction::Up
        && !extra_args
            .iter()
            .any(|a| a == "-d" || a == "--detach" || a == "--attach")
    {
        args.push("-d".to_string());
    }

    args.extend(extra_args.iter().cloned());
    (program, args)
}

/// Detect whether `docker compose` (v2) or `docker-compose` (v1) is installed.
pub fn detect_compose_binary() -> anyhow::Result<bool> {
    if Command::new("docker")
        .args(["compose", "version"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Ok(true);
    }
    if Command::new("docker-compose")
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Ok(false);
    }
    anyhow::bail!("未检测到 docker compose 或 docker-compose，请先安装 Docker Compose")
}

/// Static risk severity detected in a Docker Compose configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskLevel {
    High,
    Medium,
}

impl RiskLevel {
    pub fn label(self) -> &'static str {
        match self {
            RiskLevel::High => "高风险",
            RiskLevel::Medium => "中风险",
        }
    }
}

/// A single static risk finding in a Compose file (advisory, not a full audit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeRisk {
    pub level: RiskLevel,
    pub file: String,
    pub line_no: usize,
    pub category: &'static str,
    pub detail: String,
}

/// Statically scan a Compose YAML document for high/medium risk directives:
/// `privileged: true`, Docker socket mounts, sensitive host path mounts,
/// `network_mode: host`, plaintext likely-secret environment variables, and
/// complex YAML anchor/merge constructs that lightweight scanning cannot expand.
///
/// Never echoes secret values into findings; never modifies the YAML file.
pub fn scan_compose_yaml_risks(file_label: &str, content: &str) -> Vec<ComposeRisk> {
    let mut risks = Vec::new();
    let mut in_services = false;
    let mut service_indent: Option<usize> = None;
    let mut current_service: Option<String> = None;
    let mut in_env_block = false;
    let mut env_indent: Option<usize> = None;
    let mut warned_complex_yaml = false;

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let stripped = strip_yaml_comment(raw_line);
        let trimmed = stripped.trim();
        if trimmed.is_empty() || trimmed == "---" || trimmed == "..." {
            continue;
        }
        let indent = raw_line.chars().take_while(|c| *c == ' ').count();
        let lower = trimmed.to_ascii_lowercase();

        if indent == 0 {
            if let Some(rest) = trimmed.strip_prefix("services:") {
                in_services = rest.trim().is_empty();
            } else {
                in_services = false;
            }
            service_indent = None;
            current_service = None;
            in_env_block = false;
            env_indent = None;
        } else if in_services {
            let target_indent = *service_indent.get_or_insert(indent);
            if indent == target_indent {
                if let Some((key_raw, _)) = trimmed.split_once(':') {
                    let key = key_raw.trim().trim_matches('"').trim_matches('\'');
                    if !key.is_empty() && !key.starts_with('-') && !key.starts_with("<<") {
                        current_service = Some(key.to_string());
                        in_env_block = false;
                        env_indent = None;
                    }
                }
            }
        }

        if !warned_complex_yaml && has_complex_yaml_syntax(trimmed) {
            warned_complex_yaml = true;
            risks.push(ComposeRisk {
                level: RiskLevel::Medium,
                file: file_label.to_string(),
                line_no,
                category: "complex-yaml",
                detail: "检测到 YAML 锚点/别名或合并语法（& / * / <<:），轻量扫描不会展开复用块，建议执行 `docker compose config` 复核最终配置".to_string(),
            });
        }

        let svc_prefix = current_service
            .as_deref()
            .map(|s| format!("[{s}] "))
            .unwrap_or_default();

        if let Some(ei) = env_indent {
            if indent <= ei && !trimmed.starts_with('-') {
                in_env_block = false;
                env_indent = None;
            }
        }
        if lower == "environment:" {
            in_env_block = true;
            env_indent = Some(indent);
            continue;
        }

        if let Some(rest) = lower.strip_prefix("privileged:") {
            if rest.trim() == "true" {
                risks.push(ComposeRisk {
                    level: RiskLevel::High,
                    file: file_label.to_string(),
                    line_no,
                    category: "privileged",
                    detail: format!("{svc_prefix}启用了特权容器（privileged: true）"),
                });
            }
        }

        if lower.contains("docker.sock") {
            risks.push(ComposeRisk {
                level: RiskLevel::High,
                file: file_label.to_string(),
                line_no,
                category: "docker-socket",
                detail: format!("{svc_prefix}挂载了 Docker Socket（容器等同宿主机 root 权限）"),
            });
        }

        if trimmed.starts_with('-') {
            let item = trimmed
                .trim_start_matches('-')
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if let Some((host_path, _)) = item.split_once(':') {
                let hp = host_path.trim();
                let is_sensitive = hp == "/"
                    || matches!(
                        hp,
                        "/etc" | "/root" | "/proc" | "/sys" | "/dev" | "/var/run"
                    )
                    || hp.starts_with("/etc/")
                    || hp.starts_with("/root/")
                    || hp.starts_with("/proc/")
                    || hp.starts_with("/sys/");
                if is_sensitive {
                    risks.push(ComposeRisk {
                        level: RiskLevel::High,
                        file: file_label.to_string(),
                        line_no,
                        category: "host-mount",
                        detail: format!("{svc_prefix}挂载了宿主机敏感目录: {hp}"),
                    });
                }
            }
        }

        if let Some(rest) = lower.strip_prefix("network_mode:") {
            let val = rest.trim().trim_matches('"').trim_matches('\'');
            if val == "host" {
                risks.push(ComposeRisk {
                    level: RiskLevel::Medium,
                    file: file_label.to_string(),
                    line_no,
                    category: "host-network",
                    detail: format!("{svc_prefix}使用了宿主机网络（network_mode: host）"),
                });
            }
        }

        if in_env_block {
            let kv = trimmed.trim_start_matches('-').trim();
            let pair = kv
                .split_once('=')
                .or_else(|| kv.split_once(':'))
                .map(|(k, v)| (k.trim(), v.trim().trim_matches('"').trim_matches('\'')));
            if let Some((k, v)) = pair {
                if !v.is_empty()
                    && !v.starts_with("${")
                    && !v.starts_with('$')
                    && !v.starts_with("secret://")
                    && crate::core::secret::is_likely_secret_key(k)
                {
                    risks.push(ComposeRisk {
                        level: RiskLevel::Medium,
                        file: file_label.to_string(),
                        line_no,
                        category: "plaintext-secret",
                        detail: format!(
                            "{svc_prefix}疑似明文敏感环境变量: {k}（建议改用 .env 或占位符）"
                        ),
                    });
                }
            }
        }
    }

    risks
}

/// Detect unquoted YAML anchor (`&name`), alias (`*name`), or merge (`<<:`) syntax.
fn has_complex_yaml_syntax(trimmed: &str) -> bool {
    if trimmed.starts_with("<<:") || trimmed == "<<" {
        return true;
    }
    let mut in_single = false;
    let mut in_double = false;
    let bytes = trimmed.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'&' | b'*' if !in_single && !in_double => {
                let prev_delim =
                    i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b':' | b'[' | b',');
                let next_ident = bytes
                    .get(i + 1)
                    .map(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
                    .unwrap_or(false);
                if prev_delim && next_ident {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Scan every compose file belonging to a [`ComposeData`] project.
pub fn scan_compose_project_risks(compose: &ComposeData) -> Vec<ComposeRisk> {
    let mut all = Vec::new();
    for rel in &compose.compose_files {
        let full = if rel.is_absolute() {
            rel.clone()
        } else {
            compose.project_path.join(rel)
        };
        if let Ok(text) = std::fs::read_to_string(&full) {
            all.extend(scan_compose_yaml_risks(&rel.display().to_string(), &text));
        }
    }
    all
}

/// Execute a Compose lifecycle action in the project's directory and return a
/// [`RunRecord`] with observed duration and exit code.
pub fn run_compose_action(
    asset: &Asset,
    action: ComposeAction,
    extra_args: &[String],
) -> anyhow::Result<RunRecord> {
    let compose = match &asset.data {
        AssetData::Compose(c) => c,
        _ => anyhow::bail!("资产 {} 不是 Compose 类型", asset.id),
    };
    if !compose.project_path.is_dir() {
        anyhow::bail!("Compose 项目目录不存在: {}", compose.project_path.display());
    }

    let use_plugin = detect_compose_binary()?;
    let (program, args) = build_compose_argv(compose, action, extra_args, use_plugin);
    let started = Instant::now();
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let status = Command::new(&program)
        .args(&args)
        .current_dir(&compose.project_path)
        .status()
        .map_err(|e| anyhow::anyhow!("执行 {program} 失败: {e}"))?;

    let mut arg_summary = action.label().to_string();
    if !extra_args.is_empty() {
        arg_summary.push(' ');
        arg_summary.push_str(&extra_args.join(" "));
    }

    Ok(RunRecord {
        at,
        duration_ms: started.elapsed().as_millis() as u64,
        exit_code: status.code(),
        args: arg_summary,
        cwd: Some(compose.project_path.clone()),
        profile: None,
        log: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempCompose {
        ws: Workspace,
        src: PathBuf,
    }

    impl TempCompose {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let base = std::env::temp_dir()
                .join(format!("shshelf-compose-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let ws = Workspace::at(base.join("ws"));
            ws.init().unwrap();
            let src = base.join("nginx-stack");
            std::fs::create_dir_all(src.join("config")).unwrap();
            Self { ws, src }
        }
    }

    impl Drop for TempCompose {
        fn drop(&mut self) {
            if let Some(parent) = self.ws.root().parent() {
                let _ = std::fs::remove_dir_all(parent);
            }
        }
    }

    #[test]
    fn parses_services_from_compose_yaml() {
        let yaml = r#"
version: "3.9"
# top comment
services:
  web:
    image: nginx:alpine
    ports:
      - "8080:80"
  "db-main": # inline comment
    image: postgres:16
    environment:
      POSTGRES_DB: app
  redis:
    image: redis:7

volumes:
  db_data:
networks:
  backend:
"#;
        assert_eq!(
            parse_services_from_yaml(yaml),
            vec!["db-main", "redis", "web"]
        );
    }

    #[test]
    fn imports_directory_parses_services_and_deletes_cleanly() {
        let tmp = TempCompose::new("import");
        std::fs::write(
            tmp.src.join("compose.yaml"),
            "services:\n  nginx:\n    image: nginx\n  api:\n    image: alpine\n",
        )
        .unwrap();
        std::fs::write(tmp.src.join(".env"), "PORT=8080\n").unwrap();
        std::fs::write(tmp.src.join("config/nginx.conf"), "events {}\n").unwrap();

        let mut data = WorkspaceData::new();
        let asset = import_compose_project(
            &tmp.ws,
            &mut data,
            &tmp.src,
            None,
            Some("infra"),
            vec!["web".into()],
        )
        .unwrap();

        assert!(asset.managed);
        assert_eq!(asset.name, "nginx-stack");
        assert_eq!(asset.category, "infra");
        if let AssetData::Compose(ref c) = asset.data {
            assert_eq!(c.services, vec!["api", "nginx"]);
            assert!(c.project_path.join(".env").is_file());
            assert!(c.project_path.join("config/nginx.conf").is_file());
        } else {
            panic!("expected compose data");
        }

        let resolved = resolve_compose_asset(&data, "nginx-stack").unwrap();
        assert_eq!(resolved.id, asset.id);

        let dest = asset.path().unwrap().to_path_buf();
        delete_compose_project(&tmp.ws, &mut data, &asset.id, true).unwrap();
        assert!(!dest.exists());
        assert!(data.asset(&asset.id).is_none());
    }

    #[test]
    fn builds_compose_argv_for_plugin_and_legacy() {
        let compose = ComposeData {
            project_name: "demo".into(),
            project_path: "/ws/assets/compose/demo".into(),
            compose_files: vec!["compose.yaml".into()],
            services: vec!["web".into()],
        };

        let (prog, args) = build_compose_argv(&compose, ComposeAction::Up, &[], true);
        assert_eq!(prog, "docker");
        assert_eq!(args, vec!["compose", "-f", "compose.yaml", "up", "-d"]);

        let (prog2, args2) = build_compose_argv(
            &compose,
            ComposeAction::Logs,
            &["--tail".into(), "50".into(), "web".into()],
            false,
        );
        assert_eq!(prog2, "docker-compose");
        assert_eq!(
            args2,
            vec!["-f", "compose.yaml", "logs", "--tail", "50", "web"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escaping_source_directory() {
        let tmp = TempCompose::new("symlink-escape");
        std::fs::write(
            tmp.src.join("compose.yaml"),
            "services:\n  a:\n    image: x\n",
        )
        .unwrap();
        std::os::unix::fs::symlink("/etc/hosts", tmp.src.join("leak")).unwrap();

        let mut data = WorkspaceData::new();
        let err =
            import_compose_project(&tmp.ws, &mut data, &tmp.src, None, None, vec![]).unwrap_err();
        assert!(err.to_string().contains("符号链接"));
        // Rollback verification (REL-03): neither target dir nor staging dir may remain.
        assert!(!tmp.ws.compose_dir().join("nginx-stack").exists());
        let leftovers: Vec<_> = std::fs::read_dir(tmp.ws.compose_dir())
            .unwrap()
            .flatten()
            .collect();
        assert!(leftovers.is_empty(), "staging directory must be cleaned up");
    }

    #[test]
    fn static_risk_scanner_flags_high_and_medium_risks_without_false_positives() {
        let safe_yaml = r#"
services:
  web:
    image: nginx:alpine
    ports:
      - "8080:80"
    environment:
      APP_ENV: production
      API_KEY: ${API_KEY}
"#;
        assert!(scan_compose_yaml_risks("compose.yaml", safe_yaml).is_empty());

        let risky_yaml = r#"
services:
  ops:
    image: alpine
    privileged: true
    network_mode: host
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - /etc:/host-etc:ro
    environment:
      DB_PASSWORD: super-secret-plaintext
"#;
        let findings = scan_compose_yaml_risks("compose.yaml", risky_yaml);
        assert!(
            findings
                .iter()
                .any(|r| r.category == "privileged" && r.level == RiskLevel::High)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "docker-socket" && r.level == RiskLevel::High)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "host-mount" && r.level == RiskLevel::High)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "host-network" && r.level == RiskLevel::Medium)
        );
        let env_finding = findings
            .iter()
            .find(|r| r.category == "plaintext-secret")
            .expect("should flag plaintext DB_PASSWORD");
        assert!(!env_finding.detail.contains("super-secret-plaintext"));
        assert!(env_finding.detail.starts_with("[ops] "));

        // Commented-out dangerous directives and quoted '*'/'&' must not false-positive.
        let commented_yaml = r#"
services:
  safe:
    image: alpine
    # privileged: true
    # - /var/run/docker.sock:/var/run/docker.sock
    environment:
      CRON_EXPR: "* * * * *"
      LABEL: "a&b"
      TOKEN: secret://prod/TOKEN
"#;
        assert!(scan_compose_yaml_risks("compose.yaml", commented_yaml).is_empty());

        // Complex YAML anchors/merge keys emit an explicit advisory warning.
        let anchor_yaml = r#"
x-common: &default-cfg
  restart: unless-stopped
services:
  api:
    <<: *default-cfg
    image: myapp:latest
"#;
        let anchor_findings = scan_compose_yaml_risks("compose.yaml", anchor_yaml);
        assert_eq!(anchor_findings.len(), 1);
        assert_eq!(anchor_findings[0].category, "complex-yaml");
        assert_eq!(anchor_findings[0].level, RiskLevel::Medium);
    }
}
