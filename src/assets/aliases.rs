//! Managed shell alias assets: CRUD, shell targeting (`sh`/`bash`/`zsh`), and
//! standalone export to `<workspace>/aliases.sh`.

use std::path::PathBuf;

use crate::core::asset::{
    AliasData, Asset, AssetData, AssetId, AssetStatus, AssetType, is_valid_alias_name,
    normalize_alias_shell,
};
use crate::core::query::AssetFilter;
use crate::launch::shell_quote;
use crate::storage::Workspace;
use crate::storage::repository::WorkspaceData;

/// Create a new managed alias asset.
pub fn create_alias(
    data: &mut WorkspaceData,
    shell: &str,
    name: &str,
    command: &str,
    description: &str,
    enabled: bool,
) -> anyhow::Result<Asset> {
    let norm_shell = normalize_alias_shell(shell).map_err(anyhow::Error::msg)?;
    let name = name.trim();
    let id_shell = if norm_shell.is_empty() {
        "sh"
    } else {
        norm_shell.as_str()
    };
    let id = AssetId::alias(id_shell, name);
    let mut asset = Asset::new(
        id,
        name,
        AssetData::Alias(AliasData {
            alias_name: name.to_string(),
            command: command.to_string(),
            shell: norm_shell,
            enabled,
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

/// Update an existing managed alias asset.
pub fn update_alias(
    data: &mut WorkspaceData,
    shell: &str,
    name: &str,
    command: Option<String>,
    description: Option<String>,
    enabled: Option<bool>,
) -> anyhow::Result<Asset> {
    let norm_shell = normalize_alias_shell(shell).map_err(anyhow::Error::msg)?;
    let id_shell = if norm_shell.is_empty() {
        "sh"
    } else {
        norm_shell.as_str()
    };
    let id = AssetId::alias(id_shell, name.trim());
    let updated = data.update_asset(&id, |a| {
        if let Some(d) = description {
            a.description = d;
        }
        match &mut a.data {
            AssetData::Alias(al) => {
                if let Some(c) = command {
                    al.command = c;
                }
                if let Some(e) = enabled {
                    al.enabled = e;
                    a.status = if e {
                        AssetStatus::Ready
                    } else {
                        AssetStatus::Warning
                    };
                }
            }
            _ => anyhow::bail!("资产 {id} 不是别名类型"),
        }
        Ok(())
    })?;
    Ok(updated.clone())
}

pub fn delete_alias(data: &mut WorkspaceData, shell: &str, name: &str) -> anyhow::Result<Asset> {
    let norm_shell = normalize_alias_shell(shell).map_err(anyhow::Error::msg)?;
    let id_shell = if norm_shell.is_empty() {
        "sh"
    } else {
        norm_shell.as_str()
    };
    let id = AssetId::alias(id_shell, name.trim());
    data.delete_asset(&id)
}

pub fn list_aliases(data: &WorkspaceData) -> Vec<&Asset> {
    data.list_assets(&AssetFilter::of_type(AssetType::Alias))
}

/// Export all enabled managed aliases to `<workspace>/aliases.sh` atomically
/// through `Guard`.
///
/// Shell-specific aliases (`bash` or `zsh`) are wrapped in runtime guards so a
/// single `source <workspace>/aliases.sh` works safely in both shells.
pub fn export_aliases_sh(data: &WorkspaceData, workspace: &Workspace) -> anyhow::Result<PathBuf> {
    let target = workspace.aliases_sh_file();
    let mut out = String::new();
    out.push_str("# 由 shshelf 自动生成 — 请勿直接编辑\n");
    out.push_str("# 如需生效，可手动将下面这行加入 ~/.zshrc 或 ~/.bashrc：\n");
    out.push_str(&format!(
        "#   source {}\n\n",
        shell_quote(&target.display().to_string())
    ));

    let mut common: Vec<&AliasData> = Vec::new();
    let mut bash_only: Vec<&AliasData> = Vec::new();
    let mut zsh_only: Vec<&AliasData> = Vec::new();

    for asset in list_aliases(data) {
        if !asset.managed {
            continue;
        }
        if let AssetData::Alias(al) = &asset.data {
            if !al.enabled || !is_valid_alias_name(&al.alias_name) || al.command.trim().is_empty() {
                continue;
            }
            match al.shell.as_str() {
                "bash" => bash_only.push(al),
                "zsh" => zsh_only.push(al),
                "fish" => {} // Exported to aliases.fish instead.
                _ => common.push(al),
            }
        }
    }

    if common.is_empty() && bash_only.is_empty() && zsh_only.is_empty() {
        out.push_str("#（当前没有已启用的托管别名）\n");
    } else {
        for al in common {
            out.push_str(&format!(
                "alias {}={}\n",
                al.alias_name,
                shell_quote(&al.command)
            ));
        }
        if !bash_only.is_empty() {
            out.push_str("\nif [ -n \"${BASH_VERSION:-}\" ]; then\n");
            for al in bash_only {
                out.push_str(&format!(
                    "  alias {}={}\n",
                    al.alias_name,
                    shell_quote(&al.command)
                ));
            }
            out.push_str("fi\n");
        }
        if !zsh_only.is_empty() {
            out.push_str("\nif [ -n \"${ZSH_VERSION:-}\" ]; then\n");
            for al in zsh_only {
                out.push_str(&format!(
                    "  alias {}={}\n",
                    al.alias_name,
                    shell_quote(&al.command)
                ));
            }
            out.push_str("fi\n");
        }
    }

    workspace
        .guard()
        .write_atomic_private(&target, out.as_bytes())
        .map_err(|d| anyhow::anyhow!("导出 aliases.sh 失败: {d}"))?;
    Ok(target)
}

/// Export enabled common and Fish-specific managed aliases to
/// `<workspace>/aliases.fish` atomically with `0600` permissions.
pub fn export_aliases_fish(data: &WorkspaceData, workspace: &Workspace) -> anyhow::Result<PathBuf> {
    let target = workspace.aliases_fish_file();
    let mut out = String::new();
    out.push_str("# 由 shshelf 自动生成（Fish）— 请勿直接编辑\n");
    out.push_str("# 如需生效，可手动将下面这行加入 ~/.config/fish/config.fish：\n");
    out.push_str(&format!(
        "#   source {}\n\n",
        shell_quote(&target.display().to_string())
    ));

    let mut items: Vec<&AliasData> = Vec::new();
    for asset in list_aliases(data) {
        if !asset.managed {
            continue;
        }
        if let AssetData::Alias(al) = &asset.data {
            if !al.enabled || !is_valid_alias_name(&al.alias_name) || al.command.trim().is_empty() {
                continue;
            }
            if al.shell.is_empty() || al.shell == "fish" {
                items.push(al);
            }
        }
    }

    if items.is_empty() {
        out.push_str("#（当前没有适用于 Fish 的已启用托管别名）\n");
    } else {
        for al in items {
            out.push_str(&format!(
                "alias {} {}\n",
                al.alias_name,
                shell_quote(&al.command)
            ));
        }
    }

    workspace
        .guard()
        .write_atomic_private(&target, out.as_bytes())
        .map_err(|d| anyhow::anyhow!("导出 aliases.fish 失败: {d}"))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempWs(Workspace);

    impl TempWs {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("shshelf-alias-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let ws = Workspace::at(root);
            ws.init().unwrap();
            Self(ws)
        }
    }

    impl Drop for TempWs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.root());
        }
    }

    #[test]
    fn alias_crud_and_standalone_export_with_shell_guards() {
        let ws = TempWs::new("export");
        let mut data = WorkspaceData::new();

        create_alias(&mut data, "sh", "gs", "git status", "查看状态", true).unwrap();
        create_alias(&mut data, "zsh", "reload", "source ~/.zshrc", "", true).unwrap();
        create_alias(&mut data, "bash", "ll", "ls -la", "", false).unwrap();

        let path = export_aliases_sh(&data, &ws.0).unwrap();
        assert_eq!(path, ws.0.aliases_sh_file());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("alias gs='git status'"));
        assert!(text.contains("ZSH_VERSION"));
        assert!(text.contains("alias reload='source ~/.zshrc'"));
        // Disabled alias must not be exported.
        assert!(!text.contains("alias ll="));

        // Enable ll and re-export.
        update_alias(&mut data, "bash", "ll", None, None, Some(true)).unwrap();
        export_aliases_sh(&data, &ws.0).unwrap();
        let text2 = std::fs::read_to_string(&path).unwrap();
        assert!(text2.contains("BASH_VERSION"));
        assert!(text2.contains("alias ll='ls -la'"));

        delete_alias(&mut data, "sh", "gs").unwrap();
        assert_eq!(list_aliases(&data).len(), 2);
    }

    #[test]
    fn rejects_unsafe_alias_name_or_unknown_shell() {
        let mut data = WorkspaceData::new();
        assert!(create_alias(&mut data, "sh", "bad;rm", "ls", "", true).is_err());
        assert!(create_alias(&mut data, "nushell", "gs", "git status", "", true).is_err());
    }

    #[test]
    fn fish_export_includes_common_and_fish_aliases_only() {
        let ws = TempWs::new("fish");
        let mut data = WorkspaceData::new();
        create_alias(&mut data, "sh", "gs", "git status", "", true).unwrap();
        create_alias(&mut data, "fish", "ll", "ls -lah", "", true).unwrap();
        create_alias(&mut data, "zsh", "zonly", "echo z", "", true).unwrap();

        let p = export_aliases_fish(&data, &ws.0).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("alias gs 'git status'"));
        assert!(text.contains("alias ll 'ls -lah'"));
        assert!(!text.contains("zonly"));
    }
}
