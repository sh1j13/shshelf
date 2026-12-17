//! Managed environment variable assets: CRUD, enable/disable, secret flag, and
//! masked display.

use crate::core::asset::{Asset, AssetData, AssetId, AssetStatus, AssetType, EnvironmentData};
use crate::core::query::AssetFilter;
use crate::storage::repository::WorkspaceData;

/// Mask shown when displaying a secret variable without explicit reveal.
pub const SECRET_MASK: &str = crate::core::secret::MASK;

/// Default profile name when the caller does not specify one.
pub const DEFAULT_PROFILE: &str = "default";

pub fn normalize_profile(profile: Option<&str>) -> String {
    match profile.map(str::trim) {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => DEFAULT_PROFILE.to_string(),
    }
}

/// Create a new managed environment variable asset.
pub fn create_env(
    data: &mut WorkspaceData,
    profile: Option<&str>,
    key: &str,
    value: &str,
    description: &str,
    secret: bool,
    enabled: bool,
) -> anyhow::Result<Asset> {
    let profile_id = normalize_profile(profile);
    let key = key.trim();
    let id = AssetId::environment(&profile_id, key);
    let mut asset = Asset::new(
        id,
        key,
        AssetData::Environment(EnvironmentData {
            key: key.to_string(),
            value: value.to_string(),
            profile_id,
            enabled,
            description: description.to_string(),
            secret,
        }),
    );
    asset.description = description.to_string();
    asset.managed = true;
    asset.status = if enabled {
        AssetStatus::Ready
    } else {
        AssetStatus::Warning
    };
    Ok(data.create_asset(asset)?.clone())
}

/// Update an existing environment variable asset (or create it if `upsert` is
/// desired via [`upsert_env`]).
#[allow(clippy::too_many_arguments)]
pub fn update_env(
    data: &mut WorkspaceData,
    profile: Option<&str>,
    key: &str,
    value: Option<String>,
    description: Option<String>,
    secret: Option<bool>,
    enabled: Option<bool>,
) -> anyhow::Result<Asset> {
    let profile_id = normalize_profile(profile);
    let id = AssetId::environment(&profile_id, key.trim());
    let updated = data.update_asset(&id, |a| {
        if let Some(ref d) = description {
            a.description = d.clone();
        }
        match &mut a.data {
            AssetData::Environment(env) => {
                if let Some(v) = value {
                    env.value = v;
                }
                if let Some(d) = description {
                    env.description = d;
                }
                if let Some(s) = secret {
                    env.secret = s;
                }
                if let Some(e) = enabled {
                    env.enabled = e;
                    a.status = if e {
                        AssetStatus::Ready
                    } else {
                        AssetStatus::Warning
                    };
                }
            }
            _ => anyhow::bail!("资产 {id} 不是环境变量类型"),
        }
        Ok(())
    })?;
    Ok(updated.clone())
}

pub fn delete_env(
    data: &mut WorkspaceData,
    profile: Option<&str>,
    key: &str,
) -> anyhow::Result<Asset> {
    let profile_id = normalize_profile(profile);
    let id = AssetId::environment(&profile_id, key.trim());
    data.delete_asset(&id)
}

/// List environment variable assets, optionally filtered by profile name.
pub fn list_envs<'a>(data: &'a WorkspaceData, profile: Option<&str>) -> Vec<&'a Asset> {
    let target = profile.map(str::trim).filter(|s| !s.is_empty());
    data.list_assets(&AssetFilter::of_type(AssetType::Environment))
        .into_iter()
        .filter(|a| match (&a.data, target) {
            (AssetData::Environment(e), Some(p)) => e.profile_id == p,
            (AssetData::Environment(_), None) => true,
            _ => false,
        })
        .collect()
}

/// Return the value for display, hiding secrets unless `reveal` is true.
pub fn display_value(env: &EnvironmentData, reveal: bool) -> &str {
    if env.secret && !reveal {
        SECRET_MASK
    } else {
        &env.value
    }
}

/// Environment variable set by `env.sh` / `env.fish` so shshelf can distinguish
/// the target saved profile from the profile actually loaded in the current shell.
pub const LOADED_PROFILE_ENV: &str = "SHSHELF_ACTIVE_PROFILE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSyncStatus {
    pub target: Option<String>,
    pub loaded: Option<String>,
}

impl ProfileSyncStatus {
    pub fn in_sync(&self) -> bool {
        self.target == self.loaded
    }
}

