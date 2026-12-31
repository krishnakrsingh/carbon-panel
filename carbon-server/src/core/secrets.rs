//! Encryption at rest for stored credentials (`Phase 2 - secrets at rest`).
//!
//! Secret fields on persisted configuration structs use the serde helpers in
//! [`sealed_string`] / [`sealed_opt_string`], which transparently encrypt on
//! save and decrypt on load. Legacy plaintext values (no `enc:v1:` prefix)
//! still load and are encrypted the next time the record is written; startup
//! calls [`migrate_at_rest`] so existing configs are sealed immediately.
//!
//! Key management:
//! - `CARBON_SECRET_KEY` env var (64 hex chars = 32 bytes) takes precedence,
//!   for operators who keep keys in their secret manager.
//! - Otherwise a random 32-byte key is generated once at
//!   `<config-dir>/secret.key` (`0600`).
//!
//! Cipher: XChaCha20-Poly1305 (AEAD) with a fresh 24-byte random nonce per
//! value. Format: `enc:v1:<hex(nonce || ciphertext || tag)>`.

use chacha20poly1305::{
    aead::{Aead, KeyInit},
    Key, XChaCha20Poly1305, XNonce,
};
use rand_core::{OsRng, RngCore};
use std::sync::OnceLock;

pub const ENC_PREFIX: &str = "enc:v1:";
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

#[cfg(not(test))]
fn key_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("secret.key")
}

fn parse_key_hex(raw: &str) -> Option<[u8; KEY_LEN]> {
    let t = raw.trim();
    if t.len() != KEY_LEN * 2 {
        return None;
    }
    let mut key = [0u8; KEY_LEN];
    hex::decode_to_slice(t, &mut key).ok()?;
    Some(key)
}

fn load_or_create_key() -> Result<[u8; KEY_LEN], String> {
    if let Ok(v) = std::env::var("CARBON_SECRET_KEY") {
        if !v.trim().is_empty() {
            return parse_key_hex(&v).ok_or_else(|| {
                "CARBON_SECRET_KEY must be 64 hex characters (32 bytes)".to_string()
            });
        }
    }
    // Unit tests use a fixed in-memory key so they never touch the host's
    // config directory; production/test binaries always read or create the
    // key file (or env var).
    #[cfg(test)]
    {
        Ok([0x42u8; KEY_LEN])
    }
    #[cfg(not(test))]
    {
        load_or_create_key_from_disk()
    }
}

#[cfg(not(test))]
fn load_or_create_key_from_disk() -> Result<[u8; KEY_LEN], String> {
    let path = key_path();
    if let Ok(raw) = std::fs::read_to_string(&path) {
        return parse_key_hex(&raw)
            .ok_or_else(|| format!("secret key file {} is invalid", path.display()));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "could not create config dir {} for secret key: {e}",
                parent.display()
            )
        })?;
    }
    let mut key = [0u8; KEY_LEN];
    OsRng.fill_bytes(&mut key);
    let encoded = hex::encode(key);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut f) => {
                f.write_all(encoded.as_bytes())
                    .and_then(|_| f.write_all(b"\n"))
                    .map_err(|e| format!("failed to write secret key {}: {e}", path.display()))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let raw = std::fs::read_to_string(&path)
                    .map_err(|e| format!("failed to read secret key {}: {e}", path.display()))?;
                return parse_key_hex(&raw)
                    .ok_or_else(|| format!("secret key file {} is invalid", path.display()));
            }
            Err(e) => {
                return Err(format!(
                    "failed to create secret key {}: {e}",
                    path.display()
                ))
            }
        }
    }
    #[cfg(not(unix))]
    {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(encoded.as_bytes())
                    .and_then(|_| f.write_all(b"\n"))
                    .map_err(|e| format!("failed to write secret key {}: {e}", path.display()))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let raw = std::fs::read_to_string(&path)
                    .map_err(|e| format!("failed to read secret key {}: {e}", path.display()))?;
                return parse_key_hex(&raw)
                    .ok_or_else(|| format!("secret key file {} is invalid", path.display()));
            }
            Err(e) => {
                return Err(format!(
                    "failed to create secret key {}: {e}",
                    path.display()
                ))
            }
        }
    }
    Ok(key)
}

