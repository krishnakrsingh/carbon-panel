//! Subcommands parsed before serving: `serve` (default), `version`,
//! `init`, and the MCP token management commands.

use crate::features::identity::auth;
use crate::features::mcp;
use crate::features::observability::activity;

pub fn run_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("serve");
    match cmd {
        "serve" => None,
        "version" => {
            println!("carbon v{}", env!("CARGO_PKG_VERSION"));
            Some(0)
        }
        "init" => {
            let mut user = "admin".to_string();
            let mut password = String::new();
            let mut bind = "127.0.0.1:18080".to_string();
            let mut password_stdin = false;
            let mut public_url = String::new();
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--user" if i + 1 < args.len() => {
                        user = args[i + 1].clone();
                        i += 2;
                    }
                    "--password" if i + 1 < args.len() => {
                        password = args[i + 1].clone();
                        i += 2;
                    }
                    "--password-stdin" => {
                        password_stdin = true;
                        i += 1;
                    }
                    "--bind" if i + 1 < args.len() => {
                        bind = args[i + 1].clone();
                        i += 2;
                    }
                    "--public-url" if i + 1 < args.len() => {
                        public_url = args[i + 1].clone();
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            if password_stdin {
                use std::io::Read;
                let mut buf = String::new();
                if let Err(e) = std::io::stdin().read_to_string(&mut buf) {
                    eprintln!("error: reading password from stdin: {e}");
                    return Some(1);
                }
                password = buf.trim_end_matches(['\r', '\n']).to_string();
            }
            if let Err(e) = auth::validate_password(&password) {
                eprintln!("error: --password {e}");
                return Some(1);
            }
            match auth::validate_username(&user) {
                Ok(v) => user = v,
                Err(e) => {
                    eprintln!("error: --user {e}");
                    return Some(1);
                }
            }
            if bind.parse::<std::net::SocketAddr>().is_err() {
                eprintln!("error: --bind '{bind}' is not a valid host:port address");
                return Some(1);
            }
            let parsed_public_url =
                match crate::features::edge::profile::validate_public_url(&public_url) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("error: --public-url {e}");
                        return Some(1);
                    }
                };
            if auth::is_initialized() {
                eprintln!(
                    "error: panel is already initialized ({}); refusing to overwrite it with `init` — use `reset-password` to change the admin password",
                    auth::config_path().display()
                );
                return Some(1);
            }
            let mut cfg = auth::default_config(&user, &password);
            cfg.bind = bind;
            cfg.public_url = parsed_public_url;
            match auth::save_config(&cfg) {
                Ok(_) => {
                    println!(
                        "Initialized Carbon Panel config for '{user}' at {}",
                        auth::config_path().display()
                    );
                    Some(0)
                }
                Err(e) => {
                    eprintln!("failed to save config: {e}");
                    Some(1)
                }
            }
        }
        "reset-password" => {
            let mut password = String::new();
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--password" && i + 1 < args.len() {
                    password = args[i + 1].clone();
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if let Err(e) = auth::validate_password(&password) {
                eprintln!("error: --password {e}");
                return Some(1);
            }
            if !auth::is_initialized() {
                eprintln!("error: panel is not initialized yet; run `carbon init ...` or complete the web setup wizard");
                return Some(1);
            }
            let state = auth::AuthState::load_or_default();
            let mut cfg = state
                .config
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            cfg.password_hash = auth::hash_password(&password).expect("hash password");
            cfg.session_secret = auth::random_hex(32);
            cfg.session_version = cfg.session_version.wrapping_add(1);
            match auth::save_config(&cfg) {
                Ok(_) => {
                    println!("Password updated for '{}'", cfg.username);
                    Some(0)
                }
                Err(e) => {
                    eprintln!("failed to save config: {e}");
                    Some(1)
                }
            }
        }
        "set-public-url" => Some(run_set_public_url_cli(&args)),
        "mcp-token" => Some(run_mcp_token_cli(&args)),
        "pair" => Some(run_pair_cli(&args)),
        _ => {
            eprintln!("Usage: carbon [serve | version | init --user U --password P | --password-stdin [--bind ADDR] [--public-url URL] | reset-password --password P | set-public-url --url URL | mcp-token <create|list|revoke> | pair [--server URL] [--code CODE]]");
            Some(1)
        }
    }
}

