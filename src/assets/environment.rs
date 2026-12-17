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
}
