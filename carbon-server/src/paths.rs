//! Centralised, env-overridable locations for the panel's on-disk state.
//!
//! Every JSON state file (auth config, MCP tokens, cron jobs, deploy pipelines,
//! Cloudflare config, activity log) lives under one directory. It defaults to
//! the production `/etc/carbon-panel`, but may be relocated with the
//! `CARBON_CONFIG_DIR` environment variable so the panel can run as a non-root
//! user or on a development machine.
use std::{path::PathBuf, sync::OnceLock};

/// Production location of the panel state directory.
pub const DEFAULT_CONFIG_DIR: &str = "/etc/carbon-panel";

static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The directory holding the panel's state files.
pub fn config_dir() -> &'static PathBuf {
    CONFIG_DIR.get_or_init(|| {
        std::env::var("CARBON_CONFIG_DIR")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG_DIR))
    })
}

/// Absolute path to a state file inside [`config_dir`].
pub fn config_file(name: &str) -> PathBuf {
    config_dir().join(name)
}
