//! App assembly: router composition, middleware, health, background tasks,
//! CLI. Feature routers are mounted here (Phase 2 of the reorganisation —
//! see docs/planning/REORG_PLAN.md).

pub mod cli;
pub mod health;
pub mod middleware;
pub mod router;
pub mod state;
pub mod static_ui;
pub mod tasks;
