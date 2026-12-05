pub mod cmc_client;
pub mod credit_budget;
pub mod models;

use std::path::{Path, PathBuf};

/// Resolves a project-local file (e.g. `.env` or `terminal_settings.json`) by checking
/// the current working directory first, then walking up ancestors of `current_exe()`
/// so launching `CMC Private Quant Terminal.exe` directly from Explorer works reliably.
pub fn resolve_project_file(filename: &str) -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        let candidate = cwd.join(filename);
        if candidate.exists() {
            return candidate;
        }
    }

    if let Ok(exe_path) = std::env::current_exe() {
        let mut dir: Option<&Path> = exe_path.parent();
        for _ in 0..4 {
            let Some(d) = dir else { break };
            let candidate = d.join(filename);
            if candidate.exists() {
                return candidate;
            }
            dir = d.parent();
        }
        // If file does not exist yet (for saving settings), prefer project root if running inside target/release
        if let Some(exe_dir) = exe_path.parent() {
            let dir_name = exe_dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if matches!(dir_name, "release" | "debug") {
                if let Some(project_root) = exe_dir.parent().and_then(Path::parent) {
                    if project_root.join("Cargo.toml").exists() {
                        return project_root.join(filename);
                    }
                }
            }
        }
    }

    std::env::current_dir()
        .map(|d| d.join(filename))
        .unwrap_or_else(|_| PathBuf::from(filename))
}

/// Reads an environment variable from process env or `.env` resolved via `resolve_project_file`.
pub fn read_config_env_var(key: &str) -> String {
    if let Ok(val) = std::env::var(key) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    let dotenv_path = resolve_project_file(".env");
    let prefix = format!("{key}=");
    if let Ok(content) = std::fs::read_to_string(dotenv_path) {
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let normalized = line.strip_prefix("export ").map(str::trim).unwrap_or(line);
            if let Some(rest) = normalized.strip_prefix(&prefix) {
                let val = rest.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    return val.to_string();
                }
            }
        }
    }
    String::new()
}
