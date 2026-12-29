//! Pure-Rust PEM, base64, and DER X.509 expiry/fingerprint helpers.
//! Extracted from `certs.rs` (zero Axum or filesystem dependencies).

use sha2::{Digest, Sha256};

pub(super) fn count_pem_blocks(pem: &str, label: &str) -> usize {
    pem.match_indices(&format!("-----BEGIN {label}-----"))
        .count()
}

pub(super) fn count_pem_end_blocks(pem: &str, label: &str) -> usize {
    pem.match_indices(&format!("-----END {label}-----")).count()
}

/// True when the PEM text contains a `-----BEGIN ... PRIVATE KEY-----` block
/// (and its matching END line).
pub(super) fn has_private_key_block(pem: &str) -> bool {
    let has_begin = pem.lines().any(|l| {
        let l = l.trim();
        l.starts_with("-----BEGIN ") && l.ends_with(" PRIVATE KEY-----")
    });
    let has_end = pem.lines().any(|l| {
        let l = l.trim();
        l.starts_with("-----END ") && l.ends_with(" PRIVATE KEY-----")
    });
    has_begin && has_end
}

// ---------- PEM / base64 ----------

pub(super) fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::new();
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        vals.push(v);
    }
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        let mut acc: u32 = 0;
        for (i, v) in chunk.iter().enumerate() {
            acc |= (*v as u32) << (18 - 6 * i);
        }
        let n = chunk.len();
        if n >= 2 {
            out.push(((acc >> 16) & 0xff) as u8);
        }
        if n >= 3 {
            out.push(((acc >> 8) & 0xff) as u8);
        }
        if n == 4 {
            out.push((acc & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
pub(super) fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let mut acc: u32 = 0;
        for (i, b) in chunk.iter().enumerate() {
            acc |= (*b as u32) << (16 - 8 * i);
        }
        out.push(ALPHABET[((acc >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((acc >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[((acc >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(acc & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Decode the first `-----BEGIN <label>-----` ... `-----END <label>-----`
/// block, ignoring whitespace inside the body.
pub(super) fn pem_block_der(pem: &str, label: &str) -> Option<Vec<u8>> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin)? + begin.len();
    let rest = &pem[start..];
    let stop = rest.find(&end)?;
    let body: String = rest[..stop]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if body.is_empty() {
        return None;
    }
    base64_decode(&body)
}

// ---------- DER walk ----------

/// Read one DER TLV at `*pos`, returning `(tag, value)`.
fn der_read_tlv<'a>(data: &'a [u8], pos: &mut usize) -> Option<(u8, &'a [u8])> {
    let tag = *data.get(*pos)?;
    *pos += 1;
    let first = *data.get(*pos)? as usize;
    *pos += 1;
    let len = if first & 0x80 == 0 {
        first
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 4 {
            return None; // indefinite or absurd length
        }
        let mut l: usize = 0;
        for _ in 0..n {
            l = (l << 8) | *data.get(*pos)? as usize;
            *pos += 1;
        }
        l
    };
    let end = pos.checked_add(len)?;
    let value = data.get(*pos..end)?;
    *pos = end;
    Some((tag, value))
}

/// Howard Hinnant's days-from-civil, proleptic Gregorian, UTC.
pub(super) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(super) fn parse_der_time(tag: u8, data: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(data).ok()?;
    let (year, rest) = match tag {
        0x17 => {
            // UTCTime: YYMMDDHHMMSSZ
            if s.len() != 13 || !s.ends_with('Z') {
                return None;
            }
            let yy: i64 = s.get(0..2)?.parse().ok()?;
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            (year, &s[2..])
        }
        0x18 => {
            // GeneralizedTime: YYYYMMDDHHMMSSZ
            if s.len() != 15 || !s.ends_with('Z') {
                return None;
            }
            (s.get(0..4)?.parse().ok()?, &s[4..])
        }
        _ => return None,
    };
    let month: u32 = rest.get(0..2)?.parse().ok()?;
    let day: u32 = rest.get(2..4)?.parse().ok()?;
    let hour: u64 = rest.get(4..6)?.parse().ok()?;
    let minute: u64 = rest.get(6..8)?.parse().ok()?;
    let second: u64 = rest.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if days < 0 {
        return None;
    }
    Some(days as u64 * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn parse_tbs_expiry(tbs: &[u8]) -> Option<u64> {
    let mut pos = 0;
    let (mut tag, mut value) = der_read_tlv(tbs, &mut pos)?;
    if tag == 0xA0 {
        // optional [0] EXPLICIT version
        let (t, v) = der_read_tlv(tbs, &mut pos)?;
        tag = t;
        value = v;
    }
    // serialNumber INTEGER
    if tag != 0x02 || value.is_empty() {
        return None;
    }
    // signature AlgorithmIdentifier SEQUENCE
    let (t, _) = der_read_tlv(tbs, &mut pos)?;
    if t != 0x30 {
        return None;
    }
    // issuer Name SEQUENCE
    let (t, _) = der_read_tlv(tbs, &mut pos)?;
    if t != 0x30 {
        return None;
    }
    // validity SEQUENCE { notBefore Time, notAfter Time }
    let (t, validity) = der_read_tlv(tbs, &mut pos)?;
    if t != 0x30 {
        return None;
    }
    let mut vpos = 0;
    let (nb_tag, _not_before) = der_read_tlv(validity, &mut vpos)?;
    if nb_tag != 0x17 && nb_tag != 0x18 {
        return None;
    }
    let (na_tag, not_after) = der_read_tlv(validity, &mut vpos)?;
    parse_der_time(na_tag, not_after)
}

/// Parse the notAfter time of the first CERTIFICATE block, as unix seconds.
pub fn parse_pem_cert_expiry(pem: &str) -> Option<u64> {
    let der = pem_block_der(pem, "CERTIFICATE")?;
    let mut pos = 0;
    let (tag, outer) = der_read_tlv(&der, &mut pos)?;
    if tag != 0x30 {
        return None;
    }
    let mut opos = 0;
    let (tbs_tag, tbs) = der_read_tlv(outer, &mut opos)?;
    if tbs_tag != 0x30 {
        return None;
    }
    parse_tbs_expiry(tbs)
}

/// Lowercase hex SHA-256 of the certificate's DER bytes.
pub fn pem_fingerprint_sha256(pem: &str) -> Option<String> {
    let der = pem_block_der(pem, "CERTIFICATE")?;
    let mut hasher = Sha256::new();
    hasher.update(&der);
    Some(hex::encode(hasher.finalize()))
}

// ---------- handlers ----------
