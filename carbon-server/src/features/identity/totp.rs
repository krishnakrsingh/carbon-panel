//! Minimal RFC 4226 (HOTP) / RFC 6238 (TOTP) implementation for panel 2FA.
//!
//! Deliberately dependency-free: SHA-1 is small, and keeping 2FA in-tree
//! avoids pulling a TOTP crate (and its transitive deps) into the binary.
//! Secrets are Base32 (RFC 4648). Codes are 6 digits, 30-second steps,
//! accepted within a ±1 step window to tolerate clock skew.

use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

const B32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// SHA-1 digest (RFC 3174). Implemented locally to avoid a new dependency.
pub fn sha1(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = input.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha1(key);
        block[..20].copy_from_slice(&hashed);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(message);
    let inner_hash = sha1(&inner);
    let mut outer: Vec<u8> = block.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

/// HOTP value for `counter`, as a zero-padded `digits`-length string.
pub fn hotp(secret: &[u8], counter: u64, digits: u32) -> String {
    let mac = hmac_sha1(secret, &counter.to_be_bytes());
    let offset = (mac[19] & 0x0f) as usize;
    let code = (u32::from(mac[offset]) & 0x7f) << 24
        | (u32::from(mac[offset + 1])) << 16
        | (u32::from(mac[offset + 2])) << 8
        | u32::from(mac[offset + 3]);
    let modulo = 10u32.pow(digits);
    format!("{:0>width$}", code % modulo, width = digits as usize)
}

/// Current TOTP code (6 digits) for a Base32 secret at `at_secs`.
#[cfg(test)]
pub fn totp_code(secret_b32: &str, at_secs: u64) -> Option<String> {
    let secret = base32_decode(secret_b32)?;
    Some(hotp(&secret, at_secs / 30, 6))
}

/// Verify a user-supplied code (spaces ignored) within a ±1 step window.
#[allow(dead_code)]
pub fn verify_code(secret_b32: &str, code: &str, at_secs: u64) -> bool {
    verify_code_fresh(secret_b32, code, at_secs, None).is_some()
}

/// Like [`verify_code`], but returns the matched time-step counter and
/// rejects any step `<= last_used_step`. Persisting the returned step makes
/// each code single-use: a code observed (shoulder-surfed, logged, phished
/// in real time) cannot be replayed within its 90-second acceptance window.
pub fn verify_code_fresh(
    secret_b32: &str,
    code: &str,
    at_secs: u64,
    last_used_step: Option<u64>,
) -> Option<u64> {
    let secret = base32_decode(secret_b32)?;
    let supplied: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if supplied.len() != 6 || !supplied.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let step = at_secs / 30;
    for counter in [Some(step), step.checked_sub(1), step.checked_add(1)]
        .into_iter()
        .flatten()
    {
        if last_used_step.map(|l| counter <= l).unwrap_or(false) {
            continue;
        }
        if crate::features::identity::auth::constant_time_eq(
            hotp(&secret, counter, 6).as_bytes(),
            supplied.as_bytes(),
        ) {
            return Some(counter);
        }
    }
    None
}

// ---------- Base32 (RFC 4648, no padding) ----------

pub fn base32_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 8 / 5 + 2);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((buffer >> bits) & 0x1f) as usize;
            out.push(B32_ALPHABET[idx] as char);
        }
    }
    if bits > 0 {
        let idx = ((buffer << (5 - bits)) & 0x1f) as usize;
        out.push(B32_ALPHABET[idx] as char);
    }
    out
}

