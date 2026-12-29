//! Feature `security` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod fail2ban;
pub mod security_audit;
pub mod ssh_hardening;
pub mod tamper;
pub mod waf;
