//! Unified asset model.
//!
//! Every kind of thing shshelf manages — a script, a system command, an
//! environment variable, an alias, a Compose project — is an [`Asset`] with the
//! same metadata and a type-specific [`AssetData`] payload. New asset types are
//! added by extending the enums, not by touching each manager.
//!
//! The stably-serialized form is the source of truth for the on-disk store, so
//! the `serde` representation (variant names and field names) must not change
//! without a migration.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What kind of asset this is. Serialized as a bare string so a new type cannot
/// silently collide with a struct variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetType {
    Script,
    Command,
    Environment,
    Alias,
    Compose,
}

impl AssetType {
    pub const ALL: [AssetType; 5] = [
        AssetType::Script,
        AssetType::Command,
        AssetType::Environment,
        AssetType::Alias,
        AssetType::Compose,
    ];

    /// The string used as the prefix of an [`AssetId`].
    pub fn tag(self) -> &'static str {
        match self {
            AssetType::Script => "script",
            AssetType::Command => "command",
            AssetType::Environment => "env",
            AssetType::Alias => "alias",
            AssetType::Compose => "compose",
        }
    }

    /// Human-facing label, kept in Chinese to match the rest of the UI.
    pub fn label(self) -> &'static str {
        match self {
            AssetType::Script => "脚本",
            AssetType::Command => "命令",
            AssetType::Environment => "环境变量",
            AssetType::Alias => "别名",
            AssetType::Compose => "Compose",
        }
    }
}

impl std::str::FromStr for AssetType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "script" | "scripts" => Ok(AssetType::Script),
            "command" | "commands" | "cmd" => Ok(AssetType::Command),
            "env" | "environment" | "environments" => Ok(AssetType::Environment),
            "alias" | "aliases" => Ok(AssetType::Alias),
            "compose" | "docker-compose" => Ok(AssetType::Compose),
            other => Err(format!(
                "未知资产类型: {other}（可选: script, command, env, alias, compose）"
            )),
        }
    }
}

/// Validate a shell alias name: must be non-empty and free of whitespace,
/// quotes, `=`, and shell metacharacters so exporting to `aliases.sh` is safe.
pub fn is_valid_alias_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    !name.chars().any(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '=' | '\'' | '"' | '`' | '$' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '\\' | '/'
            )
            || c.is_control()
    })
}

/// Supported shell targets for managed aliases. Empty means POSIX-portable
/// (loaded in both bash and zsh).
pub fn normalize_alias_shell(shell: &str) -> Result<String, String> {
    match shell.trim().to_ascii_lowercase().as_str() {
        "" | "sh" | "all" | "any" => Ok(String::new()),
        "bash" => Ok("bash".to_string()),
        "zsh" => Ok("zsh".to_string()),
        "fish" => Ok("fish".to_string()),
        other => Err(format!(
            "不支持的 shell 类型: {other}（可选: sh, bash, zsh, fish）"
        )),
    }
}

/// Availability, as last observed. `Unknown` means "not checked yet", which is
/// deliberately distinct from `Unavailable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetStatus {
    Ready,
    Warning,
    Unavailable,
    #[default]
    Unknown,
}

impl AssetStatus {
    pub fn is_ok(self) -> bool {
        matches!(self, AssetStatus::Ready)
    }

    pub fn label(self) -> &'static str {
        match self {
            AssetStatus::Ready => "可用",
            AssetStatus::Warning => "警告",
            AssetStatus::Unavailable => "不可用",
            AssetStatus::Unknown => "未检查",
        }
    }
}

/// Type-specific payload.
///
/// Internally tagged so the JSON stays readable and an unknown future tag can
/// be recognized (`serde` will still fail on one, so migrations must handle it
/// before it reaches the store; see [`Asset::extra`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "lowercase")]
pub enum AssetData {
    Script(ScriptData),
    Command(CommandData),
    Environment(EnvironmentData),
    Alias(AliasData),
    Compose(ComposeData),
}