/// Set or clear the panel's public origin (`public_url`). Used so pairing
/// commands and MCP endpoints work when the operator browses via an SSH
/// tunnel or when a reverse proxy does not forward the original host.
fn run_set_public_url_cli(args: &[String]) -> i32 {
    let mut url = String::new();
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--url" if i + 1 < args.len() => {
                url = args[i + 1].clone();
                i += 2;
            }
            "--clear" => {
                url.clear();
                i += 1;
            }
            other if !other.starts_with("--") && url.is_empty() => {
                url = other.to_string();
                i += 1;
            }
            _ => i += 1,
        }
    }
    if !auth::is_initialized() {
        eprintln!("error: panel is not initialized yet; run `carbon init ...` first");
        return 1;
    }
    let parsed = match crate::features::edge::profile::validate_public_url(&url) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let state = auth::AuthState::load_or_default();
    let mut cfg = state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    cfg.public_url = parsed.clone();
    match auth::save_config(&cfg) {
        Ok(()) => {
            match &parsed {
                Some(u) => println!("public_url set to {u}"),
                None => println!("public_url cleared"),
            }
            println!("Restart the service if it is already running: sudo systemctl restart carbon");
            0
        }
        Err(e) => {
            eprintln!("failed to save config: {e}");
            1
        }
    }
}

/// Print the agent-pairing one-liner. The short-lived pairing code is minted by
/// the running server (Agents page or the authenticated pair API), so this
/// command is a discoverable, copy-paste-ready guide rather than a second
/// pairing store.
fn run_pair_cli(args: &[String]) -> i32 {
    let mut server = "http://127.0.0.1:18080".to_string();
    let mut code = String::new();
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--server" if i + 1 < args.len() => {
                server = args[i + 1].trim_end_matches('/').to_string();
                i += 2;
            }
            "--code" if i + 1 < args.len() => {
                code = args[i + 1].clone();
                i += 2;
            }
            _ => i += 1,
        }
    }
    let setup = if code.is_empty() {
        format!("{server}/mcp/setup.sh?code=<PAIRING_CODE>")
    } else {
        format!("{server}/mcp/setup.sh?code={code}")
    };
    println!("Carbon Panel — pair an AI coding agent");
    println!();
    println!("1. Open the Carbon UI → Agents & MCP → Pair new agent, and copy the 6-char code.");
    println!("   (Or call the authenticated POST /api/mcp/pair endpoint.)");
    println!("2. On the machine running your agent, execute:");
    println!();
    println!("   curl -fsSL \"{setup}\" | bash");
    println!();
    println!("The setup script detects and configures Claude Code, OpenAI Codex, OpenCode,");
    println!("Cursor, VS Code, Windsurf and Gemini CLI (with .bak backups). Restart the agent");
    println!("afterwards. The code is single-use and expires in 5 minutes.");
    if code.is_empty() {
        println!();
        println!("Tip: pass --code <CODE> to print the ready-to-run command, and --server for a remote panel.");
    }
    0
}

