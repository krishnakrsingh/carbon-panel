use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Serialize)]
pub struct ListeningPort {
    pub proto: String,
    pub state: String,
    pub local: String,
    pub port: String,
    pub process: String,
}

#[derive(Serialize)]
pub struct WifiNetwork {
    pub active: bool,
    pub ssid: String,
    pub signal: String,
    pub security: String,
    pub freq: String,
}

pub async fn list_ports() -> Json<Vec<ListeningPort>> {
    let out = tokio::task::spawn_blocking(|| Command::new("ss").args(["-tulpnH"]).output()).await;

    let mut ports = Vec::new();
    if let Ok(Ok(o)) = out {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 5 {
                continue;
            }
            let proto = cols[0].to_string();
            let state = cols[1].to_string();
            let local = cols[4].to_string();
            let port = local.rsplit(':').next().unwrap_or("").to_string();
            let process = if cols.len() >= 7 {
                cols[6..].join(" ")
            } else {
                String::new()
            };
            ports.push(ListeningPort {
                proto,
                state,
                local,
                port,
                process,
            });
        }
    }
    ports.sort_by(|a, b| {
        a.port
            .parse::<u32>()
            .unwrap_or(99999)
            .cmp(&b.port.parse::<u32>().unwrap_or(99999))
    });
    Json(ports)
}