impl AssetData {
    pub fn asset_type(&self) -> AssetType {
        match self {
            AssetData::Script(_) => AssetType::Script,
            AssetData::Command(_) => AssetType::Command,
            AssetData::Environment(_) => AssetType::Environment,
            AssetData::Alias(_) => AssetType::Alias,
            AssetData::Compose(_) => AssetType::Compose,
        }
    }

    /// The primary filesystem location this asset refers to, when it has one.
    pub fn path(&self) -> Option<&std::path::Path> {
        match self {
            AssetData::Script(d) => Some(&d.file_path),
            AssetData::Command(d) => Some(&d.executable_path),
            AssetData::Environment(_) | AssetData::Alias(_) => None,
            AssetData::Compose(d) => Some(&d.project_path),
        }
    }
}

/// A script shshelf knows about. `managed` on the asset records whether the file
/// was imported into the workspace or merely discovered in place.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ScriptData {
    pub file_path: std::path::PathBuf,
    /// Interpreter from the shebang, e.g. `bash` or `python3`.
    #[serde(default)]
    pub interpreter: Option<String>,
    #[serde(default)]
    pub working_directory: Option<std::path::PathBuf>,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
}

/// A named argument a script accepts, for the parameter prompt.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub description: String,
}

/// A system command found on `$PATH`. Indexed, never copied.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CommandData {
    pub executable_path: std::path::PathBuf,
    #[serde(default)]
    pub version: Option<String>,
    /// Which scanned directory this was found in.
    #[serde(default)]
    pub source: Option<String>,
}

/// A single environment variable, owned by a profile or attached to an asset.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EnvVar {
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// An environment variable as an asset: the payload of `AssetType::Environment`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EnvironmentData {
    pub key: String,
    #[serde(default)]
    pub value: String,
    /// Profile that owns this variable; empty for the implicit default set.
    #[serde(default)]
    pub profile_id: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub description: String,
    /// Mask the value in the UI and in any export listing.
    #[serde(default)]
    pub secret: bool,
}

/// A named set of environment variables switched as a unit.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub vars: Vec<ProfileVar>,
}

impl Profile {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    /// Enabled variables with a non-empty key.
    pub fn active_vars(&self) -> impl Iterator<Item = &ProfileVar> {
        self.vars.iter().filter(|v| v.enabled && !v.key.is_empty())
    }
}

/// A variable inside a profile, with the extra fields the design doc asks for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProfileVar {
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub secret: bool,
}

fn yes() -> bool {
    true
}

/// A shell alias shshelf manages and can load into the shell.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AliasData {
    pub alias_name: String,
    pub command: String,
    /// `bash` or `zsh`; the integration file is written per shell.
    #[serde(default)]
    pub shell: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// A Docker Compose project, managed as a directory rather than a bare YAML file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ComposeData {
    pub project_name: String,
    pub project_path: std::path::PathBuf,
    #[serde(default)]
    pub compose_files: Vec<std::path::PathBuf>,
    #[serde(default)]
    pub services: Vec<String>,
}

/// Stable identity. Serializes as a single string such as `script:<key>` so it
/// can be used directly as a map key and compared across restarts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AssetId {
    pub asset_type: AssetType,
    pub key: String,
}

impl AssetId {
    pub fn new(asset_type: AssetType, key: impl Into<String>) -> Self {
        Self {
            asset_type,
            key: key.into(),
        }
    }

    pub fn script(path: impl AsRef<std::path::Path>) -> Self {
        Self::new(AssetType::Script, path.as_ref().to_string_lossy())
    }

    pub fn command(path: impl AsRef<std::path::Path>) -> Self {
        Self::new(AssetType::Command, path.as_ref().to_string_lossy())
    }

    pub fn environment(profile: &str, key: &str) -> Self {
        Self::new(AssetType::Environment, format!("{profile}:{key}"))
    }

