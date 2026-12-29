//! Shared application state constructed once in `main()` and passed into
//! `app::router::build`. Runtime state previously held in scattered
//! `static OnceLock<Mutex<...>>` globals migrates here during Phase D.

use std::sync::Arc;

use crate::features::deploys::pipelines::LiveBuildStore;
use crate::features::edge::tunnel::QuickTunnelStore;
use crate::features::host::terminal::TerminalSlots;
use crate::features::identity::auth::AuthState;
use crate::features::mcp::McpState;

#[derive(Clone)]
pub struct AppState {
    pub auth: AuthState,
    pub mcp: Arc<McpState>,
    pub terminal_slots: TerminalSlots,
    pub quick_tunnels: QuickTunnelStore,
    pub live_builds: LiveBuildStore,
}

impl AppState {
    pub fn new(auth: AuthState, mcp: Arc<McpState>, live_builds: LiveBuildStore) -> Self {
        Self {
            auth,
            mcp,
            terminal_slots: TerminalSlots::default(),
            quick_tunnels: QuickTunnelStore::default(),
            live_builds,
        }
    }
}
