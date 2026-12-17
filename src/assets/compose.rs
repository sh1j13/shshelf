//! Managed Docker Compose projects: directory import, compose file and service
//! parsing, and lifecycle execution (`up` / `stop` / `restart` / `ps` / `logs`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use yaml_rust2::{Yaml, YamlLoader};

use crate::core::asset::{
    Asset, AssetData, AssetId, AssetStatus, AssetType, ComposeData, RunRecord,
};
use crate::core::query::AssetFilter;
use crate::storage::Workspace;
use crate::storage::repository::WorkspaceData;

/// Structured internal representation of a parsed Docker Compose document,
/// decoupled from the underlying YAML library (`yaml-rust2`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComposeProject {
    pub services: Vec<ComposeService>,
}

/// Structured internal representation of a single Docker Compose service.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComposeService {
    pub name: String,
    pub image: Option<String>,
    pub privileged: bool,
    pub network_mode: Option<String>,
    pub user: Option<String>,
    pub read_only: bool,
    pub cap_add: Vec<String>,
    pub security_opt: Vec<String>,
    pub volumes: Vec<String>,
    pub environment: Vec<(String, Option<String>)>,
}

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

/// Parse a Docker Compose YAML document into our internal [`ComposeProject`]
/// model using `yaml-rust2`, including YAML 1.2 anchors/aliases and `<<:` merge
/// keys. Never modifies the original YAML content.
pub fn parse_compose_project(content: &str) -> anyhow::Result<ComposeProject> {
    let docs = YamlLoader::load_from_str(content)
        .map_err(|e| anyhow::anyhow!("YAML 解析失败: {e}"))?;
    let Some(doc) = docs.first() else {
        return Ok(ComposeProject::default());
    };
    let Some(root_map) = doc.as_hash() else {
        return Ok(ComposeProject::default());
    };
    let Some(services_val) = root_map.get(&Yaml::String("services".into())) else {
        return Ok(ComposeProject::default());
    };
    let Some(services_map) = services_val.as_hash() else {
        anyhow::bail!("Compose 配置中的 `services` 字段必须是映射（mapping）");
    };

    let mut services = Vec::new();
    for (k, v) in services_map {
        let Some(name) = k.as_str() else {
            continue;
        };
        if name.is_empty() || name == "<<" {
            continue;
        }
        let merged = resolve_yaml_merge(v);
        let svc = parse_service_node(name, &merged);
        services.push(svc);
    }
    services.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(ComposeProject { services })
}