    pub fn alias(shell: &str, name: &str) -> Self {
        Self::new(AssetType::Alias, format!("{shell}:{name}"))
    }

    pub fn compose(path: impl AsRef<std::path::Path>) -> Self {
        Self::new(AssetType::Compose, path.as_ref().to_string_lossy())
    }
}

impl std::fmt::Display for AssetId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.asset_type.tag(), self.key)
    }
}

impl std::str::FromStr for AssetId {
    type Err = String;

    /// Split on the first `:` only — keys are paths and contain colons rarely,
    /// but a Windows-style path would; the tag never does.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (tag, key) = s
            .split_once(':')
            .ok_or_else(|| format!("资产 ID 缺少类型前缀: {s}"))?;
        let asset_type = match tag {
            "script" => AssetType::Script,
            "command" => AssetType::Command,
            "env" => AssetType::Environment,
            "alias" => AssetType::Alias,
            "compose" => AssetType::Compose,
            other => return Err(format!("未知资产类型: {other}")),
        };
        Ok(Self::new(asset_type, key))
    }
}

impl Serialize for AssetId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for AssetId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// The last observed run of an asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Unix seconds when the run started.
    pub at: i64,
    pub duration_ms: u64,
    /// `None` while a detached run's outcome is unknown.
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub args: String,
    /// Directory the run started from.
    #[serde(default)]
    pub cwd: Option<std::path::PathBuf>,
    /// Active profile at the time of the run.
    #[serde(default)]
    pub profile: Option<String>,
    /// Reference to a stored log, if one was kept.
    #[serde(default)]
    pub log: Option<String>,
}

/// Unified execution state across CLI and TUI.
///
/// A detached tmux launch has no observable exit code (`exit_code == None`) and
/// is represented as [`RunStatus::Running`], never as success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Running,
    Succeeded,
    Failed(i32),
}

impl RunStatus {
    pub fn from_exit_code(exit_code: Option<i32>) -> Self {
        match exit_code {
            Some(0) => RunStatus::Succeeded,
            Some(code) => RunStatus::Failed(code),
            None => RunStatus::Running,
        }
    }

    pub fn is_ok(self) -> bool {
        matches!(self, RunStatus::Succeeded)
    }
}

impl RunRecord {
    pub fn status(&self) -> RunStatus {
        RunStatus::from_exit_code(self.exit_code)
    }

    pub fn ok(&self) -> bool {
        self.status().is_ok()
    }
}