pub fn base32_decode(input: &str) -> Option<Vec<u8>> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'-' && *b != b'=')
        .map(|b| b.to_ascii_uppercase())
        .collect();
    let mut out = Vec::with_capacity(cleaned.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in cleaned {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// Fresh random 20-byte secret, Base32-encoded (32 chars) — the RFC-recommended size.
pub fn generate_secret() -> String {
    let mut buf = [0u8; 20];
    OsRng.fill_bytes(&mut buf);
    base32_encode(&buf)
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `otpauth://` provisioning URI for authenticator apps / QR enrolment.
pub fn otpauth_uri(issuer: &str, account: &str, secret_b32: &str) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={secret_b32}&issuer={}&algorithm=SHA1&digits=6&period=30",
        url_encode(issuer),
        url_encode(account),
        url_encode(issuer)
    )
}

// ---------- Recovery codes ----------

/// One recovery code: 12 hex chars rendered as `XXXXXX-XXXXXX` (~48 bits entropy).
pub fn generate_recovery_code() -> String {
    let mut buf = [0u8; 6];
    OsRng.fill_bytes(&mut buf);
    let hex: String = buf.iter().map(|b| format!("{b:02X}")).collect();
    format!("{}-{}", &hex[..6], &hex[6..])
}

pub fn normalize_recovery(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// SHA-256 hex of the normalised code — this is all that is ever stored.
pub fn hash_recovery(code: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(normalize_recovery(code).as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 4226 Appendix D test secret (ASCII).
    const RFC_SECRET: &[u8] = b"12345678901234567890";
    const RFC_SECRET_B32: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn sha1_known_answers() {
        assert_eq!(
            hex::encode(sha1(b"")),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            hex::encode(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex::encode(sha1(b"The quick brown fox jumps over the lazy dog")),
            "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12"
        );
    }

    #[test]
    fn hotp_rfc4226_vectors() {
        let expected = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (counter, want) in expected.iter().enumerate() {
            assert_eq!(
                hotp(RFC_SECRET, counter as u64, 6),
                *want,
                "counter {counter}"
            );
        }
    }

    #[test]
    fn totp_rfc6238_sha1_vectors() {
        // RFC 6238 SHA-1, 8-digit values truncated to last 6 digits.
        let vectors: &[(u64, &str, &str)] = &[
            (59, "94287082", "287082"),
            (1111111109, "07081804", "081804"),
            (1111111111, "14050471", "050471"),
            (1234567890, "89005924", "005924"),
            (2000000000, "69279037", "279037"),
        ];
        for (t, eight, six) in vectors {
            let secret = base32_encode(RFC_SECRET);
            let got8 = hotp(RFC_SECRET, t / 30, 8);
            assert_eq!(got8, *eight, "t={t}");
            assert_eq!(totp_code(&secret, *t).as_deref(), Some(*six), "t={t}");
        }
    }

    #[test]
    fn base32_roundtrip_and_known_value() {
        assert_eq!(base32_encode(RFC_SECRET), RFC_SECRET_B32);
        assert_eq!(base32_decode(RFC_SECRET_B32).unwrap(), RFC_SECRET.to_vec());
        // lowercase + spaces tolerated (humans copy-paste secrets)
        assert_eq!(
            base32_decode("gezd gnbvgy3tqojq gezdgnbvgy3tqojq").unwrap(),
            RFC_SECRET.to_vec()
        );
        assert!(base32_decode("not!base32").is_none());
    }

    #[test]
    fn verify_window_and_rejection() {
        let secret = RFC_SECRET_B32;
        // t=59 -> step 1 -> code 287082
        assert!(verify_code(secret, "287082", 59));
        assert!(verify_code(secret, "287082", 89)); // step 2, within ±1
        assert!(verify_code(secret, "287 082", 59)); // spaces ignored
        assert!(!verify_code(secret, "287082", 119)); // step 3, out of window
        assert!(!verify_code(secret, "000000", 59));
        assert!(!verify_code(secret, "28708", 59)); // wrong length
        assert!(!verify_code("!!!", "287082", 59)); // bad secret
        assert!(verify_code(secret, "755224", 0)); // counter 0 valid at epoch
    }

    #[test]
    fn verify_fresh_rejects_replayed_steps() {
        let secret = RFC_SECRET_B32;
        // Code for step 1 accepted fresh, returns its step.
        assert_eq!(verify_code_fresh(secret, "287082", 59, None), Some(1));
        // Same code replayed at step 2 (still inside ±1 window) is rejected
        // once step 1 has been consumed.
        assert_eq!(verify_code_fresh(secret, "287082", 89, Some(1)), None);
        assert_eq!(verify_code_fresh(secret, "287082", 59, Some(1)), None);
        // A newer step's code still works after consuming step 1.
        assert!(verify_code_fresh(secret, "359152", 119, Some(1)).is_some());
        // Garbage never matches.
        assert_eq!(verify_code_fresh(secret, "000000", 59, None), None);
    }

    #[test]
    fn generated_secrets_decode_to_20_bytes() {
        let s = generate_secret();
        assert_eq!(s.len(), 32);
        assert_eq!(base32_decode(&s).unwrap().len(), 20);
        assert_ne!(generate_secret(), generate_secret());
    }

    #[test]
    fn otpauth_uri_shape() {
        let uri = otpauth_uri("Carbon Panel", "admin@host", "ABC234");
        assert!(uri.starts_with("otpauth://totp/Carbon%20Panel:admin%40host?secret=ABC234"));
        assert!(uri.contains("algorithm=SHA1&digits=6&period=30"));
    }

    #[test]
    fn recovery_codes_normalise_and_hash() {
        assert_eq!(normalize_recovery("ab12-cd34 ef"), "AB12CD34EF");
        assert_eq!(hash_recovery("ab12-CD34EF"), hash_recovery("AB12CD34EF"));
        let code = generate_recovery_code();
        assert_eq!(code.len(), 13);
        assert_eq!(code.chars().filter(|c| *c == '-').count(), 1);
        assert_ne!(generate_recovery_code(), generate_recovery_code());
    }
}
