use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tracing::{info, warn};

/// Start the Docker memory stack via setup-memory.sh if not already reachable.
pub async fn ensure_memory_stack(database_url: &str, script: PathBuf) -> bool {
    if crate::health_check(database_url).await.is_ok() {
        info!("memory database already reachable");
        return true;
    }

    if !script.exists() {
        warn!("memory setup script not found: {}", script.display());
        return false;
    }

    info!("starting memory stack via {}", script.display());
    let root = script
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from);

    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg(&script).stdin(Stdio::null());

    if let Some(dir) = root {
        cmd.current_dir(dir);
    }

    match cmd.output().await {
        Ok(output) if output.status.success() => {
            info!("memory stack setup finished");
        }
        Ok(output) => {
            warn!(
                "memory setup exited {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        Err(e) => {
            warn!("memory setup failed: {e}");
            return false;
        }
    }

    for _ in 0..30 {
        if crate::health_check(database_url).await.is_ok() {
            return true;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }

    false
}
