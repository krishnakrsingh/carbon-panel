//! Domain feature modules. Each feature owns its routes and handlers;
//! cross-feature services live in `core`, `platform`, and `store`.

pub mod backups;
pub mod catalog;
pub mod containers;
pub mod databases;
pub mod deploys;
pub mod edge;
pub mod host;
pub mod identity;
pub mod mcp;
pub mod observability;
pub mod security;
pub mod sites;