pub async fn get_firewall() -> Json<serde_json::Value> {
    let engine = crate::platform::distro::detect_firewall();
    let out = tokio::task::spawn_blocking(move || {
        let status = Command::new("systemctl")
            .args(["is-active", "carbon-firewall"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".to_string());

        let (rules, note) = match engine {
            crate::platform::distro::FirewallEngine::Iptables => {
                match Command::new("iptables")
                    .args(["-L", "-n", "-v", "--line-numbers"])
                    .output()
                {
                    Ok(o) if o.status.success() => {
                        (String::from_utf8_lossy(&o.stdout).to_string(), String::new())
                    }
                    Ok(o) => {
                        let err = String::from_utf8_lossy(&o.stderr);
                        let note = if err.contains("Permission") || err.contains("root") {
                            "Run Carbon Panel as root (default systemd unit) to read iptables rules."
                        } else {
                            "iptables output unavailable."
                        };
                        (String::new(), note.to_string())
                    }
                    Err(_) => (String::new(), "iptables not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::Nftables => {
                match Command::new("nft").args(["list", "table", "inet", "carbon_panel"]).output() {
                    Ok(o) if o.status.success() => {
                        (String::from_utf8_lossy(&o.stdout).to_string(), String::new())
                    }
                    Ok(o) => {
                        let err = String::from_utf8_lossy(&o.stderr).to_string();
                        let note = if err.contains("No such file") {
                            "No carbon_panel nftables table yet — add a rule to create it."
                        } else {
                            "nft output unavailable."
                        };
                        (String::new(), note.to_string())
                    }
                    Err(_) => (String::new(), "nft not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::Ufw => {
                match Command::new("ufw").args(["status", "verbose"]).output() {
                    Ok(o) => (String::from_utf8_lossy(&o.stdout).to_string(), String::new()),
                    Err(_) => (String::new(), "ufw not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::Firewalld => {
                match Command::new("firewall-cmd").args(["--list-all"]).output() {
                    Ok(o) if o.status.success() => {
                        (String::from_utf8_lossy(&o.stdout).to_string(), String::new())
                    }
                    Ok(o) => (
                        String::new(),
                        format!("firewall-cmd unavailable: {}", String::from_utf8_lossy(&o.stderr).trim()),
                    ),
                    Err(_) => (String::new(), "firewall-cmd not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::None => (
                String::new(),
                "No supported firewall engine detected (iptables/nftables/ufw/firewalld).".to_string(),
            ),
        };

        let script =
            std::fs::read_to_string("/usr/local/sbin/unoq-firewall.sh").unwrap_or_default();
        (status, rules, note, script)
    })
    .await;

    match out {
        Ok((service_status, rules, note, script)) => Json(serde_json::json!({
            "service_status": service_status,
            "rules": rules,
            "note": note,
            "script": script,
            "engine": engine,
            "editable": engine != crate::platform::distro::FirewallEngine::None,
        })),
        Err(e) => Json(serde_json::json!({ "error": e.to_string() })),
    }
}

pub async fn get_wifi() -> Json<serde_json::Value> {
    let out = tokio::task::spawn_blocking(|| {
        let ip_out = Command::new("ip")
            .args(["-br", "addr"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();

        let interfaces: Vec<serde_json::Value> = ip_out
            .lines()
            .filter_map(|line| {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 2 {
                    return None;
                }
                Some(serde_json::json!({
                    "name": cols[0],
                    "state": cols[1],
                    "addrs": if cols.len() > 2 { cols[2..].join(", ") } else { String::new() }
                }))
            })
            .collect();

        let mut networks = Vec::new();
        if let Ok(o) = Command::new("nmcli")
            .args([
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL,SECURITY,FREQ",
                "dev",
                "wifi",
                "list",
                "--rescan",
                "no",
            ])
            .output()
        {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let parts: Vec<&str> = line.split(':').collect();
                if parts.len() >= 5 && !parts[1].is_empty() {
                    networks.push(WifiNetwork {
                        active: parts[0] == "*",
                        ssid: parts[1].to_string(),
                        signal: parts[2].to_string(),
                        security: parts[3].to_string(),
                        freq: parts[4].to_string(),
                    });
                }
            }
        }
        networks.sort_by(|a, b| {
            b.active.cmp(&a.active).then_with(|| {
                b.signal
                    .parse::<u32>()
                    .unwrap_or(0)
                    .cmp(&a.signal.parse::<u32>().unwrap_or(0))
            })
        });

        let arduino_cli = Command::new("/usr/bin/arduino-cli")
            .arg("version")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();

        let usb_out = Command::new("lsusb")
            .output()
            .ok()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        (interfaces, networks, arduino_cli, usb_out)
    })
    .await;

    match out {
        Ok((interfaces, networks, arduino_cli, usb_devices)) => Json(serde_json::json!({
            "interfaces": interfaces,
            "networks": networks,
            "arduino_cli": arduino_cli,
            "usb_devices": usb_devices,
        })),
        Err(e) => Json(serde_json::json!({ "error": e.to_string() })),
    }
}

// ---------- Firewall rule editor (NET-02) ----------
//
// Single-rule ACCEPT add/delete only — no flush, no chain surgery, no shell.
// `dry_run` returns the exact iptables argv without executing it. Deleting
// the inbound SSH allow rule is refused (operator lockout guard).

#[derive(Deserialize)]
pub struct FirewallRuleBody {
    pub action: String,   // "add" | "delete"
    pub protocol: String, // tcp | udp
    pub port: u16,
    #[serde(default)]
    pub source: Option<String>, // IP or CIDR, empty = anywhere
    #[serde(default)]
    pub direction: Option<String>, // in | out (default in)
    #[serde(default)]
    pub target: Option<String>, // ACCEPT | DROP | REJECT (default ACCEPT)
    #[serde(default)]
    pub allow_lockout: bool,
    #[serde(default)]
    pub dry_run: bool,
}

/// One-click common firewall presets (`SEC-U02`).
pub async fn firewall_presets() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "presets": [
            { "id": "ssh", "label": "SSH", "protocol": "tcp", "port": 22, "target": "ACCEPT", "direction": "in" },
            { "id": "http", "label": "HTTP", "protocol": "tcp", "port": 80, "target": "ACCEPT", "direction": "in" },
            { "id": "https", "label": "HTTPS", "protocol": "tcp", "port": 443, "target": "ACCEPT", "direction": "in" },
            { "id": "panel", "label": "Carbon Panel", "protocol": "tcp", "port": 18080, "target": "ACCEPT", "direction": "in" }
        ]
    }))
}

pub fn valid_source(source: &str) -> bool {
    let s = source.trim();
    if s.is_empty() {
        return true;
    }
    match s.split_once('/') {
        None => s.parse::<std::net::IpAddr>().is_ok(),
        Some((network, prefix)) => {
            let Ok(ip) = network.parse::<std::net::IpAddr>() else {
                return false;
            };
            let Ok(len): Result<u32, _> = prefix.parse() else {
                return false;
            };
            match ip {
                std::net::IpAddr::V4(_) => len <= 32,
                std::net::IpAddr::V6(_) => len <= 128,
            }
        }
    }
}

/// Pure: validate a rule request and build the iptables argv. Err is a
/// user-facing message.
pub fn build_rule_args(body: &FirewallRuleBody) -> Result<Vec<String>, String> {
    let proto = body.protocol.trim().to_ascii_lowercase();
    if proto != "tcp" && proto != "udp" {
        return Err("protocol must be tcp or udp".to_string());
    }
    if body.port == 0 {
        return Err("port must be 1-65535".to_string());
    }
    let direction = body
        .direction
        .as_deref()
        .unwrap_or("in")
        .trim()
        .to_ascii_lowercase();
    let chain = match direction.as_str() {
        "in" => "INPUT",
        "out" => "OUTPUT",
        _ => return Err("direction must be in or out".to_string()),
    };
    let source = body.source.as_deref().unwrap_or("").trim();
    if !valid_source(source) {
        return Err("source must be an IP address or CIDR range".to_string());
    }
    let target = body
        .target
        .as_deref()
        .unwrap_or("ACCEPT")
        .trim()
        .to_ascii_uppercase();
    if !matches!(target.as_str(), "ACCEPT" | "DROP" | "REJECT") {
        return Err("target must be ACCEPT, DROP, or REJECT".to_string());
    }
    let verb = match body.action.trim().to_ascii_lowercase().as_str() {
        "add" => {
            if !body.allow_lockout
                && chain == "INPUT"
                && proto == "tcp"
                && source.is_empty()
                && matches!(target.as_str(), "DROP" | "REJECT")
                && matches!(body.port, 22 | 18080)
            {
                return Err(format!(
                    "refusing to {target} unrestricted inbound port {} (lockout guard); narrow by source CIDR or confirm explicitly",
                    body.port
                ));
            }
            "-A"
        }
        "delete" => {
            if !body.allow_lockout
                && chain == "INPUT"
                && proto == "tcp"
                && body.port == 22
                && source.is_empty()
                && target == "ACCEPT"
            {
                return Err("refusing to delete the inbound SSH allow rule (lockout guard); pass a specific source CIDR to narrow it instead".to_string());
            }
            "-D"
        }
        _ => return Err("action must be add or delete".to_string()),
    };
    let mut args = vec![
        verb.to_string(),
        chain.to_string(),
        "-p".to_string(),
        proto,
        "--dport".to_string(),
        body.port.to_string(),
    ];
    if !source.is_empty() {
        args.push("-s".to_string());
        args.push(source.to_string());
    }
    args.push("-j".to_string());
    args.push(target);
    Ok(args)
}

/// Normalized rule fields shared by every engine builder. Validation and
/// the SSH lockout guard live in `build_rule_args` (invoked first for all
/// engines); these builders only translate the validated spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSpec {
    pub add: bool,
    pub proto: String,
    pub port: u16,
    pub source: String,
    pub outbound: bool,
    pub target: String, // ACCEPT | DROP | REJECT
}

pub fn rule_spec(body: &FirewallRuleBody) -> RuleSpec {
    let direction = body
        .direction
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "in".to_string());
    RuleSpec {
        add: body.action.trim().eq_ignore_ascii_case("add"),
        proto: body.protocol.trim().to_ascii_lowercase(),
        port: body.port,
        source: body
            .source
            .as_deref()
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        outbound: direction == "out",
        target: body
            .target
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .unwrap_or_else(|| "ACCEPT".to_string()),
    }
}

/// nftables commands to add a rule (ensures table+chain exist first; the
/// chain's default policy is accept so we are purely additive and never
/// disturb rules owned by other tools). Pure — unit-tested.
pub fn build_nft_add_commands(spec: &RuleSpec) -> Vec<Vec<String>> {
    let chain = if spec.outbound { "output" } else { "input" };
    let hook = chain;
    let src_part = if spec.source.is_empty() {
        String::new()
    } else {
        format!("ip saddr {} ", spec.source)
    };
    let expr = format!(
        "{}{} dport {} {}",
        src_part,
        spec.proto,
        spec.port,
        spec.target.to_ascii_lowercase()
    );
    vec![
        vec![
            "nft".into(),
            "add".into(),
            "table".into(),
            "inet".into(),
            "carbon_panel".into(),
        ],
        vec![
            "nft".into(),
            "add".into(),
            "chain".into(),
            "inet".into(),
            "carbon_panel".into(),
            chain.into(),
            format!("{{ type filter hook {hook} priority 0; policy accept; }}"),
        ],
        vec![
            "nft".into(),
            "add".into(),
            "rule".into(),
            "inet".into(),
            "carbon_panel".into(),
            chain.into(),
            expr,
        ],
    ]
}

/// Find the handle of a matching rule in `nft -a list table` output.
/// Pure — unit-tested.
pub fn parse_nft_handle(
    list_output: &str,
    proto: &str,
    port: u16,
    target_lower: &str,
    source: &str,
) -> Option<u64> {
    for line in list_output.lines() {
        if !line.contains(&format!("dport {port}")) {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if !tokens.contains(&proto) {
            continue;
        }
        if !tokens.contains(&target_lower) {
            continue;
        }
        if !source.is_empty() && !line.contains(source) {
            continue;
        }
        if let Some(pos) = line.rfind("# handle") {
            if let Ok(h) = line[pos + "# handle".len()..].trim().parse::<u64>() {
                return Some(h);
            }
        }
    }
    None
}

/// ufw argv for one rule. Pure — unit-tested.
pub fn build_ufw_args(spec: &RuleSpec) -> Vec<String> {
    let verb = match spec.target.as_str() {
        "DROP" => "deny",
        "REJECT" => "reject",
        _ => "allow",
    };
    let mut args: Vec<String> = Vec::new();
    if !spec.add {
        args.push("delete".into());
    }
    args.push(verb.into());
    if spec.outbound {
        args.push("out".into());
        args.push("to".into());
        args.push(if spec.source.is_empty() {
            "any".into()
        } else {
            spec.source.clone()
        });
        args.push("port".into());
        args.push(spec.port.to_string());
        args.push("proto".into());
        args.push(spec.proto.clone());
    } else if spec.source.is_empty() {
        args.push(format!("{}/{}", spec.port, spec.proto));
    } else {
        args.push("from".into());
        args.push(spec.source.clone());
        args.push("to".into());
        args.push("any".into());
        args.push("port".into());
        args.push(spec.port.to_string());
        args.push("proto".into());
        args.push(spec.proto.clone());
    }
    args
}

/// firewalld commands (permanent change + reload). Pure — unit-tested.
pub fn build_firewalld_commands(spec: &RuleSpec) -> Vec<Vec<String>> {
    let verb = if spec.add { "--add" } else { "--remove" };
    let mut cmds: Vec<Vec<String>> = Vec::new();
    if spec.source.is_empty() && spec.target == "ACCEPT" && !spec.outbound {
        cmds.push(vec![
            "firewall-cmd".into(),
            "--permanent".into(),
            format!("{verb}-port={}/{}", spec.port, spec.proto),
        ]);
    } else {
        let src_part = if spec.source.is_empty() {
            String::new()
        } else {
            format!(" source address=\"{}\"", spec.source)
        };
        let dir_part = if spec.outbound {
            " direction=\"out\""
        } else {
            ""
        };
        let rule = format!(
            "rule family=\"ipv4\"{dir_part}{src_part} port port=\"{}\" protocol=\"{}\" {}",
            spec.port,
            spec.proto,
            spec.target.to_ascii_lowercase()
        );
        cmds.push(vec![
            "firewall-cmd".into(),
            "--permanent".into(),
            format!("{verb}-rich-rule={rule}"),
        ]);
    }
    cmds.push(vec!["firewall-cmd".into(), "--reload".into()]);
    cmds
}

fn flatten_commands(cmds: &[Vec<String>]) -> Vec<String> {
    cmds.iter().flatten().cloned().collect()
}

pub async fn apply_firewall_rule(Json(body): Json<FirewallRuleBody>) -> impl IntoResponse {
    let engine = crate::platform::distro::detect_firewall();
    use crate::platform::distro::FirewallEngine;
    if engine == FirewallEngine::None {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(serde_json::json!({
                "error": "no supported firewall engine detected on this host (iptables/nftables/ufw/firewalld)",
                "engine": engine,
            })),
        )
            .into_response();
    }
    // Shared validation + SSH lockout guard for every engine (the iptables
    // argv it builds is only executed on iptables hosts).
    let args = match build_rule_args(&body) {
        Ok(a) => a,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };
    let spec = rule_spec(&body);
    if body.dry_run {
        let command: Vec<String> = match engine {
            FirewallEngine::Iptables => std::iter::once("iptables".to_string())
                .chain(args)
                .collect(),
            FirewallEngine::Nftables => {
                if spec.add {
                    flatten_commands(&build_nft_add_commands(&spec))
                } else {
                    vec![
                        "nft".into(),
                        "-a".into(),
                        "list".into(),
                        "table".into(),
                        "inet".into(),
                        "carbon_panel".into(),
                        "; look up handle, then nft delete rule ... handle <N>".into(),
                    ]
                }
            }
            FirewallEngine::Ufw => {
                let mut c = vec!["ufw".to_string()];
                c.extend(build_ufw_args(&spec));
                c
            }
            FirewallEngine::Firewalld => flatten_commands(&build_firewalld_commands(&spec)),
            FirewallEngine::None => Vec::new(),
        };
        return (
            StatusCode::OK,
            Json(serde_json::json!({ "dry_run": true, "command": command, "engine": engine })),
        )
            .into_response();
    }
    match engine {
        FirewallEngine::Iptables => {
            return apply_iptables(&body, &args).await;
        }
        FirewallEngine::Nftables => {
            return apply_nft(&body, &spec).await;
        }
        FirewallEngine::Ufw => {
            let mut cmd = vec!["ufw".to_string()];
            cmd.extend(build_ufw_args(&spec));
            return finish_engine_run("ufw", &body, &spec, vec![cmd]).await;
        }
        FirewallEngine::Firewalld => {
            return finish_engine_run("firewalld", &body, &spec, build_firewalld_commands(&spec))
                .await;
        }
        FirewallEngine::None => unreachable!(),
    }
}

/// Run a sequence of engine commands (e.g. firewalld permanent change +
/// reload); every command must succeed. Returns the flattened argv for the
/// response payload.
async fn finish_engine_run(
    engine_label: &str,
    body: &FirewallRuleBody,
    spec: &RuleSpec,
    commands: Vec<Vec<String>>,
) -> axum::response::Response<axum::body::Body> {
    for cmd in &commands {
        let (prog, rest) = cmd.split_first().expect("non-empty command");
        match crate::features::containers::run_bounded(prog, rest, 30).await {
            Ok((true, _, _)) => {}
            Ok((false, _, stderr)) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": stderr.trim().to_string(), "engine": engine_label })),
                )
                    .into_response();
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e, "engine": engine_label })),
                )
                    .into_response();
            }
        }
    }
    crate::features::observability::activity::record(
        "firewall",
        &format!(
            "{engine_label} {} {}/{} dport {}{}",
            body.action,
            spec.proto,
            if spec.outbound { "out" } else { "in" },
            spec.port,
            if spec.source.is_empty() {
                String::new()
            } else {
                format!(" from {}", spec.source)
            }
        ),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "applied",
            "command": flatten_commands(&commands),
            "engine": engine_label,
        })),
    )
        .into_response()
}

