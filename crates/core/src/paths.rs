use std::path::{Path, PathBuf};

/// Resolve the DesktopMax installation root (prompts/, skills/, scripts/).
pub fn resolve_desktopmax_root() -> Option<PathBuf> {
    if let Ok(root) = std::env::var("DESKTOPMAX_ROOT") {
        let p = PathBuf::from(root);
        if p.join("prompts/manifest.toml").exists() {
            return Some(p);
        }
    }

    if let Some(root) = resolve_macos_app_resources() {
        return Some(root);
    }

    let cwd = std::env::current_dir().ok()?;
    for candidate in [cwd.clone(), cwd.join(".."), cwd.join("../..")] {
        if candidate.join("prompts/manifest.toml").exists() {
            return Some(candidate);
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../prompts/manifest.toml");
    if manifest.exists() {
        return manifest
            .parent()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf);
    }

    None
}

/// When running as a macOS .app, resources live in Contents/Resources/.
fn resolve_macos_app_resources() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let contents = exe.parent()?.parent()?;
    if contents.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let resources = contents.join("Resources");
    if resources.join("prompts/manifest.toml").exists() {
        Some(resources)
    } else {
        None
    }
}

/// Set DESKTOPMAX_ROOT from the best available location (call before Agent::new).
pub fn init_resource_env() {
    if std::env::var("DESKTOPMAX_ROOT").is_ok() {
        return;
    }
    if let Some(root) = resolve_desktopmax_root() {
        std::env::set_var("DESKTOPMAX_ROOT", root.display().to_string());
    }
}

pub fn prompts_root() -> Option<PathBuf> {
    resolve_desktopmax_root().map(|r| r.join("prompts"))
}

pub fn skills_root() -> Option<PathBuf> {
    resolve_desktopmax_root().map(|r| r.join("skills"))
}

pub fn scripts_root() -> Option<PathBuf> {
    resolve_desktopmax_root().map(|r| r.join("scripts"))
}