fn master_key() -> Result<[u8; KEY_LEN], String> {
    static KEY: OnceLock<Result<[u8; KEY_LEN], String>> = OnceLock::new();
    KEY.get_or_init(load_or_create_key)
        .as_ref()
        .map(|k| *k)
        .map_err(|e| e.clone())
}

/// Encrypt `plaintext` with an explicit 32-byte key. Empty and already-sealed
/// values are returned unchanged so this is safe to apply during migration.
pub fn seal_with_key(key: &[u8; KEY_LEN], plaintext: &str) -> Result<String, String> {
    if plaintext.is_empty() || plaintext.starts_with(ENC_PREFIX) {
        return Ok(plaintext.to_string());
    }
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce);
    let ciphertext = cipher
        .encrypt(XNonce::from_slice(&nonce), plaintext.as_bytes())
        .map_err(|_| "secret encryption failed".to_string())?;
    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(format!("{ENC_PREFIX}{}", hex::encode(out)))
}

/// Decrypt a sealed value with an explicit key. Plaintext values without the
/// `enc:v1:` prefix are returned as-is for backward compatibility.
pub fn open_with_key(key: &[u8; KEY_LEN], stored: &str) -> Result<String, String> {
    if stored.is_empty() || !stored.starts_with(ENC_PREFIX) {
        return Ok(stored.to_string());
    }
    let raw = hex::decode(&stored[ENC_PREFIX.len()..])
        .map_err(|_| "stored secret is not valid hex".to_string())?;
    if raw.len() <= NONCE_LEN {
        return Err("stored secret is truncated".into());
    }
    let (nonce, ciphertext) = raw.split_at(NONCE_LEN);
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let plaintext = cipher
        .decrypt(XNonce::from_slice(nonce), ciphertext)
        .map_err(|_| "secret decryption failed (wrong key or corrupted value)".to_string())?;
    String::from_utf8(plaintext).map_err(|_| "decrypted secret is not valid UTF-8".to_string())
}

pub fn seal(plaintext: &str) -> Result<String, String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    seal_with_key(&master_key()?, plaintext)
}

pub fn open(stored: &str) -> Result<String, String> {
    if stored.is_empty() || !stored.starts_with(ENC_PREFIX) {
        return Ok(stored.to_string());
    }
    open_with_key(&master_key()?, stored)
}

/// Serde adapter for `String` fields that must be encrypted at rest.
pub mod sealed_string {
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(clippy::ptr_arg)]
    pub fn serialize<S: Serializer>(value: &String, serializer: S) -> Result<S::Ok, S::Error> {
        let sealed = super::seal(value).map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&sealed)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        let raw = String::deserialize(deserializer)?;
        super::open(&raw).map_err(serde::de::Error::custom)
    }
}

/// Serde adapter for `Option<String>` secret fields.
pub mod sealed_opt_string {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        value: &Option<String>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(v) => {
                let sealed = super::seal(v).map_err(serde::ser::Error::custom)?;
                serializer.serialize_some(&sealed)
            }
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<String>, D::Error> {
        let raw = Option::<String>::deserialize(deserializer)?;
        match raw {
            Some(v) => super::open(&v).map(Some).map_err(serde::de::Error::custom),
            None => Ok(None),
        }
    }
}

/// Encrypt plaintext secret fields in an already-serialized JSON document for
/// legacy migration. Paths are JSON pointers into objects/arrays; missing
/// paths are ignored.
pub fn seal_json_paths(value: &mut serde_json::Value, paths: &[&str]) {
    for ptr in paths {
        let segs: Vec<&str> = ptr
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        seal_at(value, &segs);
    }
}

