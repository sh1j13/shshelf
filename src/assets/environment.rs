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
}
