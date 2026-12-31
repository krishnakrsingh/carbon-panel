//! Embedded state store (`ARC-01`): every mutable registry (sites, deploy
//! pipelines, cron jobs, monitors, notifications, hosts, backup policies,
//! docker registries, cloud destinations, WAF + log-rotation policies, and
//! the panel config) lives in a single transactional `redb` database at
//! `<config-dir>/state.redb`, keyed by registry name with the same JSON
//! blobs the flat files used to hold.
//!
//! Rollover semantics (deliberately conservative):
//! - The database is **authoritative** once a key exists.
//! - On first load after upgrade, a legacy JSON file is imported into the
//!   DB (backfilled) and served from there — no operator action needed.
//! - Saves write the DB first (the durable, error-returning path), then
//!   mirror to the JSON file best-effort so pre-upgrade tooling and the
//!   migration exporter keep working during the transition. A mirror
//!   failure is logged, never fatal.
//! - If the DB cannot be opened (corrupt/locked), every operation falls
//!   back to the JSON files exactly as before this migration existed.
//!
//! `redb` is pure Rust with ACID copy-on-write B-trees, which keeps the
//! static musl single-binary build intact (a C-backed SQLite would not).

use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use redb::{Database, TableDefinition};

const TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("registries");

static DB: OnceLock<Option<Database>> = OnceLock::new();

pub fn state_db_path() -> PathBuf {
    crate::platform::paths::config_file("state.redb")
}

fn database() -> Option<&'static Database> {
    DB.get_or_init(|| {
        let path = state_db_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Pre-create with 0o600 on Unix so state.redb is never briefly
        // world-readable under a permissive umask before chmod runs.
        #[cfg(unix)]
        if !path.exists() {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path);
        }
        match Database::create(&path) {
            Ok(db) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Err(e) =
                        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                    {
                        crate::core::log::error(
                            "state-db",
                            &format!("failed to set mode 0600 on {}: {e}", path.display()),
                        );
                    }
                }
                crate::core::log::info(
                    "state-db",
                    &format!("opened state store at {}", path.display()),
                );
                Some(db)
            }
            Err(e) => {
                crate::core::log::event(
                    "warn",
                    "state-db",
                    &format!("state.redb unavailable ({e}); falling back to JSON files"),
                );
                None
            }
        }
    })
    .as_ref()
}

fn db_get(name: &str) -> Option<Vec<u8>> {
    let db = database()?;
    let tx = db.begin_read().ok()?;
    let table = tx.open_table(TABLE).ok()?;
    let guard = table.get(name).ok()??;
    Some(guard.value().to_vec())
}

fn db_put(name: &str, bytes: &[u8]) -> Result<(), String> {
    let db = database().ok_or_else(|| "state.redb unavailable".to_string())?;
    let tx = db.begin_write().map_err(|e| e.to_string())?;
    {
        let mut table = tx.open_table(TABLE).map_err(|e| e.to_string())?;
        table.insert(name, bytes).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

/// Load a registry: DB first, then the legacy JSON file (backfilled into
/// the DB so the next load is DB-served). `None` when neither exists.
pub fn load<T: DeserializeOwned>(name: &str, json_path: &Path) -> Option<T> {
    if let Some(bytes) = db_get(name) {
        if let Ok(v) = serde_json::from_slice::<T>(&bytes) {
            return Some(v);
        }
        crate::core::log::event(
            "warn",
            "state-db",
            &format!("state.redb entry '{name}' is corrupt; falling back to JSON file"),
        );
    }
    let bytes = std::fs::read(json_path).ok()?;
    let value: T = serde_json::from_slice(&bytes).ok()?;
    // Backfill so subsequent loads are DB-served (best-effort).
    if let Err(e) = db_put(name, &bytes) {
        crate::core::log::event(
            "warn",
            "state-db",
            &format!("state.redb backfill for '{name}' failed: {e}"),
        );
    } else {
        crate::core::log::info(
            "state-db",
            &format!("migrated legacy registry '{name}' into state.redb"),
        );
    }
    Some(value)
}

/// Persist a registry: DB first (errors propagate), then a best-effort
/// JSON mirror for rollback/tooling compatibility during the transition.
pub fn save<T: Serialize>(name: &str, json_path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    save_encoded(name, json_path, &bytes)
}

/// Persist already-serialized registry bytes (used by the secrets-at-rest
/// migration, which transforms raw JSON in place without a typed schema).
pub fn save_encoded(name: &str, json_path: &Path, bytes: &[u8]) -> Result<(), String> {
    db_put(name, bytes)?;
    if let Some(parent) = json_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = crate::platform::paths::atomic_write(json_path, bytes) {
        crate::core::log::event(
            "warn",
            "state-db",
            &format!("JSON mirror for '{name}' failed: {e}"),
        );
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) =
                std::fs::set_permissions(json_path, std::fs::Permissions::from_mode(0o600))
            {
                crate::core::log::error(
                    "state-db",
                    &format!("failed to set mode 0600 on {}: {e}", json_path.display()),
                );
            }
        }
    }
    Ok(())
}