/// Everything shshelf knows about one asset: shared metadata plus the payload.
///
/// `legacy_ids` carries ID strings from earlier schema versions so user metadata
/// written under an old key can still be found after an ID scheme change.
///
/// Fields from a newer schema are kept in the store's `unknown` map by
/// `storage::migration`, not here, so this struct stays exhaustive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub id: AssetId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Optional single category for grouping (e.g. `backup`, `dev`, `ops`).
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub status: AssetStatus,
    /// True when the file lives in the workspace's managed tree.
    #[serde(default)]
    pub managed: bool,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    pub data: AssetData,
    /// Overrides how the asset is launched; empty means the default.
    #[serde(default)]
    pub command: String,
    /// Environment variables scoped to this asset.
    #[serde(default)]
    pub env: Vec<EnvVar>,
    #[serde(default)]
    pub last_run: Option<RunRecord>,
    /// Argument strings, newest first.
    #[serde(default)]
    pub param_history: Vec<String>,
    /// IDs this asset was known by before a migration.
    #[serde(default)]
    pub legacy_ids: Vec<String>,
    /// Fields from a newer schema, preserved verbatim on the next save.
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Asset {
    pub fn new(id: AssetId, name: impl Into<String>, data: AssetData) -> Self {
        Self {
            id,
            name: name.into(),
            description: String::new(),
            category: String::new(),
            tags: Vec::new(),
            favorite: false,
            status: AssetStatus::Unknown,
            managed: false,
            created_at: 0,
            updated_at: 0,
            data,
            command: String::new(),
            env: Vec::new(),
            last_run: None,
            param_history: Vec::new(),
            legacy_ids: Vec::new(),
            extra: BTreeMap::new(),
        }
    }

    pub fn asset_type(&self) -> AssetType {
        self.data.asset_type()
    }

    pub fn path(&self) -> Option<&std::path::Path> {
        self.data.path()
    }

    /// Record a run, keeping at most `limit` argument strings newest-first.
    pub fn record_run(&mut self, record: RunRecord, limit: usize) {
        if !record.args.trim().is_empty() {
            self.param_history.retain(|a| a != &record.args);
            self.param_history.insert(0, record.args.clone());
            self.param_history.truncate(limit);
        }
        self.last_run = Some(record);
    }

    /// Update `updated_at` (and initialize `created_at` when unset).
    pub fn touch(&mut self, now_unix: i64) {
        if self.created_at == 0 {
            self.created_at = now_unix;
        }
        self.updated_at = now_unix;
    }

    /// Enforce per-type data boundaries before persisting.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("资产名称不能为空".to_string());
        }
        if self.id.asset_type != self.data.asset_type() {
            return Err(format!(
                "资产 ID 类型 ({}) 与数据类型 ({}) 不一致",
                self.id.asset_type.tag(),
                self.data.asset_type().tag()
            ));
        }
        match &self.data {
            AssetData::Script(d) => {
                if d.file_path.as_os_str().is_empty() {
                    return Err("脚本路径不能为空".to_string());
                }
            }
            AssetData::Command(d) => {
                if d.executable_path.as_os_str().is_empty() {
                    return Err("命令可执行路径不能为空".to_string());
                }
                // Commands are strictly indexed, never managed/copied by shshelf.
                if self.managed {
                    return Err("系统命令是索引型资产，不能标记为托管".to_string());
                }
            }
            AssetData::Environment(d) => {
                if !crate::model::is_valid_env_key(&d.key) {
                    return Err(format!("无效的环境变量名: {}", d.key));
                }
            }
            AssetData::Alias(d) => {
                if !is_valid_alias_name(&d.alias_name) {
                    return Err(format!("无效的别名名称: {}", d.alias_name));
                }
                if d.command.trim().is_empty() {
                    return Err("别名对应的命令不能为空".to_string());
                }
                normalize_alias_shell(&d.shell)?;
            }
            AssetData::Compose(d) => {
                if d.project_name.trim().is_empty() {
                    return Err("Compose 项目名称不能为空".to_string());
                }
                if d.project_path.as_os_str().is_empty() {
                    return Err("Compose 项目目录不能为空".to_string());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_script() -> Asset {
        Asset::new(
            AssetId::script("/w/scripts/db-dump.sh"),
            "db-dump.sh",
            AssetData::Script(ScriptData {
                file_path: "/w/scripts/db-dump.sh".into(),
                interpreter: Some("bash".into()),
                ..Default::default()
            }),
        )
    }

    #[test]
    fn id_roundtrips_through_string() {
        for id in [
            AssetId::script("/w/a.sh"),
            AssetId::command("/usr/bin/git"),
            AssetId::environment("dev", "API_URL"),
            AssetId::alias("zsh", "ll"),
            AssetId::compose("/w/compose/nginx"),
        ] {
            let s = id.to_string();
            let back: AssetId = s.parse().unwrap();
            assert_eq!(id, back, "{s}");
        }
    }

    #[test]
    fn id_rejects_unknown_type() {
        assert!("widget:x".parse::<AssetId>().is_err());
        assert!("noseparator".parse::<AssetId>().is_err());
    }

    #[test]
    fn id_keeps_colons_in_key() {
        let id: AssetId = "script:/w/a:b.sh".parse().unwrap();
        assert_eq!(id.key, "/w/a:b.sh");
    }

    #[test]
    fn asset_roundtrips_as_json() {
        let mut a = sample_script();
        a.tags = vec!["backup".into()];
        a.favorite = true;
        a.status = AssetStatus::Ready;
        a.managed = true;
        let json = serde_json::to_string(&a).unwrap();
        let back: Asset = serde_json::from_str(&json).unwrap();
        assert_eq!(a, back);
        assert!(json.contains("\"script:/w/scripts/db-dump.sh\""));
        assert!(json.contains("\"type\":\"script\""));
    }

    #[test]
    fn missing_optional_fields_default() {
        let json = r#"{
            "id": "command:/usr/bin/git",
            "name": "git",
            "data": { "type": "command", "data": { "executable_path": "/usr/bin/git" } }
        }"#;
        let a: Asset = serde_json::from_str(json).unwrap();
        assert_eq!(a.asset_type(), AssetType::Command);
        assert!(a.tags.is_empty());
        assert_eq!(a.status, AssetStatus::Unknown);
        assert!(!a.favorite);
    }

    #[test]
    fn unknown_fields_are_preserved() {
        let json = r#"{
            "id": "alias:zsh:ll",
            "name": "ll",
            "future_field": { "n": 1 },
            "data": { "type": "alias", "data": { "alias_name": "ll", "command": "ls -l" } }
        }"#;
        let mut a: Asset = serde_json::from_str(json).unwrap();
        assert_eq!(a.extra["future_field"]["n"], 1);
        a.name = "ll".into();
        let back = serde_json::to_string(&a).unwrap();
        assert!(back.contains("future_field"), "{back}");
    }

    #[test]
    fn all_five_types_serialize() {
        let assets = vec![
            sample_script(),
            Asset::new(
                AssetId::command("/usr/bin/git"),
                "git",
                AssetData::Command(CommandData {
                    executable_path: "/usr/bin/git".into(),
                    ..Default::default()
                }),
            ),
            Asset::new(
                AssetId::environment("dev", "A"),
                "A",
                AssetData::Environment(EnvironmentData {
                    key: "A".into(),
                    value: "1".into(),
                    profile_id: "dev".into(),
                    enabled: true,
                    ..Default::default()
                }),
            ),
            Asset::new(
                AssetId::alias("zsh", "ll"),
                "ll",
                AssetData::Alias(AliasData {
                    alias_name: "ll".into(),
                    command: "ls -l".into(),
                    shell: "zsh".into(),
                    enabled: true,
                }),
            ),
            Asset::new(
                AssetId::compose("/w/compose/nginx"),
                "nginx",
                AssetData::Compose(ComposeData {
                    project_name: "nginx".into(),
                    project_path: "/w/compose/nginx".into(),
                    ..Default::default()
                }),
            ),
        ];
        let json = serde_json::to_string_pretty(&assets).unwrap();
        let back: Vec<Asset> = serde_json::from_str(&json).unwrap();
        assert_eq!(assets, back);
        let types: Vec<AssetType> = back.iter().map(|a| a.asset_type()).collect();
        assert_eq!(types, AssetType::ALL.to_vec());
    }

    #[test]
    fn record_run_keeps_newest_first_and_capped() {
        let mut a = sample_script();
        for i in 0..5 {
            a.record_run(
                RunRecord {
                    at: i,
                    duration_ms: 1,
                    exit_code: Some(0),
                    args: format!("--a{i}"),
                    cwd: None,
                    profile: None,
                    log: None,
                },
                3,
            );
        }
        assert_eq!(a.param_history, vec!["--a4", "--a3", "--a2"]);
        assert_eq!(a.last_run.clone().unwrap().at, 4);

        // Blank args never enter the history.
        a.record_run(
            RunRecord {
                at: 9,
                duration_ms: 1,
                exit_code: None,
                args: "  ".into(),
                cwd: None,
                profile: None,
                log: None,
            },
            3,
        );
        assert_eq!(a.param_history.len(), 3);
        assert!(!a.last_run.unwrap().ok());
    }
}
