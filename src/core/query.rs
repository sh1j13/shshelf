//! Unified search, filtering, category and tag aggregation across all five
//! asset types.

use std::collections::BTreeMap;

use crate::core::asset::{Asset, AssetData, AssetType};
use crate::model::fuzzy_score;

/// Filter criteria for listing or searching [`Asset`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetFilter {
    pub asset_type: Option<AssetType>,
    pub category: Option<String>,
    pub tag: Option<String>,
    pub favorite_only: bool,
    pub managed_only: bool,
    pub query: String,
}

impl AssetFilter {
    pub fn all() -> Self {
        Self::default()
    }

    pub fn of_type(asset_type: AssetType) -> Self {
        Self {
            asset_type: Some(asset_type),
            ..Default::default()
        }
    }
}

/// Filter and rank assets. Favorites come first, then fuzzy match score (when a
/// query is present), then name ascending.
pub fn filter_assets<'a>(
    assets: impl IntoIterator<Item = &'a Asset>,
    filter: &AssetFilter,
) -> Vec<&'a Asset> {
    let query = filter.query.trim();
    let cat_lc = filter.category.as_deref().map(str::to_lowercase);
    let tag_lc = filter.tag.as_deref().map(str::to_lowercase);

    let mut scored: Vec<(i32, &'a Asset)> = assets
        .into_iter()
        .filter(|a| {
            if let Some(t) = filter.asset_type {
                if a.asset_type() != t {
                    return false;
                }
            }
            if filter.favorite_only && !a.favorite {
                return false;
            }
            if filter.managed_only && !a.managed {
                return false;
            }
            if let Some(ref cat) = cat_lc {
                if a.category.to_lowercase() != *cat {
                    return false;
                }
            }
            if let Some(ref tag) = tag_lc {
                if !a.tags.iter().any(|t| t.to_lowercase() == *tag) {
                    return false;
                }
            }
            true
        })
        .filter_map(|a| {
            if query.is_empty() {
                return Some((0, a));
            }
            best_score(a, query).map(|s| (s, a))
        })
        .collect();

    scored.sort_by(|(sa, a), (sb, b)| {
        b.favorite
            .cmp(&a.favorite)
            .then_with(|| sb.cmp(sa))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });

    scored.into_iter().map(|(_, a)| a).collect()
}

fn best_score(asset: &Asset, query: &str) -> Option<i32> {
    let mut best: Option<i32> = None;
    let mut consider = |haystack: &str, bonus: i32| {
        if let Some(s) = fuzzy_score(query, haystack) {
            let total = s + bonus;
            best = Some(best.map_or(total, |prev| prev.max(total)));
        }
    };

    consider(&asset.name, 40);
    consider(&asset.category, 20);
    for tag in &asset.tags {
        consider(tag, 20);
    }
    consider(&asset.description, 10);
    match &asset.data {
        AssetData::Script(d) => consider(&d.file_path.to_string_lossy(), 0),
        AssetData::Command(d) => consider(&d.executable_path.to_string_lossy(), 0),
        AssetData::Environment(d) => {
            consider(&d.key, 30);
            consider(&d.profile_id, 10);
        }
        AssetData::Alias(d) => {
            consider(&d.alias_name, 30);
            consider(&d.command, 5);
        }
        AssetData::Compose(d) => {
            consider(&d.project_name, 30);
            for svc in &d.services {
                consider(svc, 15);
            }
        }
    }
    best
}

/// Count occurrences of every non-empty tag across the given assets.
pub fn collect_tags<'a>(assets: impl IntoIterator<Item = &'a Asset>) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for asset in assets {
        for tag in &asset.tags {
            let t = tag.trim();
            if !t.is_empty() {
                *counts.entry(t.to_string()).or_insert(0) += 1;
            }
        }
    }
    counts.into_iter().collect()
}

/// Count occurrences of every non-empty category across the given assets.
pub fn collect_categories<'a>(assets: impl IntoIterator<Item = &'a Asset>) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for asset in assets {
        let c = asset.category.trim();
        if !c.is_empty() {
            *counts.entry(c.to_string()).or_insert(0) += 1;
        }
    }
    counts.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::asset::{AliasData, AssetId, ComposeData, EnvironmentData, ScriptData};

    fn make_assets() -> Vec<Asset> {
        let mut s = Asset::new(
            AssetId::script("/ws/assets/scripts/backup.sh"),
            "backup.sh",
            AssetData::Script(ScriptData {
                file_path: "/ws/assets/scripts/backup.sh".into(),
                ..Default::default()
            }),
        );
        s.category = "ops".into();
        s.tags = vec!["db".into(), "nightly".into()];
        s.managed = true;

        let mut e = Asset::new(
            AssetId::environment("prod", "DATABASE_URL"),
            "DATABASE_URL",
            AssetData::Environment(EnvironmentData {
                key: "DATABASE_URL".into(),
                value: "postgres://...".into(),
                profile_id: "prod".into(),
                secret: true,
                enabled: true,
                ..Default::default()
            }),
        );
        e.category = "db".into();
        e.tags = vec!["db".into()];
        e.favorite = true;
        e.managed = true;

        let a = Asset::new(
            AssetId::alias("zsh", "gs"),
            "gs",
            AssetData::Alias(AliasData {
                alias_name: "gs".into(),
                command: "git status".into(),
                shell: "zsh".into(),
                enabled: true,
            }),
        );

        let mut c = Asset::new(
            AssetId::compose("/ws/assets/compose/blog"),
            "blog",
            AssetData::Compose(ComposeData {
                project_name: "blog".into(),
                project_path: "/ws/assets/compose/blog".into(),
                compose_files: vec!["compose.yaml".into()],
                services: vec!["web".into(), "postgres".into()],
            }),
        );
        c.category = "ops".into();
        c.managed = true;

        vec![s, e, a, c]
    }

    #[test]
    fn filter_by_type_category_tag_and_favorite() {
        let assets = make_assets();

        let only_scripts = filter_assets(&assets, &AssetFilter::of_type(AssetType::Script));
        assert_eq!(only_scripts.len(), 1);
        assert_eq!(only_scripts[0].name, "backup.sh");

        let by_tag = filter_assets(
            &assets,
            &AssetFilter {
                tag: Some("db".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_tag.len(), 2);
        // Favorite comes first.
        assert_eq!(by_tag[0].name, "DATABASE_URL");
        assert_eq!(by_tag[1].name, "backup.sh");

        let by_cat = filter_assets(
            &assets,
            &AssetFilter {
                category: Some("OPS".into()),
                ..Default::default()
            },
        );
        assert_eq!(by_cat.len(), 2);
    }

    #[test]
    fn fuzzy_query_searches_across_services_and_alias_commands() {
        let assets = make_assets();
        let hits = filter_assets(
            &assets,
            &AssetFilter {
                query: "postgres".into(),
                ..Default::default()
            },
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "blog");

        let git_hits = filter_assets(
            &assets,
            &AssetFilter {
                query: "git".into(),
                ..Default::default()
            },
        );
        assert_eq!(git_hits.len(), 1);
        assert_eq!(git_hits[0].name, "gs");
    }

    #[test]
    fn aggregates_tags_and_categories() {
        let assets = make_assets();
        assert_eq!(
            collect_tags(&assets),
            vec![("db".into(), 2), ("nightly".into(), 1)]
        );
        assert_eq!(
            collect_categories(&assets),
            vec![("db".into(), 1), ("ops".into(), 2)]
        );
    }
}