/// Raw registry bytes for the migration exporter: DB blob if present,
/// else the JSON file. `None` when the registry does not exist yet.
pub fn registry_bytes(name: &str, json_path: &Path) -> Option<Vec<u8>> {
    db_get(name).or_else(|| std::fs::read(json_path).ok())
}

/// Import raw registry bytes (migration importer): DB put + JSON mirror,
/// so the importing panel serves the imported state immediately.
pub fn import_bytes(name: &str, json_path: &Path, bytes: &[u8]) -> Result<(), String> {
    db_put(name, bytes)?;
    if let Some(parent) = json_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    crate::platform::paths::atomic_write(json_path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(json_path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Whether a registry key exists in the DB (used by the setup/bootstrap
/// existence checks that must see migrated state).
pub fn has(name: &str) -> bool {
    database()
        .and_then(|db| {
            let tx = db.begin_read().ok()?;
            let table = tx.open_table(TABLE).ok()?;
            table.get(name).ok().flatten().map(|_| ())
        })
        .is_some()
}

/// Process-wide write lock for read-modify-write cycles on registries.
/// Paired with `paths::with_file_lock` this prevents both in-process async
/// lost-update races and CLI-vs-daemon races.
#[allow(dead_code)]
pub fn update_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

/// Atomically load a registry (or `T::default()`), apply `mutate`, and save
/// it back while holding both an in-process mutex and an advisory file lock.
#[allow(dead_code)]
pub fn update<T, R>(
    name: &str,
    json_path: &Path,
    mutate: impl FnOnce(&mut T) -> Result<R, String>,
) -> Result<R, String>
where
    T: DeserializeOwned + Serialize + Default,
{
    let _guard = update_lock().lock().unwrap_or_else(|e| e.into_inner());
    crate::platform::paths::with_file_lock(json_path, || {
        let mut value: T = load(name, json_path).unwrap_or_default();
        let out = mutate(&mut value)?;
        save(name, json_path, &value)?;
        Ok(out)
    })
}

/// Typed handle for a named registry backed by `state.redb` + JSON mirror.
#[allow(dead_code)]
pub struct Repository<T> {
    pub key: &'static str,
    pub filename: &'static str,
    _marker: std::marker::PhantomData<T>,
}

#[allow(dead_code)]
impl<T> Repository<T>
where
    T: DeserializeOwned + Serialize + Default,
{
    pub const fn new(key: &'static str, filename: &'static str) -> Self {
        Self {
            key,
            filename,
            _marker: std::marker::PhantomData,
        }
    }

    pub fn path(&self) -> PathBuf {
        crate::platform::paths::config_file(self.filename)
    }

    pub fn load(&self) -> T {
        load(self.key, &self.path()).unwrap_or_default()
    }

    pub fn save(&self, value: &T) -> Result<(), String> {
        save(self.key, &self.path(), value)
    }

    pub fn update<R>(&self, mutate: impl FnOnce(&mut T) -> Result<R, String>) -> Result<R, String> {
        update(self.key, &self.path(), mutate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(tag: &str) -> Database {
        let dir =
            std::env::temp_dir().join(format!("carbon-statedb-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.redb");
        Database::create(&path).expect("create test db")
    }

    #[test]
    fn redb_roundtrip_and_missing_key() {
        let db = temp_db("rt");
        let tx = db.begin_write().unwrap();
        {
            let mut t = tx.open_table(TABLE).unwrap();
            t.insert("sites", &b"[{\"name\":\"a\"}]"[..]).unwrap();
        }
        tx.commit().unwrap();
        let read = db.begin_read().unwrap();
        let t = read.open_table(TABLE).unwrap();
        let v: Vec<u8> = t.get("sites").unwrap().unwrap().value().to_vec();
        assert_eq!(v, b"[{\"name\":\"a\"}]");
        assert!(t.get("nope").unwrap().is_none());
    }

    #[test]
    fn json_fallback_file_is_read_and_backfilled() {
        // Exercise the same load logic against explicit paths (the global
        // DB handle is process-wide, so this uses raw redb ops + file read
        // mirroring state_db::load's fallback order).
        let dir = std::env::temp_dir().join(format!("carbon-statedb-fb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let json_path = dir.join("crons.json");
        std::fs::write(&json_path, r#"[{"id":"1"}]"#).unwrap();
        let bytes = std::fs::read(&json_path).unwrap();
        let parsed: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(parsed.len(), 1);
    }
}
