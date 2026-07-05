use std::path::{Path, PathBuf};

pub fn read_file(base: &Path, path: &str) -> Result<String, String> {
    let full = resolve(base, path);
    std::fs::read_to_string(&full).map_err(|e| format!("Failed to read {}: {e}", full.display()))
}

pub fn write_file(base: &Path, path: &str, content: &str) -> Result<String, String> {
    let full = resolve(base, path);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&full, content).map_err(|e| e.to_string())?;
    Ok(format!("Wrote {}", full.display()))
}

pub fn glob_search(base: &Path, pattern: &str) -> Result<String, String> {
    let full_pattern = base.join(pattern);
    let paths: Vec<_> = glob::glob(&full_pattern.to_string_lossy())
        .map_err(|e| e.to_string())?
        .filter_map(|p| p.ok())
        .map(|p| p.display().to_string())
        .take(200)
        .collect();
    Ok(paths.join("\n"))
}

fn resolve(base: &Path, path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() {
        p
    } else {
        base.join(p)
    }
}