/// Manage MCP bearer tokens from the CLI, mirroring the Settings UI.
fn run_mcp_token_cli(args: &[String]) -> i32 {
    let store = mcp::TokenStore::load();
    match args.get(2).map(|s| s.as_str()).unwrap_or("") {
        "create" => {
            let mut name = String::new();
            let mut scopes: Vec<String> = Vec::new();
            let mut days: Option<u64> = None;
            let mut explicit_approval: Option<bool> = None;
            let mut preset: Option<String> = None;
            let mut toolsets: Vec<String> = Vec::new();
            let mut workspace_root: Option<String> = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--name" if i + 1 < args.len() => {
                        name = args[i + 1].clone();
                        i += 2;
                    }
                    "--scopes" if i + 1 < args.len() => {
                        scopes = args[i + 1]
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        i += 2;
                    }
                    "--workspace-root" if i + 1 < args.len() => {
                        workspace_root = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--preset" if i + 1 < args.len() => {
                        preset = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--toolsets" if i + 1 < args.len() => {
                        toolsets = args[i + 1]
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        i += 2;
                    }
                    "--days" if i + 1 < args.len() => {
                        days = args[i + 1].parse().ok();
                        i += 2;
                    }
                    "--require-approval" => {
                        explicit_approval = Some(true);
                        i += 1;
                    }
                    "--no-approval" => {
                        explicit_approval = Some(false);
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            if scopes.is_empty() {
                scopes = vec!["read".to_string()];
            }
            let require_approval =
                mcp::tokens::resolve_require_approval(&scopes, explicit_approval);
            if !require_approval && mcp::tokens::scopes_require_default_approval(&scopes) {
                eprintln!(
                    "warning: --no-approval set for privileged scope(s); this token can run gated tools without operator approval"
                );
            }
            let expires = mcp::TokenStore::expiry_from_days(days);
            match store.create_with_profile_in_workspace(
                &name,
                scopes,
                expires,
                require_approval,
                preset,
                toolsets,
                workspace_root,
            ) {
                Ok((record, token)) => {
                    activity::record(
                        "mcp.token.create",
                        &format!(
                            "CLI created MCP token '{}' (preset={})",
                            record.name,
                            record.preset.as_deref().unwrap_or("full")
                        ),
                        "ok",
                    );
                    println!("MCP token created for '{}'", record.name);
                    println!("  id:               {}", record.id);
                    println!("  scopes:           {}", record.scopes.join(", "));
                    println!(
                        "  preset:           {}",
                        record.preset.as_deref().unwrap_or("full")
                    );
                    if !record.toolsets.is_empty() {
                        println!("  toolsets:         {}", record.toolsets.join(", "));
                    }
                    println!("  require_approval: {}", record.require_approval);
                    if let Some(root) = &record.workspace_root {
                        println!("  workspace_root:   {root}");
                    }
                    match record.expires_epoch {
                        Some(exp) => println!("  expires: {exp} (epoch)"),
                        None => println!("  expires: never"),
                    }
                    println!("\nToken (shown once, store it securely):\n{token}\n");
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "list" => {
            let tokens = store.list();
            if tokens.is_empty() {
                println!("No MCP tokens yet.");
                println!("Create one with: carbon mcp-token create --name \"agent\" --scopes read,deploy");
                return 0;
            }
            println!(
                "{:<14} {:<20} {:<28} {:<8} DISPLAY",
                "ID", "NAME", "SCOPES", "ACTIVE"
            );
            for t in tokens {
                println!(
                    "{:<14} {:<20} {:<28} {:<8} {}",
                    t.id,
                    t.name,
                    t.scopes.join(","),
                    t.is_active(),
                    t.display
                );
            }
            0
        }
        "revoke" => {
            let mut id = String::new();
            let mut i = 3;
            while i < args.len() {
                if args[i] == "--id" && i + 1 < args.len() {
                    id = args[i + 1].clone();
                    i += 2;
                } else {
                    if id.is_empty() && !args[i].starts_with("--") {
                        id = args[i].clone();
                    }
                    i += 1;
                }
            }
            if id.is_empty() {
                eprintln!("error: --id is required");
                return 1;
            }
            match store.revoke(&id) {
                Ok(true) => {
                    activity::record(
                        "mcp.token.revoke",
                        &format!("CLI revoked MCP token {id}"),
                        "ok",
                    );
                    println!("Revoked MCP token {id}");
                    0
                }
                Ok(false) => {
                    eprintln!("token not found: {id}");
                    1
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        _ => {
            eprintln!("Usage: carbon mcp-token <create|list|revoke>");
            eprintln!(
                "  create --name NAME [--scopes read,deploy] [--preset launchpad|observer|deployer|files|operator|full] [--toolsets a,b] [--workspace-root /abs/path] [--days N] [--require-approval | --no-approval]"
            );
            eprintln!("  list");
            eprintln!("  revoke --id ID");
            1
        }
    }
}