async fn apply_nft(
    body: &FirewallRuleBody,
    spec: &RuleSpec,
) -> axum::response::Response<axum::body::Body> {
    let chain = if spec.outbound { "output" } else { "input" };
    if spec.add {
        // Ensure table+chain (idempotent; "already exists" is success),
        // then add the rule.
        let adds = build_nft_add_commands(spec);
        for (i, cmd) in adds.iter().enumerate() {
            let (prog, rest) = cmd.split_first().expect("non-empty command");
            match crate::features::containers::run_bounded(prog, rest, 15).await {
                Ok((true, _, _)) => {}
                Ok((false, _, stderr))
                    if i < 2
                        && (stderr.contains("already exists")
                            || stderr.contains("File exists")) =>
                {
                    continue;
                }
                Ok((false, _, stderr)) => {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": stderr.trim().to_string(), "engine": "nftables" })),
                    )
                        .into_response();
                }
                Err(e) => {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": e, "engine": "nftables" })),
                    )
                        .into_response();
                }
            }
        }
        crate::features::observability::activity::record(
            "firewall",
            &format!(
                "nftables add {}/{} dport {}{}",
                spec.proto,
                if spec.outbound { "out" } else { "in" },
                spec.port,
                if spec.source.is_empty() {
                    String::new()
                } else {
                    format!(" from {}", spec.source)
                }
            ),
            "ok",
        );
        (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "applied",
                "command": flatten_commands(&adds),
                "engine": "nftables",
            })),
        )
            .into_response()
    } else {
        // Delete by handle: nft has no spec-based delete.
        let list_args: Vec<String> = ["-a", "list", "table", "inet", "carbon_panel"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (lst, stdout, _stderr) =
            match crate::features::containers::run_bounded("nft", &list_args, 15).await {
                Ok((true, o, _)) => (true, o, String::new()),
                Ok((false, _, e)) => (false, String::new(), e),
                Err(e) => {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": e, "engine": "nftables" })),
                    )
                        .into_response();
                }
            };
        if !lst {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "carbon_panel table not found (no rules to delete)", "engine": "nftables" })),
            )
                .into_response();
        }
        let Some(handle) = parse_nft_handle(
            &stdout,
            &spec.proto,
            spec.port,
            &spec.target.to_ascii_lowercase(),
            &spec.source,
        ) else {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "matching nftables rule not found", "engine": "nftables" })),
            )
                .into_response();
        };
        let del: Vec<String> = ["delete", "rule", "inet", "carbon_panel", chain, "handle"]
            .iter()
            .map(|s| s.to_string())
            .chain(std::iter::once(handle.to_string()))
            .collect();
        let _ = body;
        finish_engine_run(
            "nftables",
            body,
            spec,
            vec![std::iter::once("nft".to_string()).chain(del).collect()],
        )
        .await
    }
}

