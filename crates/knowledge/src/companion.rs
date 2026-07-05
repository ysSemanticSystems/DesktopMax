use std::path::{Path, PathBuf};
use std::time::Duration;

use desktopmax_core::config::KnowledgeSourceEntry;
use tracing::{info, warn};

use crate::source::KnowledgeSource;
use crate::types::{HealthStatus, SourceHealth};
use crate::yrt::YrtKnowledgeSource;

#[derive(Debug, Clone)]
pub enum EnsureOutcome {
    AlreadyRunning,
    Started,
    Unavailable(String),
}

pub fn resolve_yrt_start_script(entry: &KnowledgeSourceEntry) -> Option<PathBuf> {
    if let Some(script) = &entry.start_script {
        let trimmed = script.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.exists() {
                return Some(path);
            }
        }
    }

    if let Ok(script) = std::env::var("DESKTOPMAX_YRT_START_SCRIPT") {
        let path = PathBuf::from(script);
        if path.exists() {
            return Some(path);
        }
    }

    if let Ok(home) = std::env::var("DESKTOPMAX_YRT_HOME") {
        let path = PathBuf::from(home).join("scripts/run.sh");
        if path.exists() {
            return Some(path);
        }
    }

    for candidate in default_yrt_install_candidates() {
        if candidate.exists() {
            return Some(candidate);
        }
    }

    None
}

fn default_yrt_install_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        paths.push(
            PathBuf::from(&home)
                .join("Documents/GitHub/YoutubeRecordAndTranscribe/scripts/run.sh"),
        );
        paths.push(
            PathBuf::from(&home)
                .join("Documents/GitHub/YoutubeRecordings/scripts/run.sh"),
        );
    }
    paths
}

pub async fn ensure_yrt_running(entry: &KnowledgeSourceEntry) -> EnsureOutcome {
    if !entry.auto_start || !entry.enabled {
        return EnsureOutcome::Unavailable(
            "YRT auto-start is disabled in config.".into(),
        );
    }

    let source = YrtKnowledgeSource::new(entry.clone());
    if health_is_ok(source.health().await) {
        return EnsureOutcome::AlreadyRunning;
    }

    let Some(script) = resolve_yrt_start_script(entry) else {
        return EnsureOutcome::Unavailable(
            "Set DESKTOPMAX_YRT_HOME or start_script in config pointing to YRT's scripts/run.sh"
                .into(),
        );
    };

    info!("starting YRT via {}", script.display());
  if let Err(e) = spawn_companion_script(&script).await {
        return EnsureOutcome::Unavailable(format!("Failed to start YRT: {e}"));
    }

    let timeout = Duration::from_secs(entry.startup_timeout_secs.max(10));
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if health_is_ok(source.health().await) {
            info!("YRT is healthy");
            return EnsureOutcome::Started;
        }
    }

    EnsureOutcome::Unavailable(format!(
        "YRT did not become ready within {}s — open {}",
        entry.startup_timeout_secs, entry.base_url
    ))
}

async fn spawn_companion_script(script: &Path) -> desktopmax_core::Result<()> {
    let parent = script
        .parent()
        .ok_or_else(|| desktopmax_core::Error::Config("invalid start script path".into()))?;

    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg(script)
        .current_dir(parent)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    #[cfg(target_family = "unix")]
    {
        use std::os::unix::process::CommandExt;
        cmd.as_std_mut().process_group(0);
    }

    cmd.spawn()
        .map(|_| ())
        .map_err(|e| desktopmax_core::Error::Other(anyhow::anyhow!("{e}")))
}

fn health_is_ok(result: desktopmax_core::Result<SourceHealth>) -> bool {
    match result {
        Ok(h) => h.status == HealthStatus::Healthy,
        Err(e) => {
            warn!("companion health check: {e}");
            false
        }
    }
}

pub async fn ensure_all_companions(section: &desktopmax_core::config::KnowledgeSection) {
    if !section.enabled {
        return;
    }
    for entry in &section.sources {
        if !entry.enabled || entry.source_type != "yrt" {
            continue;
        }
        match ensure_yrt_running(entry).await {
            EnsureOutcome::AlreadyRunning => info!("{} already running", entry.id),
            EnsureOutcome::Started => info!("{} started successfully", entry.id),
            EnsureOutcome::Unavailable(msg) => warn!("{} unavailable: {msg}", entry.id),
        }
    }
}