/// Expand YAML merge keys (`<<: *anchor` or `<<: [*a, *b]`) into a flat map
/// where explicit keys on the child override merged keys.
fn resolve_yaml_merge(node: &Yaml) -> yaml_rust2::yaml::Hash {
    let mut out = yaml_rust2::yaml::Hash::new();
    let Some(map) = node.as_hash() else {
        return out;
    };
    let merge_key = Yaml::String("<<".into());
    if let Some(merge_val) = map.get(&merge_key) {
        match merge_val {
            Yaml::Hash(_) => {
                for (mk, mv) in resolve_yaml_merge(merge_val) {
                    out.insert(mk, mv);
                }
            }
            Yaml::Array(arr) => {
                // Earlier items take precedence over later items in YAML merge lists.
                for item in arr.iter().rev() {
                    for (mk, mv) in resolve_yaml_merge(item) {
                        out.insert(mk, mv);
                    }
                }
            }
            _ => {}
        }
    }
    for (k, v) in map {
        if k != &merge_key {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn yaml_scalar_to_string(v: &Yaml) -> Option<String> {
    match v {
        Yaml::String(s) => Some(s.clone()),
        Yaml::Integer(n) => Some(n.to_string()),
        Yaml::Real(r) => Some(r.clone()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn yaml_string_list(map: &yaml_rust2::yaml::Hash, key: &str) -> Vec<String> {
    match map.get(&Yaml::String(key.into())) {
        Some(Yaml::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Yaml::String(s) => Some(s.clone()),
                Yaml::Hash(h) => {
                    // Long-syntax volume `{ type: bind, source: /var/run/docker.sock, target: ... }`
                    h.get(&Yaml::String("source".into()))
                        .and_then(yaml_scalar_to_string)
                        .map(|src| {
                            let tgt = h
                                .get(&Yaml::String("target".into()))
                                .and_then(yaml_scalar_to_string)
                                .unwrap_or_default();
                            format!("{src}:{tgt}")
                        })
                }
                other => yaml_scalar_to_string(other),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_service_node(name: &str, map: &yaml_rust2::yaml::Hash) -> ComposeService {
    let image = map
        .get(&Yaml::String("image".into()))
        .and_then(yaml_scalar_to_string);
    let privileged = map
        .get(&Yaml::String("privileged".into()))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let network_mode = map
        .get(&Yaml::String("network_mode".into()))
        .and_then(yaml_scalar_to_string);
    let user = map
        .get(&Yaml::String("user".into()))
        .and_then(yaml_scalar_to_string);
    let read_only = map
        .get(&Yaml::String("read_only".into()))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let cap_add = yaml_string_list(map, "cap_add");
    let security_opt = yaml_string_list(map, "security_opt");
    let volumes = yaml_string_list(map, "volumes");

    let mut environment = Vec::new();
    match map.get(&Yaml::String("environment".into())) {
        Some(Yaml::Hash(env_map)) => {
            for (ek, ev) in env_map {
                if let Some(k) = yaml_scalar_to_string(ek) {
                    environment.push((k, yaml_scalar_to_string(ev)));
                }
            }
        }
        Some(Yaml::Array(env_list)) => {
            for item in env_list {
                if let Some(s) = yaml_scalar_to_string(item) {
                    if let Some((k, v)) = s.split_once('=') {
                        environment.push((k.trim().to_string(), Some(v.trim().to_string())));
                    } else {
                        environment.push((s.trim().to_string(), None));
                    }
                }
            }
        }
        _ => {}
    }

    ComposeService {
        name: name.to_string(),
        image,
        privileged,
        network_mode,
        user,
        read_only,
        cap_add,
        security_opt,
        volumes,
        environment,
    }
}

/// Parse top-level `services:` keys from a Docker Compose YAML file.
pub fn parse_services_from_yaml(content: &str) -> Vec<String> {
    parse_compose_project(content)
        .map(|p| p.services.into_iter().map(|s| s.name).collect())
        .unwrap_or_default()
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
///
/// NOTE: These levels are advisory static rules, not a full container security audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskLevel {
    Info,
    Warn,
    High,
    Critical,
}

impl RiskLevel {
    pub fn label(self) -> &'static str {
        match self {
            RiskLevel::Info => "INFO",
            RiskLevel::Warn => "WARN",
            RiskLevel::High => "HIGH",
            RiskLevel::Critical => "CRITICAL",
        }
    }

    /// Whether findings of this severity require explicit confirmation before `compose up`.
    pub fn requires_confirmation(self) -> bool {
        matches!(self, RiskLevel::High | RiskLevel::Critical)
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

/// Statically scan a Compose YAML document using the structured `yaml-rust2`
/// parser (`parse_compose_project`), expanding anchors/aliases and `<<:` merges.
///
/// Checks: `privileged`, Docker socket mounts, sensitive host path mounts,
/// `network_mode: host`, dangerous `cap_add`, unconfined `security_opt`,
/// plaintext likely-secret environment variables, `user: root/0`, and unpinned
/// `:latest` images.
///
/// Never echoes secret values into findings; never modifies the YAML file.
pub fn scan_compose_yaml_risks(file_label: &str, content: &str) -> Vec<ComposeRisk> {
    let project = match parse_compose_project(content) {
        Ok(p) => p,
        Err(e) => {
            return vec![ComposeRisk {
                level: RiskLevel::High,
                file: file_label.to_string(),
                line_no: 1,
                category: "yaml-parse-error",
                detail: format!("Compose YAML 解析失败（未修改原始文件）: {e}"),
            }];
        }
    };

    let mut risks = Vec::new();
    for svc in &project.services {
        let prefix = format!("[{}] ", svc.name);
        let svc_line = find_service_line(content, &svc.name);

        if svc.privileged {
            risks.push(ComposeRisk {
                level: RiskLevel::Critical,
                file: file_label.to_string(),
                line_no: svc_line,
                category: "privileged",
                detail: format!("{prefix}启用了特权容器（privileged: true）"),
            });
        }

        for vol in &svc.volumes {
            let lower = vol.to_ascii_lowercase();
            if lower.contains("docker.sock") {
                risks.push(ComposeRisk {
                    level: RiskLevel::Critical,
                    file: file_label.to_string(),
                    line_no: svc_line,
                    category: "docker-socket",
                    detail: format!("{prefix}挂载了 Docker Socket（容器等同宿主机 root 权限）"),
                });
                continue;
            }
            if let Some((host_path, _)) = vol.split_once(':') {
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
                        level: RiskLevel::Critical,
                        file: file_label.to_string(),
                        line_no: svc_line,
                        category: "host-mount",
                        detail: format!("{prefix}挂载了宿主机敏感目录: {hp}"),
                    });
                }
            }
        }

        if let Some(ref net) = svc.network_mode {
            if net.trim().eq_ignore_ascii_case("host") {
                risks.push(ComposeRisk {
                    level: RiskLevel::High,
                    file: file_label.to_string(),
                    line_no: svc_line,
                    category: "host-network",
                    detail: format!("{prefix}使用了宿主机网络（network_mode: host）"),
                });
            }
        }

        for cap in &svc.cap_add {
            let upper = cap.trim().to_ascii_uppercase();
            if matches!(
                upper.as_str(),
                "ALL" | "SYS_ADMIN" | "NET_ADMIN" | "SYS_PTRACE" | "DAC_OVERRIDE" | "SYS_MODULE"
            ) {
                risks.push(ComposeRisk {
                    level: RiskLevel::High,
                    file: file_label.to_string(),
                    line_no: svc_line,
                    category: "cap-add",
                    detail: format!("{prefix}添加了高权限 Linux Capability: {upper}"),
                });
            }
        }

        for opt in &svc.security_opt {
            let lower = opt.to_ascii_lowercase();
            if lower.contains("unconfined") {
                risks.push(ComposeRisk {
                    level: RiskLevel::High,
                    file: file_label.to_string(),
                    line_no: svc_line,
                    category: "security-opt",
                    detail: format!("{prefix}关闭了安全隔离选项: {opt}"),
                });
            }
        }

        for (k, v_opt) in &svc.environment {
            if let Some(v) = v_opt {
                let vt = v.trim();
                if !vt.is_empty()
                    && !vt.starts_with("${")
                    && !vt.starts_with('$')
                    && !vt.starts_with("secret://")
                    && crate::core::secret::is_likely_secret_key(k)
                {
                    risks.push(ComposeRisk {
                        level: RiskLevel::Warn,
                        file: file_label.to_string(),
                        line_no: svc_line,
                        category: "plaintext-secret",
                        detail: format!(
                            "{prefix}疑似明文敏感环境变量: {k}（建议改用 .env 或 secret://）"
                        ),
                    });
                }
            }
        }

        if let Some(ref u) = svc.user {
            let ut = u.trim();
            if ut == "0" || ut.starts_with("0:") || ut.eq_ignore_ascii_case("root") {
                risks.push(ComposeRisk {
                    level: RiskLevel::Warn,
                    file: file_label.to_string(),
                    line_no: svc_line,
                    category: "root-user",
                    detail: format!("{prefix}显式以 root 用户运行（user: {ut}）"),
                });
            }
        }

        if let Some(ref img) = svc.image {
            let it = img.trim();
            if !it.is_empty() && !it.contains("@sha256:") && !it.contains("${") {
                let is_latest = it.ends_with(":latest") || !it.contains(':');
                if is_latest {
                    risks.push(ComposeRisk {
                        level: RiskLevel::Info,
                        file: file_label.to_string(),
                        line_no: svc_line,
                        category: "unpinned-image",
                        detail: format!("{prefix}镜像未固定具体版本标签: {it}"),
                    });
                }
            }
        }
    }

    risks
}

/// Best-effort lookup of the 1-based line number where `service_name:` is declared.
fn find_service_line(content: &str, service_name: &str) -> usize {
    let needle = format!("{service_name}:");
    for (idx, line) in content.lines().enumerate() {
        let t = line.trim();
        if t == needle || t.starts_with(&format!("{service_name}: ")) {
            return idx + 1;
        }
    }
    1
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
    image: alpine:3.20
    privileged: true
    network_mode: host
    user: root
    cap_add:
      - SYS_ADMIN
    security_opt:
      - seccomp:unconfined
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
                .any(|r| r.category == "privileged" && r.level == RiskLevel::Critical)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "docker-socket" && r.level == RiskLevel::Critical)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "host-mount" && r.level == RiskLevel::Critical)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "host-network" && r.level == RiskLevel::High)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "cap-add" && r.level == RiskLevel::High)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "security-opt" && r.level == RiskLevel::High)
        );
        assert!(
            findings
                .iter()
                .any(|r| r.category == "root-user" && r.level == RiskLevel::Warn)
        );
        let env_finding = findings
            .iter()
            .find(|r| r.category == "plaintext-secret")
            .expect("should flag plaintext DB_PASSWORD");
        assert_eq!(env_finding.level, RiskLevel::Warn);
        assert!(!env_finding.detail.contains("super-secret-plaintext"));
        assert!(env_finding.detail.starts_with("[ops] "));

        // Commented-out dangerous directives and multi-line strings must not false-positive.
        let commented_yaml = r#"
services:
  safe:
    image: alpine:3.20
    # privileged: true
    # - /var/run/docker.sock:/var/run/docker.sock
    command: |
      echo "privileged: true"
      echo "/var/run/docker.sock"
    environment:
      CRON_EXPR: "* * * * *"
      LABEL: "a&b"
      TOKEN: secret://prod/TOKEN
"#;
        assert!(scan_compose_yaml_risks("compose.yaml", commented_yaml).is_empty());

        // Anchors + merge keys (`<<:`) are genuinely expanded by yaml-rust2 and scanned!
        let anchor_yaml = r#"
x-common: &default-cfg
  privileged: true
  restart: unless-stopped
services:
  api:
    <<: *default-cfg
    image: myapp:latest
"#;
        let anchor_findings = scan_compose_yaml_risks("compose.yaml", anchor_yaml);
        assert!(
            anchor_findings
                .iter()
                .any(|r| r.category == "privileged" && r.level == RiskLevel::Critical)
        );
        assert!(
            anchor_findings
                .iter()
                .any(|r| r.category == "unpinned-image" && r.level == RiskLevel::Info)
        );

        // Invalid YAML reports a structured parse error instead of silently returning empty.
        let bad_yaml = "services:\n  api:\n    image: [unclosed\n";
        let bad_findings = scan_compose_yaml_risks("compose.yaml", bad_yaml);
        assert_eq!(bad_findings.len(), 1);
        assert_eq!(bad_findings[0].category, "yaml-parse-error");
        assert_eq!(bad_findings[0].level, RiskLevel::High);
    }
}