async fn apply_iptables(
    body: &FirewallRuleBody,
    args: &[String],
) -> axum::response::Response<axum::body::Body> {
    match crate::features::containers::run_bounded("iptables", args, 15).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "firewall",
                &format!(
                    "iptables {} {} dport {}{}",
                    body.action,
                    body.protocol,
                    body.port,
                    body.source
                        .as_deref()
                        .map(|s| format!(" from {s}"))
                        .unwrap_or_default()
                ),
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!({ "status": "applied", "command": std::iter::once("iptables".to_string()).chain(args.iter().cloned()).collect::<Vec<_>>() }))).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim().to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(action: &str, proto: &str, port: u16, source: &str) -> FirewallRuleBody {
        FirewallRuleBody {
            action: action.into(),
            protocol: proto.into(),
            port,
            source: Some(source.into()),
            direction: Some("in".into()),
            target: None,
            allow_lockout: false,
            dry_run: false,
        }
    }

    #[test]
    fn nft_ufw_firewalld_builders() {
        let spec = rule_spec(&FirewallRuleBody {
            action: "add".into(),
            protocol: "tcp".into(),
            port: 8443,
            source: Some("10.0.0.0/8".into()),
            direction: Some("in".into()),
            target: Some("DROP".into()),
            allow_lockout: false,
            dry_run: false,
        });
        let nft = build_nft_add_commands(&spec);
        assert_eq!(nft[0], vec!["nft", "add", "table", "inet", "carbon_panel"]);
        assert!(nft[1].iter().any(|a| a.contains("hook input")));
        assert_eq!(
            nft[2],
            vec![
                "nft",
                "add",
                "rule",
                "inet",
                "carbon_panel",
                "input",
                "ip saddr 10.0.0.0/8 tcp dport 8443 drop"
            ]
        );
        let ufw = build_ufw_args(&spec);
        assert_eq!(
            ufw,
            vec![
                "deny",
                "from",
                "10.0.0.0/8",
                "to",
                "any",
                "port",
                "8443",
                "proto",
                "tcp"
            ]
        );
        let fwd = build_firewalld_commands(&spec);
        assert!(fwd[0]
            .iter()
            .any(|a| a == "--add-rich-rule=rule family=\"ipv4\" source address=\"10.0.0.0/8\" port port=\"8443\" protocol=\"tcp\" drop"));
        assert_eq!(fwd[1], vec!["firewall-cmd", "--reload"]);

        // ufw simple form + delete prefix
        let simple = rule_spec(&FirewallRuleBody {
            action: "delete".into(),
            protocol: "tcp".into(),
            port: 80,
            source: None,
            direction: None,
            target: None,
            allow_lockout: false,
            dry_run: false,
        });
        assert_eq!(build_ufw_args(&simple), vec!["delete", "allow", "80/tcp"]);
        // firewalld simple port form
        let fwd2 = build_firewalld_commands(&simple);
        assert!(fwd2[0].iter().any(|a| a == "--remove-port=80/tcp"));
    }

    #[test]
    fn parse_nft_handle_finds_matching_rule() {
        let listing = "table inet carbon_panel {\n\tchain input { type filter hook input priority 0; policy accept; }\n\t\tip saddr 10.0.0.0/8 tcp dport 8443 drop # handle 7\n\t\ttcp dport 80 accept # handle 9\n\t}\n";
        assert_eq!(
            parse_nft_handle(listing, "tcp", 8443, "drop", "10.0.0.0/8"),
            Some(7)
        );
        assert_eq!(parse_nft_handle(listing, "tcp", 80, "accept", ""), Some(9));
        assert_eq!(parse_nft_handle(listing, "tcp", 443, "accept", ""), None);
        assert_eq!(parse_nft_handle(listing, "udp", 8443, "drop", ""), None);
        assert_eq!(parse_nft_handle(listing, "tcp", 8443, "accept", ""), None);
    }

    #[test]
    fn firewall_rule_validation() {
        assert_eq!(
            build_rule_args(&body("add", "tcp", 8080, "")).unwrap(),
            vec!["-A", "INPUT", "-p", "tcp", "--dport", "8080", "-j", "ACCEPT"]
        );
        assert!(build_rule_args(&body("add", "tcp", 8080, "10.0.0.0/8"))
            .unwrap()
            .contains(&"10.0.0.0/8".to_string()));
        assert!(build_rule_args(&body("add", "sctp", 1, "")).is_err());
        assert!(build_rule_args(&body("add", "tcp", 0, "")).is_err());
        assert!(build_rule_args(&body("flush", "tcp", 80, "")).is_err());
        assert!(build_rule_args(&body("add", "tcp", 80, "not-an-ip")).is_err());
        assert!(build_rule_args(&body("add", "tcp", 80, "10.0.0.0/99")).is_err());
        // IPv6 CIDR bounds
        assert!(build_rule_args(&body("add", "tcp", 443, "2001:db8::/32")).is_ok());
        assert!(build_rule_args(&body("add", "tcp", 443, "2001:db8::/129")).is_err());
        // SSH lockout guard only triggers on the unrestricted delete
        assert!(build_rule_args(&body("delete", "tcp", 22, "")).is_err());
        assert!(build_rule_args(&body("delete", "tcp", 22, "192.168.1.0/24")).is_ok());
        assert!(build_rule_args(&body("add", "tcp", 22, "")).is_ok());
        // DROP/REJECT validation & lockout guards
        let mut drop_ssh = body("add", "tcp", 22, "");
        drop_ssh.target = Some("DROP".into());
        assert!(build_rule_args(&drop_ssh).is_err());
        drop_ssh.source = Some("203.0.113.5".into());
        assert_eq!(
            build_rule_args(&drop_ssh)
                .unwrap()
                .last()
                .map(|s| s.as_str()),
            Some("DROP")
        );
        let mut drop_panel = body("add", "tcp", 18080, "");
        drop_panel.target = Some("REJECT".into());
        assert!(build_rule_args(&drop_panel).is_err());
        drop_panel.allow_lockout = true;
        assert!(build_rule_args(&drop_panel).is_ok());
        let mut bad_target = body("add", "tcp", 80, "");
        bad_target.target = Some("MASQUERADE".into());
        assert!(build_rule_args(&bad_target).is_err());
    }
}
