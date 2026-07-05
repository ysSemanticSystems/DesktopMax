use std::path::PathBuf;

use desktopmax_core::AppConfig;
use desktopmax_knowledge::ensure_all_companions;
use desktopmax_memory::{ensure_memory_stack, settings_from_config};
use tauri::{AppHandle, Manager};
use tracing::{info, warn};

/// Point DesktopMax at bundled prompts/skills when running as a macOS .app.
pub fn init_bundled_resources(app: &AppHandle) {
    if std::env::var("DESKTOPMAX_ROOT").is_ok() {
        return;
    }

    if let Ok(resource_dir) = app.path().resource_dir() {
        if resource_dir.join("prompts/manifest.toml").exists() {
            std::env::set_var("DESKTOPMAX_ROOT", resource_dir.display().to_string());
            info!("using bundled resources at {}", resource_dir.display());
            return;
        }
    }

    if let Some(root) = desktopmax_core::paths::resolve_desktopmax_root() {
        std::env::set_var("DESKTOPMAX_ROOT", root.display().to_string());
    }
}

/// Create ~/.config/desktopmax/config.toml on first launch if missing.
pub fn ensure_user_config() {
    if desktopmax_core::config::discover_config_path().is_some() {
        return;
    }
    if let Ok(dir) = AppConfig::ensure_config_dir() {
        let config_path = dir.join("config.toml");
        let example = bundled_or_dev_example();
        if !config_path.exists() {
            if let Ok(body) = std::fs::read_to_string(&example) {
                let _ = std::fs::write(&config_path, body);
                info!("created default config at {}", config_path.display());
            }
        }
    }
}

fn bundled_or_dev_example() -> PathBuf {
    if let Ok(root) = std::env::var("DESKTOPMAX_ROOT") {
        let p = PathBuf::from(root).join("config.example.toml");
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("config.example.toml")
}

pub async fn start_background_services(config: &AppConfig) {
    if config.memory.enabled && config.memory.auto_start_stack {
        let script = desktopmax_core::paths::scripts_root()
            .map(|r| r.join("setup-memory.sh"))
            .unwrap_or_else(|| PathBuf::from("scripts/setup-memory.sh"));
        let settings = settings_from_config(&config.memory);
        if !ensure_memory_stack(&settings.database_url, script).await {
            warn!("memory stack is not ready — run ./scripts/setup-memory.sh or enable Docker");
        }
    }

    ensure_all_companions(&config.knowledge).await;
}