fn seal_at(value: &mut serde_json::Value, segs: &[&str]) {
    let Some((head, rest)) = segs.split_first() else {
        seal_json_value(value);
        return;
    };
    match value {
        serde_json::Value::Object(map) => {
            if *head == "*" {
                for v in map.values_mut() {
                    seal_at(v, rest);
                }
            } else if let Some(v) = map.get_mut(*head) {
                seal_at(v, rest);
            }
        }
        serde_json::Value::Array(items) => {
            if *head == "*" {
                for v in items.iter_mut() {
                    seal_at(v, rest);
                }
            } else if let Ok(idx) = head.parse::<usize>() {
                if let Some(v) = items.get_mut(idx) {
                    seal_at(v, rest);
                }
            }
        }
        _ => {}
    }
}

/// Inverse of [`seal_json_paths`]: decrypt sealed values at the given JSON
/// paths (wildcards supported). Plaintext values pass through unchanged.
pub fn open_json_paths(value: &mut serde_json::Value, paths: &[&str]) {
    for ptr in paths {
        let segs: Vec<&str> = ptr
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        open_at(value, &segs);
    }
}

fn open_at(value: &mut serde_json::Value, segs: &[&str]) {
    let Some((head, rest)) = segs.split_first() else {
        open_json_value(value);
        return;
    };
    match value {
        serde_json::Value::Object(map) => {
            if *head == "*" {
                for v in map.values_mut() {
                    open_at(v, rest);
                }
            } else if let Some(v) = map.get_mut(*head) {
                open_at(v, rest);
            }
        }
        serde_json::Value::Array(items) => {
            if *head == "*" {
                for v in items.iter_mut() {
                    open_at(v, rest);
                }
            } else if let Ok(idx) = head.parse::<usize>() {
                if let Some(v) = items.get_mut(idx) {
                    open_at(v, rest);
                }
            }
        }
        _ => {}
    }
}

fn open_json_value(target: &mut serde_json::Value) {
    match target {
        serde_json::Value::String(s) => {
            if let Ok(plain) = open(s) {
                *s = plain;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                open_json_value(item);
            }
        }
        _ => {}
    }
}

fn seal_json_value(target: &mut serde_json::Value) {
    match target {
        serde_json::Value::String(s) => {
            if let Ok(sealed) = seal(s) {
                *s = sealed;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                seal_json_value(item);
            }
        }
        _ => {}
    }
}

/// Secret field pointers per state-store registry. Used for one-time migration
/// of plaintext state written before encryption-at-rest existed.
pub fn secret_json_pointers(name: &str) -> &'static [&'static str] {
    match name {
        "config" => &["/session_secret", "/totp_secret", "/totp_pending_secret"],
        "github" => &["/access_token"],
        "github-app" => &["/pem", "/webhook_secret"],
        "cloudflare" => &["/api_token"],
        "deploys" => &["/*/webhook_secret", "/*/env_vars"],
        "notifications" => &[
            "/settings/webhook_url",
            "/settings/telegram_bot_token",
            "/settings/discord_webhook_url",
            "/settings/slack_webhook_url",
            "/settings/gotify_url",
            "/settings/gotify_token",
            "/settings/ntfy_url",
            "/settings/ntfy_token",
        ],
        _ => &[],
    }
}