/// Inspect the saved target profile vs. the currently loaded shell profile.
pub fn profile_sync_status(data: &WorkspaceData) -> ProfileSyncStatus {
    let loaded = std::env::var(LOADED_PROFILE_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    ProfileSyncStatus {
        target: data.active_profile.clone(),
        loaded,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileVarEntry {
    pub value: String,
    pub secret: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffKind {
    OnlyLeft(ProfileVarEntry),
    OnlyRight(ProfileVarEntry),
    Changed {
        left: ProfileVarEntry,
        right: ProfileVarEntry,
    },
    Unchanged(ProfileVarEntry),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileDiff {
    pub left_name: String,
    pub right_name: String,
    pub items: Vec<(String, DiffKind)>,
}

/// Collect effective enabled variables for a profile, combining `Profile::vars`
/// and managed `AssetType::Environment` assets belonging to that profile.
pub fn effective_profile_vars(
    data: &WorkspaceData,
    profile: &str,
) -> std::collections::BTreeMap<String, ProfileVarEntry> {
    let mut map = std::collections::BTreeMap::new();
    if let Some(p) = data.profile(profile) {
        for v in p.active_vars() {
            map.insert(
                v.key.clone(),
                ProfileVarEntry {
                    value: v.value.clone(),
                    secret: v.secret,
                },
            );
        }
    }
    for a in list_envs(data, Some(profile)) {
        if let AssetData::Environment(e) = &a.data {
            if a.managed && e.enabled {
                map.insert(
                    e.key.clone(),
                    ProfileVarEntry {
                        value: e.value.clone(),
                        secret: e.secret,
                    },
                );
            }
        }
    }
    map
}

/// Compare two profiles' effective variables.
pub fn diff_profiles(data: &WorkspaceData, left: &str, right: &str) -> ProfileDiff {
    let l_map = effective_profile_vars(data, left);
    let r_map = effective_profile_vars(data, right);
    let mut keys = std::collections::BTreeSet::new();
    keys.extend(l_map.keys().cloned());
    keys.extend(r_map.keys().cloned());

    let mut items = Vec::with_capacity(keys.len());
    for k in keys {
        let kind = match (l_map.get(&k), r_map.get(&k)) {
            (Some(lv), None) => DiffKind::OnlyLeft(lv.clone()),
            (None, Some(rv)) => DiffKind::OnlyRight(rv.clone()),
            (Some(lv), Some(rv)) if lv.value != rv.value || lv.secret != rv.secret => {
                DiffKind::Changed {
                    left: lv.clone(),
                    right: rv.clone(),
                }
            }
            (Some(lv), Some(_)) => DiffKind::Unchanged(lv.clone()),
            (None, None) => unreachable!(),
        };
        items.push((k, kind));
    }

    ProfileDiff {
        left_name: left.to_string(),
        right_name: right.to_string(),
        items,
    }
}

/// Result of validating a profile's consistency and variable references.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileCheckReport {
    pub profile: String,
    pub var_count: usize,
    pub secret_ref_count: usize,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl ProfileCheckReport {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Validate a profile's existence, variable key syntax, duplicate keys, and
/// `secret://` reference formatting without ever printing secret values.
pub fn check_profile_consistency(
    data: &WorkspaceData,
    profile: Option<&str>,
) -> ProfileCheckReport {
    let target = profile
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| data.active_profile.clone())
        .unwrap_or_else(|| DEFAULT_PROFILE.to_string());

    let mut report = ProfileCheckReport {
        profile: target.clone(),
        ..Default::default()
    };

    let has_profile_entry = data.profiles.iter().any(|p| p.name == target);
    let env_assets = list_envs(data, Some(&target));

    if !has_profile_entry && env_assets.is_empty() {
        report
            .errors
            .push(format!("Profile '{target}' 不存在或未包含任何环境变量"));
        return report;
    }

    let mut seen_keys = std::collections::BTreeSet::new();
    if let Some(p) = data.profiles.iter().find(|p| p.name == target) {
        for v in &p.vars {
            report.var_count += 1;
            if !crate::model::is_valid_env_key(&v.key) {
                report.errors.push(format!("无效的变量名: {}", v.key));
            }
            if !seen_keys.insert(v.key.clone()) {
                report
                    .warnings
                    .push(format!("存在重复定义的变量: {}", v.key));
            }
            if v.value.trim().starts_with("secret://") {
                report.secret_ref_count += 1;
                if crate::core::secret::parse_secret_ref(&v.value, &target).is_none() {
                    report
                        .errors
                        .push(format!("变量 {} 的 secret:// 引用格式非法", v.key));
                }
            }
        }
    }

    for a in env_assets {
        if let AssetData::Environment(e) = &a.data {
            report.var_count += 1;
            if !crate::model::is_valid_env_key(&e.key) {
                report.errors.push(format!("无效的变量名: {}", e.key));
            }
            if !seen_keys.insert(e.key.clone()) {
                report.warnings.push(format!(
                    "变量 {} 同时存在于 Profile 与托管环境变量资产中（托管资产优先）",
                    e.key
                ));
            }
            if e.value.trim().starts_with("secret://") {
                report.secret_ref_count += 1;
                if crate::core::secret::parse_secret_ref(&e.value, &target).is_none() {
                    report
                        .errors
                        .push(format!("变量 {} 的 secret:// 引用格式非法", e.key));
                }
            }
        }
    }

    let sync = profile_sync_status(data);
    if sync.target.as_deref() == Some(target.as_str()) && !sync.in_sync() {
        report.warnings.push(format!(
            "当前终端已加载 Profile ({}) 与目标 Profile ({}) 不一致，请执行 shshelf-reload",
            sync.loaded.as_deref().unwrap_or("未加载"),
            target
        ));
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_enable_disable_and_secret_masking() {
        let mut data = WorkspaceData::new();
        let created = create_env(
            &mut data,
            Some("prod"),
            "API_TOKEN",
            "s3cr3t",
            "生产接口令牌",
            true,
            true,
        )
        .unwrap();
        assert_eq!(created.id, AssetId::environment("prod", "API_TOKEN"));

        if let AssetData::Environment(ref e) = created.data {
            assert_eq!(display_value(e, false), SECRET_MASK);
            assert_eq!(display_value(e, true), "s3cr3t");
        } else {
            panic!("expected environment data");
        }

        let updated = update_env(
            &mut data,
            Some("prod"),
            "API_TOKEN",
            Some("new-token".into()),
            None,
            None,
            Some(false),
        )
        .unwrap();
        if let AssetData::Environment(ref e) = updated.data {
            assert!(!e.enabled);
            assert_eq!(e.value, "new-token");
            assert!(e.secret);
        }

        assert_eq!(list_envs(&data, Some("prod")).len(), 1);
        assert_eq!(list_envs(&data, Some("dev")).len(), 0);

        delete_env(&mut data, Some("prod"), "API_TOKEN").unwrap();
        assert_eq!(list_envs(&data, None).len(), 0);
    }

    #[test]
    fn rejects_invalid_env_key() {
        let mut data = WorkspaceData::new();
        let err = create_env(&mut data, None, "BAD-KEY", "1", "", false, true).unwrap_err();
        assert!(err.to_string().contains("无效的环境变量名"));
    }

    #[test]
    fn diffs_two_profiles_across_added_removed_changed_and_unchanged() {
        let mut data = WorkspaceData::new();
        create_env(&mut data, Some("dev"), "HOST", "localhost", "", false, true).unwrap();
        create_env(&mut data, Some("dev"), "PORT", "8080", "", false, true).unwrap();
        create_env(&mut data, Some("dev"), "DEBUG", "1", "", false, true).unwrap();

        create_env(
            &mut data,
            Some("prod"),
            "HOST",
            "api.example.com",
            "",
            false,
            true,
        )
        .unwrap();
        create_env(&mut data, Some("prod"), "PORT", "8080", "", false, true).unwrap();
        create_env(&mut data, Some("prod"), "TOKEN", "sec", "", true, true).unwrap();

        let diff = diff_profiles(&data, "dev", "prod");
        assert_eq!(diff.items.len(), 4);
        assert!(matches!(diff.items[0], (ref k, DiffKind::OnlyLeft(_)) if k == "DEBUG"));
        assert!(matches!(diff.items[1], (ref k, DiffKind::Changed { .. }) if k == "HOST"));
        assert!(matches!(diff.items[2], (ref k, DiffKind::Unchanged(_)) if k == "PORT"));
        assert!(matches!(diff.items[3], (ref k, DiffKind::OnlyRight(_)) if k == "TOKEN"));
    }

    #[test]
    fn profile_consistency_check_validates_existence_and_secret_refs() {
        let mut data = WorkspaceData::new();
        let missing = check_profile_consistency(&data, Some("nonexistent"));
        assert!(!missing.is_ok());

        create_env(
            &mut data,
            Some("prod"),
            "API_KEY",
            "secret://prod:API_KEY",
            "",
            true,
            true,
        )
        .unwrap();
        let ok = check_profile_consistency(&data, Some("prod"));
        assert!(ok.is_ok());
        assert_eq!(ok.var_count, 1);
        assert_eq!(ok.secret_ref_count, 1);

        create_env(
            &mut data,
            Some("prod"),
            "BAD_SEC",
            "secret://",
            "",
            true,
            true,
        )
        .unwrap();
        let bad = check_profile_consistency(&data, Some("prod"));
        assert!(!bad.is_ok());
        assert!(bad.errors.iter().any(|e| e.contains("BAD_SEC")));
    }
}
