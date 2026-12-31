//! 1-Prompt App Launch Orchestrator (`launch_app`).
//!
//! Turns a single prompt — *"Deploy this repo to myapp.com with Postgres, SSL,
//! and daily backups"* — into a guarded, auditable, reversible sequence backed
//! by the pure planner in [`super::launch_plan`] and composite rollbacks in
//! [`super::undo`].

use axum::{body::to_bytes, response::IntoResponse, Json as AxumJson};
use serde_json::{json, Value};

pub use super::launch_plan::{approval_summary, build_launch_plan, LaunchAppInput};
use super::launch_plan::{choose_host_port, db_env_and_url, db_name_for_app, resolve_db_spec};
use super::undo::{record_composite, UndoStep};
use super::McpState;
use crate::features::identity::auth::{random_hex, ExposureMode};

async fn response_json<F, R>(fut: F) -> (bool, Value)
where
    F: std::future::Future<Output = R>,
    R: IntoResponse,
{
    let r = fut.await.into_response();
    let ok = r.status().is_success();
    let bytes = to_bytes(r.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap_or_default();
    let val = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes).into_owned()));
    (ok, val)
}

/// Execute the full 1-prompt launch flow and return a structured Launch Receipt.
pub async fn execute_launch(state: &McpState, input: LaunchAppInput) -> Result<Value, String> {
    let (default_mode, cloudflare_enabled, public_url) = {
        let cfg = state.auth.config.lock().unwrap_or_else(|e| e.into_inner());
        (
            cfg.exposure_mode.clone(),
            cfg.cloudflare_enabled,
            cfg.public_url.clone(),
        )
    };
    let plan = build_launch_plan(&input, &default_mode)?;
    if input.dry_run.unwrap_or(false) {
        return Ok(plan);
    }

    let repo_url = plan["repo_url"]
        .as_str()
        .unwrap_or(&input.repo_url)
        .to_string();
    let app_name = plan["app_name"].as_str().unwrap_or("app").to_string();
    let branch = plan["branch"].as_str().unwrap_or("main").to_string();
    let domain = input
        .domain
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    let mode_str = plan["mode"].as_str().unwrap_or("direct").to_string();
    let mode = if mode_str == "tunnel" {
        ExposureMode::Tunnel
    } else {
        ExposureMode::Direct
    };
    let db_spec = resolve_db_spec(input.database.as_deref())?;
    let want_ssl = input.ssl.unwrap_or(domain.is_some());
    let want_backup = input.daily_backup.unwrap_or(db_spec.is_some());
    let retention = input.backup_retention.unwrap_or(7).clamp(1, 50);

    let mut warnings: Vec<String> = Vec::new();
    let mut undo_steps: Vec<UndoStep> = Vec::new();

    // Step 1: Detect stack & port (if omitted).
    let detected =
        crate::features::deploys::pipelines::detect_repo_url(&repo_url, Some(branch.as_str()))
            .await
            .ok();
    let port = input
        .port
        .or_else(|| detected.as_ref().map(|d| d.port).filter(|p| *p > 0))
        .unwrap_or(3000);
    let target_type = detected
        .as_ref()
        .map(|d| d.target_type.clone())
        .unwrap_or_else(|| "dockerfile".to_string());
    let compose_file = detected.as_ref().and_then(|d| d.compose_file.clone());
    let detected_stack = detected
        .as_ref()
        .map(|d| d.framework.clone())
        .unwrap_or_else(|| "unknown".to_string());
    let generated_dockerfile = detected
        .as_ref()
        .and_then(|d| d.generated_dockerfile.clone())
        .filter(|s| !s.trim().is_empty());

    // Step 2: Build env lines & optionally provision loopback-bound DB.
    let mut env_lines: Vec<String> = input
        .env
        .unwrap_or_default()
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    let mut db_receipt = Value::Null;
    let mut backup_target = "compose".to_string();

    if let Some(spec) = db_spec {
        let ct_name = format!("carbon-db-{app_name}");
        let db_name = db_name_for_app(&app_name);
        let password = random_hex(16);
        // Apps and their DB join a shared user-defined Docker network so the
        // app can resolve the DB container by name (127.0.0.1 inside a
        // container is the app itself, not the host).
        let net_ok = crate::platform::docker_client::ensure_app_network().await;
        if let Err(e) = &net_ok {
            warnings.push(format!(
                "could not create shared Docker network {}: {e}",
                crate::platform::docker_client::APP_NETWORK
            ));
        }
        let (ct_env, conn_url) = db_env_and_url(&spec, &db_name, &password, &ct_name);
        let db_volume = format!("carbon_{app_name}_{}_data", spec.engine);
        let host_port = choose_host_port(spec.default_host_port);
        if host_port != spec.default_host_port {
            warnings.push(format!(
                "host port {} was busy; binding {} to 127.0.0.1:{} instead",
                spec.default_host_port, ct_name, host_port
            ));
        }
        let (ok, ct_resp) = response_json(crate::features::containers::create_container(AxumJson(
            crate::features::containers::CreateContainerRequest {
                name: ct_name.clone(),
                image: spec.image.to_string(),
                ports: Some(vec![format!(
                    "127.0.0.1:{}:{}",
                    host_port, spec.container_port
                )]),
                env: Some(ct_env),
                volumes: Some(vec![format!("{db_volume}:{}", spec.data_dir)]),
                restart: Some("unless-stopped".to_string()),
            },
        )))
        .await;
        if ok {
            let ct_id = ct_resp
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or(&ct_name)
                .chars()
                .take(12)
                .collect::<String>();
            if net_ok.is_ok() {
                let connect = crate::core::exec::run_bounded(
                    "docker",
                    &[
                        "network".to_string(),
                        "connect".to_string(),
                        crate::platform::docker_client::APP_NETWORK.to_string(),
                        ct_name.clone(),
                    ],
                    30,
                )
                .await;
                match connect {
                    Ok((true, _, _)) => {}
                    Ok((false, _, stderr)) => warnings.push(format!(
                        "could not attach {ct_name} to shared app network: {}",
                        stderr.trim()
                    )),
                    Err(e) => warnings.push(format!(
                        "could not attach {ct_name} to shared app network: {e}"
                    )),
                }
            }
            // Roll back the DB container and its named volume on undo_change.
            // Stored in execution order; undo replays in reverse so the volume
            // step is pushed first and runs after the container is removed.
            undo_steps.push(UndoStep::RemoveVolume {
                name: db_volume.clone(),
            });
            undo_steps.push(UndoStep::RemoveContainer {
                id: ct_name.clone(),
            });
            if !conn_url.is_empty() {
                env_lines.push(format!("{}={conn_url}", spec.env_key));
            }
            backup_target = format!("db:{ct_id}:{db_name}");
            db_receipt = json!({
                "engine": spec.engine,
                "container": ct_name,
                "container_id": ct_id,
                "database": db_name,
                "env_key_injected": spec.env_key,
                "bound": format!("127.0.0.1:{host_port}"),
            });
        } else {
            warnings.push(format!(
                "database provisioning ({}) returned an error: {} — continuing without DB",
                spec.engine, ct_resp
            ));
        }
    }

    // Step 3: Create & trigger deploy pipeline.
    let (create_ok, created) = response_json(crate::features::deploys::pipelines::create_deploy(
        AxumJson(crate::features::deploys::pipelines::CreateDeployRequest {
            name: app_name.clone(),
            repo_url: repo_url.clone(),
            branch: Some(branch.clone()),
            compose_file,
            target_type: Some(target_type.clone()),
            env_vars: if env_lines.is_empty() {
                None
            } else {
                Some(env_lines.join("\n"))
            },
            app_port: Some(port),
            build_command: None,
            domain: domain.clone(),
            dockerfile: None,
            health_path: Some("/".to_string()),
            auto_publish: Some(false),
            blue_green: Some(false),
            preview_enabled: Some(false),
            preview_base_domain: None,
            generated_dockerfile,
        }),
    ))
    .await;
    if !create_ok {
        return Err(format!("failed to create deploy pipeline: {created}"));
    }
    let pipeline_id = created
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "deploy pipeline created without id".to_string())?
        .to_string();
    undo_steps.push(UndoStep::DeleteDeployPipeline {
        pipeline_id: pipeline_id.clone(),
    });
    // Also remove the running app container created by the deploy pipeline.
    // (Reverse replay removes the container before deleting the pipeline row.)
    undo_steps.push(UndoStep::RemoveContainer {
        id: format!("carbon-{pipeline_id}"),
    });

    let (trig_ok, trig_resp) = response_json(crate::features::deploys::pipelines::trigger_deploy(
        axum::Extension(state.live_builds.clone()),
        axum::extract::Path(pipeline_id.clone()),
    ))
    .await;
    let deploy_status = trig_resp
        .get("last_status")
        .and_then(|v| v.as_str())
        .unwrap_or(if trig_ok { "ok" } else { "error" })
        .to_string();
    if !trig_ok || deploy_status == "error" || deploy_status == "failed" {
        warnings.push(format!(
            "build reported status '{deploy_status}' — inspect pipeline '{pipeline_id}' logs or call undo_change"
        ));
    }

    // Step 3b: Auto-register GitHub HMAC push/PR webhook when connected.
    let mut webhook_receipt = Value::Null;
    let gh_repo = crate::features::deploys::github::parse_github_owner_repo(&repo_url);
    let want_webhook = input
        .auto_webhook
        .unwrap_or(crate::features::deploys::github::load_github_config().is_some());
    if want_webhook {
        if let (Some((owner, repo)), Some(base)) = (
            gh_repo,
            public_url
                .as_deref()
                .map(|s| s.trim().trim_end_matches('/'))
                .filter(|s| !s.is_empty()),
        ) {
            if let Some(secret) = crate::features::deploys::pipelines::load_pipelines()
                .into_iter()
                .find(|p| p.id == pipeline_id)
                .map(|p| p.webhook_secret)
            {
                let cb = format!("{base}/api/hooks/deploy/{pipeline_id}");
                match crate::features::deploys::github::create_webhook(
                    &owner,
                    &repo,
                    &cb,
                    &secret,
                    vec!["push".to_string(), "pull_request".to_string()],
                )
                .await
                {
                    Ok((hook_id, created_hook, _)) => {
                        if created_hook {
                            undo_steps.push(UndoStep::RemoveGithubWebhook {
                                owner: owner.clone(),
                                repo: repo.clone(),
                                hook_id,
                            });
                        }
                        webhook_receipt = json!({
                            "hook_id": hook_id,
                            "created": created_hook,
                            "repo": format!("{owner}/{repo}"),
                        });
                    }
                    Err(e) => warnings.push(format!("GitHub webhook skipped: {e}")),
                }
            }
        }
    }

    // Step 4: Auto-upsert Cloudflare DNS A record (direct mode) & publish domain.
    let mut published_url = format!("http://127.0.0.1:{port}");
    let mut ssl_status = "skipped".to_string();
    let mut dns_receipt = Value::Null;
    let cf_cfg = crate::features::edge::tunnel::load_cf_config();
    let in_cf_zone = domain
        .as_deref()
        .zip(cf_cfg.as_ref())
        .is_some_and(|(d, c)| crate::features::edge::cf_zone::domain_in_zone(d, &c.zone_name));

    if let Some(ref d) = domain {
        if mode == ExposureMode::Direct && in_cf_zone && input.auto_dns.unwrap_or(true) {
            if let Some(ip) = crate::features::edge::dns_check::detect_public_ipv4() {
                let proxied = input.proxied.unwrap_or(true);
                match crate::features::edge::cf_zone::upsert_dns_record("A", d, &ip, proxied, 1)
                    .await
                {
                    Ok((record_id, created_dns, _)) => {
                        if created_dns && !record_id.is_empty() {
                            undo_steps.push(UndoStep::RemoveCloudflareDnsRecord {
                                record_id: record_id.clone(),
                            });
                        }
                        dns_receipt = json!({
                            "id": record_id,
                            "created": created_dns,
                            "name": d,
                            "content": ip,
                            "proxied": proxied,
                        });
                    }
                    Err(e) => warnings.push(format!("Cloudflare DNS upsert failed: {e}")),
                }
            } else {
                warnings
                    .push("Could not detect host public IPv4 for Cloudflare DNS A record".into());
            }
        }
        let (pub_ok, pub_resp) = response_json(crate::features::edge::publish::publish_with_mode(
            default_mode,
            cloudflare_enabled,
            crate::features::edge::publish::UnifiedPublishRequest {
                name: app_name.clone(),
                host: Some(d.clone()),
                upstream_url: format!("http://127.0.0.1:{port}"),
                mode: Some(mode.clone()),
                protect_access: None,
                allow_email: None,
            },
        ))
        .await;
        if pub_ok {
            if mode == ExposureMode::Tunnel {
                ssl_status = "tunnel_managed".to_string();
                let hostname = pub_resp
                    .get("hostname")
                    .and_then(|v| v.as_str())
                    .unwrap_or(d)
                    .to_string();
                undo_steps.push(UndoStep::RemoveTunnelSubdomain {
                    subdomain: hostname,
                });
                published_url = format!("https://{d}");
            } else {
                let site_id = pub_resp
                    .pointer("/site/id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                if let Some(ref sid) = site_id {
                    undo_steps.push(UndoStep::RemoveSiteById {
                        site_id: sid.clone(),
                    });
                } else {
                    undo_steps.push(UndoStep::RemoveSiteByDomain { domain: d.clone() });
                }
                published_url = format!("http://{d}");
                // Caddy sites get automatic HTTPS from Caddy itself; do not run
                // Carbon's Nginx/ACME flow against a Caddy-owned edge.
                let caddy_manages_tls =
                    pub_resp.get("proxy").and_then(|v| v.as_str()) == Some("caddy");
                if caddy_manages_tls {
                    ssl_status = "active".to_string();
                    published_url = format!("https://{d}");
                } else if want_ssl {
                    let challenge = input.ssl_challenge.clone().unwrap_or_else(|| {
                        if in_cf_zone {
                            "dns-01".to_string()
                        } else {
                            "http-01".to_string()
                        }
                    });
                    let dom_clone = d.clone();
                    let sid_clone = site_id.clone();
                    let acme_res = tokio::task::spawn_blocking(move || {
                        crate::features::edge::acme::issue_certificate(
                            crate::features::edge::acme::IssueBody {
                                domains: vec![dom_clone],
                                challenge,
                                site_id: sid_clone,
                                staging: false,
                            },
                        )
                    })
                    .await;
                    match acme_res {
                        Ok(Ok(_)) => {
                            ssl_status = "active".to_string();
                            published_url = format!("https://{d}");
                        }
                        Ok(Err(e)) => {
                            ssl_status = "pending".to_string();
                            warnings.push(format!(
                                "SSL cert not issued yet ({e}). Point {d} A-record to this server IP and retry certificate issuance."
                            ));
                        }
                        Err(_) => {
                            ssl_status = "pending".to_string();
                            warnings
                                .push("ACME task panicked while issuing SSL certificate.".into());
                        }
                    }
                }
            }
        } else {
            warnings.push(format!("publishing to {d} failed: {pub_resp}"));
        }
    }

    // Step 6: Daily backup policy (DB dump when DB exists, otherwise compose).
    let mut backup_policy_id: Option<String> = None;
    if want_backup {
        match crate::features::backups::policies::create_policy_data(
            crate::features::backups::policies::PolicyBody {
                name: format!("{app_name}-daily"),
                target: backup_target.clone(),
                label: Some(format!("{app_name}-db")),
                interval: Some("daily".to_string()),
                retention: Some(retention),
                destination: None,
                enabled: Some(true),
            },
        ) {
            Ok(policy) => {
                backup_policy_id = Some(policy.id.clone());
                undo_steps.push(UndoStep::RemoveBackupPolicy {
                    policy_id: policy.id,
                });
            }
            Err((_, e)) => warnings.push(format!("could not create daily backup policy: {e}")),
        }
    }

    // Step 7: Record a single composite undo entry for 1-click rollback.
    let target_label = domain.clone().unwrap_or_else(|| app_name.clone());
    let summary =
        format!("Launched {app_name} -> {target_label} (pipeline {pipeline_id}, ssl={ssl_status})");
    let undo_id = record_composite("launch_app", &target_label, &summary, undo_steps);

    let mut next_steps: Vec<String> = Vec::new();
    if ssl_status == "pending" {
        if let Some(ref d) = domain {
            next_steps.push(format!(
                "Add DNS A record for {d} pointing to this VPS IP, then check with check_dns_propagation."
            ));
        }
    }
    next_steps.push(format!(
        "If anything looks wrong, roll back the entire launch with undo_change(id=\"{undo_id}\")."
    ));

    Ok(json!({
        "status": if warnings.is_empty() { "launched" } else { "partial" },
        "app_name": app_name,
        "url": published_url,
        "domain": domain,
        "mode": mode_str,
        "ssl_status": ssl_status,
        "detected_stack": detected_stack,
        "target_type": target_type,
        "port": port,
        "pipeline_id": pipeline_id,
        "deploy_status": deploy_status,
        "database": db_receipt,
        "dns_record": dns_receipt,
        "webhook": webhook_receipt,
        "backup_policy_id": backup_policy_id,
        "backup_target": if backup_policy_id.is_some() { Some(backup_target) } else { None },
        "undo_id": undo_id,
        "warnings": warnings,
        "next_steps": next_steps,
    }))
}