/// One-time startup migration: seal all plaintext secret fields in existing
/// state-store registries. Idempotent; already-sealed values are untouched.
pub fn migrate_at_rest() {
    let cfg_dir = crate::platform::paths::config_dir();
    let names = [
        ("config", "config.json"),
        ("github", "github.json"),
        ("github-app", "github-app.json"),
        ("cloudflare", "cloudflare.json"),
        ("deploys", "deploys.json"),
        ("notifications", "notifications.json"),
    ];
    for (key, file) in names {
        let path = cfg_dir.join(file);
        let Some(bytes) = crate::store::state_db::registry_bytes(key, &path) else {
            continue;
        };
        let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let before = value.clone();
        seal_json_paths(&mut value, secret_json_pointers(key));
        if value == before {
            continue;
        }
        let Ok(encoded) = serde_json::to_vec_pretty(&value) else {
            continue;
        };
        match crate::store::state_db::save_encoded(key, &path, &encoded) {
            Ok(()) => crate::core::log::info(
                "secrets",
                &format!("encrypted stored secrets in registry '{key}'"),
            ),
            Err(e) => crate::core::log::error(
                "secrets",
                &format!("failed to encrypt stored secrets in registry '{key}': {e}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open_roundtrip_with_explicit_key() {
        let key = [7u8; 32];
        let sealed = seal_with_key(&key, "super-secret-token").unwrap();
        assert!(sealed.starts_with(ENC_PREFIX));
        assert!(!sealed.contains("super-secret-token"));
        assert_eq!(open_with_key(&key, &sealed).unwrap(), "super-secret-token");
        // Fresh nonce each time.
        let sealed2 = seal_with_key(&key, "super-secret-token").unwrap();
        assert_ne!(sealed, sealed2);
    }

    #[test]
    fn idempotent_seal_preserves_sealed_and_plaintext_passes_through() {
        let key = [9u8; 32];
        let sealed = seal_with_key(&key, "abc").unwrap();
        assert_eq!(seal_with_key(&key, &sealed).unwrap(), sealed);
        assert_eq!(open_with_key(&key, "legacy-plain").unwrap(), "legacy-plain");
        assert_eq!(seal_with_key(&key, "").unwrap(), "");
        assert_eq!(open_with_key(&key, "").unwrap(), "");
    }

    #[test]
    fn wrong_key_or_tampering_fails() {
        let key = [1u8; 32];
        let other = [2u8; 32];
        let sealed = seal_with_key(&key, "secret").unwrap();
        assert!(open_with_key(&other, &sealed).is_err());
        let mut tampered = sealed.clone().into_bytes();
        let last = tampered.len() - 1;
        tampered[last] = if tampered[last] == b'0' { b'1' } else { b'0' };
        let tampered = String::from_utf8(tampered).unwrap();
        assert!(open_with_key(&key, &tampered).is_err());
    }

    #[test]
    fn legacy_plaintext_config_deserializes_and_reencrypts() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Demo {
            #[serde(with = "super::sealed_string")]
            token: String,
            #[serde(default, with = "super::sealed_opt_string")]
            opt: Option<String>,
        }
        let legacy: Demo =
            serde_json::from_str(r#"{"token":"plain-token","opt":"plain-opt"}"#).unwrap();
        assert_eq!(legacy.token, "plain-token");
        assert_eq!(legacy.opt.as_deref(), Some("plain-opt"));
        let json = serde_json::to_string(&legacy).unwrap();
        assert!(!json.contains("plain-token"));
        assert!(!json.contains("plain-opt"));
        let back: Demo = serde_json::from_str(&json).unwrap();
        assert_eq!(back.token, "plain-token");
        assert_eq!(back.opt.as_deref(), Some("plain-opt"));
    }

    #[test]
    fn migration_pointers_cover_arrays_and_objects() {
        let mut deploys = serde_json::json!([
            {"webhook_secret": "s1", "env_vars": "API_KEY=abc"},
            {"webhook_secret": "s2", "env_vars": ""}
        ]);
        seal_json_paths(&mut deploys, secret_json_pointers("deploys"));
        let s = deploys.to_string();
        assert!(!s.contains("s1"));
        assert!(!s.contains("s2"));
        assert!(!s.contains("API_KEY=abc"));
        // Already-sealed values stay stable (idempotent migration).
        let first = s.clone();
        seal_json_paths(&mut deploys, secret_json_pointers("deploys"));
        assert_eq!(deploys.to_string(), first);
    }

    #[test]
    fn nested_object_pointers_are_sealed() {
        let mut doc = serde_json::json!({
            "settings": {
                "telegram_bot_token": "tg-token",
                "ntfy_token": "ntfy-token",
                "events": ["disk"]
            },
            "items": []
        });
        seal_json_paths(&mut doc, secret_json_pointers("notifications"));
        let s = doc.to_string();
        assert!(!s.contains("tg-token"));
        assert!(!s.contains("ntfy-token"));
        assert!(s.contains("\"disk\""));
    }

    #[test]
    fn secret_pointer_table_covers_sensitive_registries() {
        for name in [
            "config",
            "github",
            "github-app",
            "cloudflare",
            "deploys",
            "notifications",
        ] {
            assert!(!secret_json_pointers(name).is_empty(), "{name}");
        }
        assert!(secret_json_pointers("sites").is_empty());
    }
}
