//! Shared pure validation helpers used across multiple features.

/// Returns `true` when an identifier contains only ASCII alphanumerics, `-`,
/// or `_`, is non-empty, and is at most `max_len` bytes.
#[allow(dead_code)]
pub fn is_safe_id(id: &str, max_len: usize) -> bool {
    !id.is_empty()
        && id.len() <= max_len
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Returns `true` when an archive entry path is relative and contains no
/// traversal segments (`..`), NUL bytes, or Windows drive prefixes.
#[allow(dead_code)]
pub fn is_safe_archive_entry(entry: &str) -> bool {
    if entry.is_empty() || entry.contains('\0') || entry.contains('\\') {
        return false;
    }
    if entry.starts_with('/') {
        return false;
    }
    if entry.len() >= 2 && entry.as_bytes()[1] == b':' {
        return false;
    }
    !entry.split('/').any(|seg| seg == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_id_checks_bounds_and_charset() {
        assert!(is_safe_id("abc-123_def", 64));
        assert!(!is_safe_id("", 64));
        assert!(!is_safe_id("a/b", 64));
        assert!(!is_safe_id("toolong", 4));
    }

    #[test]
    fn safe_archive_entry_blocks_traversal_and_abs() {
        assert!(is_safe_archive_entry("dir/file.txt"));
        assert!(!is_safe_archive_entry("/etc/passwd"));
        assert!(!is_safe_archive_entry("../evil"));
        assert!(!is_safe_archive_entry("a/../../evil"));
        assert!(!is_safe_archive_entry("C:/Windows/System32"));
        assert!(!is_safe_archive_entry("a\\b"));
    }
}
