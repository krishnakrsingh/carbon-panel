//! Shared application state constructed once in `main()` and passed into
//! `app::router::build`. Runtime state previously held in scattered
//! `static OnceLock<Mutex<...>>` globals migrates here during Phase D.

use std::sync::Arc;

use crate::features::identity::auth::AuthState;
use crate::features::mcp::McpState;

#[derive(Clone)]
pub struct AppState {
    pub auth: AuthState,
    pub mcp: Arc<McpState>,
}

impl AppState {
    pub fn new(auth: AuthState, mcp: Arc<McpState>) -> Self {
        Self { auth, mcp }
    }
}
