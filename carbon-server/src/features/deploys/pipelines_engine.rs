//! Git clone/build/health-probe deployment execution engine.
//! Extracted from `deploys/pipelines.rs`.

use std::{fs, path::Path};

use super::pipelines::{
    alternate_port, container_is_running, container_published_port, deploy_base_dir,
    pipeline_compose_override_path, pipeline_env_path, publish_pipeline_upstream, push_history,
    site_slug, ssh_prefix_for, target_of, DeployPipeline, DeployRun, LiveBuildStore,
};
use super::pipelines_handlers::valid_relative_deploy_path;
use crate::core::time::now_secs;

/// Run a command, streaming its stdout/stderr line-by-line into `log` (and
/// to the live SSE channel when `live_id` is set). The previous
/// `cmd.output()` implementation buffered everything until exit, so the
/// "live" build log stayed frozen for the whole build and multi-MB docker
/// output was held in memory twice.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_logged(
    log: &mut String,
    label: &str,
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    timeout_secs: u64,
    live: Option<(&LiveBuildStore, &str)>,
) -> bool {
    use tokio::io::AsyncReadExt;

    fn spawn_reader<R>(reader: R, tx: tokio::sync::mpsc::UnboundedSender<String>)
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
    {
        tokio::spawn(async move {
            let mut reader = tokio::io::BufReader::new(reader);
            let mut buf = [0u8; 8192];
            let mut partial = String::new();
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        partial.push_str(&String::from_utf8_lossy(&buf[..n]));
                        while let Some(pos) = partial.find('\n') {
                            let line: String = partial.drain(..=pos).collect();
                            let line = line.trim_end_matches(['\n', '\r']).to_string();
                            if tx.send(line).is_err() {
                                return;
                            }
                        }
                    }
                }
            }
            let tail = partial.trim_end_matches(['\n', '\r']);
            if !tail.is_empty() {
                let _ = tx.send(tail.to_string());
            }
        });
    }

    log.push_str(&format!("\n--- {label} ---\n"));
    if let Some((store, id)) = live {
        store.push_chunk(id, &format!("--- {label} ---"));
    }
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .kill_on_drop(true)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let gh_secret = if program == "git" {
        let envs = super::github::github_git_env("https://github.com/");
        for (k, v) in &envs {
            cmd.env(k, v);
        }
        super::github::load_github_config().map(|c| c.access_token)
    } else {
        None
    };
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            log.push_str(&format!("\n--- {label} failed to start: {e}\n"));
            return false;
        }
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    if let Some(out) = child.stdout.take() {
        spawn_reader(out, tx.clone());
    }
    if let Some(err) = child.stderr.take() {
        spawn_reader(err, tx.clone());
    }
    drop(tx);

    let collect = async {
        while let Some(line) = rx.recv().await {
            let line = match gh_secret.as_deref() {
                Some(sec) => crate::core::exec::redact_secret(&line, sec),
                None => line,
            };
            log.push_str(&line);
            log.push('\n');
            if log.len() > 512 * 1024 {
                let mut cut = log.len() - 512 * 1024;
                while cut < log.len() && !log.is_char_boundary(cut) {
                    cut += 1;
                }
                log.drain(..cut);
            }
            if let Some((store, id)) = live {
                store.push_chunk(id, &line);
            }
        }
        child.wait().await
    };
    match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), collect).await {
        Ok(Ok(status)) => status.success(),
        Ok(Err(e)) => {
            log.push_str(&format!("\n--- {label} failed: {e}\n"));
            false
        }
        Err(_) => {
            let msg = format!("\n--- {label} timed out after {timeout_secs}s\n");
            log.push_str(&msg);
            if let Some((store, id)) = live {
                store.push_chunk(id, msg.trim());
            }
            let _ = child.kill().await;
            false
        }
    }
}

pub(super) async fn probe_http_health(port: u16, health_path: &str, log: &mut String) -> bool {
    let path = if health_path.trim().is_empty() {
        "/"
    } else if health_path.starts_with('/') {
        health_path.trim()
    } else {
        return true;
    };
    let url = format!("http://127.0.0.1:{port}{path}");
    for _ in 0..10 {
        let ok = tokio::process::Command::new("curl")
            .args(["-fsS", "--max-time", "2", "-o", "/dev/null", &url])
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            log.push_str(&format!("\n--- health check passed: {url}\n"));
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    log.push_str(&format!(
        "\n--- health check warning: {url} did not respond 2xx within 20s\n"
    ));
    false
}

pub(super) async fn read_git_head(dir: &str) -> Option<String> {
    let out = tokio::process::Command::new("git")
        .args(["-C", dir, "rev-parse", "--short", "HEAD"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sha.is_empty() {
        None
    } else {
        Some(sha)
    }
}

async fn read_git_head_message(dir: &str) -> Option<String> {
    let out = tokio::process::Command::new("git")
        .args(["-C", dir, "log", "-1", "--pretty=%s"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if msg.is_empty() {
        None
    } else {
        // Char-based truncation: byte-slicing panics when a multi-byte
        // character straddles byte 140, killing the deploy task.
        Some(msg.chars().take(140).collect())
    }
}

pub(super) async fn run_pipeline(live: &LiveBuildStore, p: &mut DeployPipeline) {
    let started = now_secs();
    let dir = format!("{}/{}", deploy_base_dir().display(), p.id);
    let previous_head = read_git_head(&dir).await;
    let mut log = String::new();
    // Append a note to the saved log *and* the live stream.
    macro_rules! note {
        ($msg:expr) => {{
            let text = $msg.to_string();
            log.push_str(&text);
            live.push_chunk(&p.id, text.trim());
        }};
    }
    live.push_chunk(
        &p.id,
        &format!("==> Starting deploy for {} ({})", p.name, p.branch),
    );
    let ssh_prefix: Vec<String> = ssh_prefix_for(&p.id);
    let cloned = if !Path::new(&dir).join(".git").exists() {
        let _ = fs::create_dir_all(deploy_base_dir());
        // A previous failed clone can leave a non-empty dir without .git,
        // which would make every later clone fail ("already exists").
        if Path::new(&dir).exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        let mut args = ssh_prefix.clone();
        args.extend([
            "clone".to_string(),
            "--branch".to_string(),
            p.branch.clone(),
            "--single-branch".to_string(),
            p.repo_url.clone(),
            dir.clone(),
        ]);
        let first = run_logged(
            &mut log,
            "git clone",
            "git",
            &args,
            None,
            600,
            Some((live, &p.id)),
        )
        .await;
        if first {
            true
        } else {
            // The configured branch may not exist (e.g. wizard default
            // `main` on a `master`-default repo). Retry with the repo's
            // default branch instead of failing every deploy forever.
            note!(format!(
                "\n--- clone of branch '{}' failed; retrying with the repository's default branch\n",
                p.branch
            ));
            let _ = fs::remove_dir_all(&dir);
            let mut args2 = ssh_prefix.clone();
            args2.extend(["clone".to_string(), p.repo_url.clone(), dir.clone()]);
            let second = run_logged(
                &mut log,
                "git clone (default branch)",
                "git",
                &args2,
                None,
                600,
                Some((live, &p.id)),
            )
            .await;
            if second {
                let mut co = ssh_prefix.clone();
                co.extend([
                    "-C".to_string(),
                    dir.clone(),
                    "checkout".to_string(),
                    p.branch.clone(),
                ]);
                let checked = run_logged(
                    &mut log,
                    "git checkout branch",
                    "git",
                    &co,
                    None,
                    120,
                    Some((live, &p.id)),
                )
                .await;
                if !checked {
                    note!(format!(
                        "\n--- branch '{}' not found; deploying the default branch instead\n",
                        p.branch
                    ));
                }
            }
            second
        }
    } else {
        // Converge the checkout to the exact remote branch state via
        // fetch + reset --hard. `pull --ff-only` silently keeps a stale
        // local HEAD when upstream is rewound ("Already up to date") and
        // fails forever after a force-push; a deploy pipeline must always
        // build precisely what the branch points at right now.
        let mut fetch = ssh_prefix.clone();
        fetch.extend([
            "-C".to_string(),
            dir.clone(),
            "fetch".to_string(),
            "origin".to_string(),
            p.branch.clone(),
        ]);
        let fetched = run_logged(
            &mut log,
            "git fetch",
            "git",
            &fetch,
            None,
            600,
            Some((live, &p.id)),
        )
        .await;
        let reset_target: Option<&str> = if fetched {
            Some("FETCH_HEAD")
        } else {
            note!(format!(
                "\n--- fetch of branch '{}' failed; falling back to origin/HEAD\n",
                p.branch
            ));
            let mut fetch_all = ssh_prefix.clone();
            fetch_all.extend([
                "-C".to_string(),
                dir.clone(),
                "fetch".to_string(),
                "origin".to_string(),
            ]);
            let fetched_all = run_logged(
                &mut log,
                "git fetch (all)",
                "git",
                &fetch_all,
                None,
                600,
                Some((live, &p.id)),
            )
            .await;
            if fetched_all {
                Some("origin/HEAD")
            } else {
                None
            }
        };
        match reset_target {
            Some(target) => {
                let mut reset = ssh_prefix.clone();
                reset.extend([
                    "-C".to_string(),
                    dir.clone(),
                    "reset".to_string(),
                    "--hard".to_string(),
                    target.to_string(),
                ]);
                run_logged(
                    &mut log,
                    "git reset --hard",
                    "git",
                    &reset,
                    None,
                    120,
                    Some((live, &p.id)),
                )
                .await
            }
            None => false,
        }
    };

    let target = target_of(p);
    let mut ok = cloned;

    // Optional build step (dockerfile/static targets): operators run their
    // own build (npm run build, etc.) inside the checkout.
    if ok && !p.build_command.trim().is_empty() && target != "compose" {
        ok = run_logged(
            &mut log,
            "build command",
            "sh",
            &["-c".to_string(), p.build_command.clone()],
            Some(&dir),
            900,
            Some((live, &p.id)),
        )
        .await;
    }

    // Per-pipeline env: written next to (not inside) the checkout, 0600,
    // injected via --env-file / docker run. Values never appear in argv/logs.
    let env_file = pipeline_env_path(&p.id);
    if ok && !p.env_vars.trim().is_empty() {
        match crate::features::containers::validate_env_content(&p.env_vars) {
            Ok(_) => {
                let mut content = p.env_vars.clone();
                if !content.ends_with('\n') {
                    content.push('\n');
                }
                if let Err(e) = crate::platform::paths::atomic_write(&env_file, content) {
                    note!(format!("\n--- failed to write pipeline .env: {e}\n"));
                    ok = false;
                }
            }
            Err(e) => {
                note!(format!("\n--- invalid pipeline env: {e}\n"));
                ok = false;
            }
        }
    }

    // Set when blue/green already flipped the upstream (DEP-05) so the
    // generic auto-publish below doesn't repoint it at the old port.
    let mut bg_active_port: Option<u16> = None;
    let deploy_ok = if ok {
        match target.as_str() {
            "dockerfile" => {
                let image = format!("carbon-deploy-{}:latest", p.id);
                let prev_image = format!("carbon-deploy-{}:prev", p.id);
                // Join the shared app network so a provisioned DB container is
                // reachable by name (127.0.0.1 inside a container is itself).
                let shared_net = crate::platform::docker_client::ensure_app_network()
                    .await
                    .is_ok();
                if !shared_net {
                    note!("\n--- warning: could not create shared app network; DB hostname resolution may fail\n");
                }
                // `create_deploy` defaults dockerfile to "Dockerfile" when the
                // wizard sends none, so "requested file exists" — not
                // "requested is non-empty" — decides. Previously a detected
                // Node/Python/Go repo (no Dockerfile, generated one present)
                // still built `-f Dockerfile` and failed every deploy.
                let requested = p.dockerfile.trim();
                let dockerfile =
                    if !requested.is_empty() && Path::new(&dir).join(requested).exists() {
                        requested.to_string()
                    } else if requested.is_empty() && Path::new(&dir).join("Dockerfile").exists() {
                        "Dockerfile".to_string()
                    } else if let Some(ref gen_df) = p.generated_dockerfile {
                        if requested.is_empty() || requested == "Dockerfile" {
                            let target_df = Path::new(&dir).join("Dockerfile.carbon");
                            let _ = crate::platform::paths::atomic_write(&target_df, gen_df);
                            note!("\n--- wrote generated Dockerfile.carbon\n");
                            "Dockerfile.carbon".to_string()
                        } else {
                            requested.to_string()
                        }
                    } else if requested.is_empty() {
                        "Dockerfile".to_string()
                    } else {
                        requested.to_string()
                    };
                // Retain the currently-running image as `:prev` for 1-click rollback.
                let tagged_prev = tokio::process::Command::new("docker")
                    .args(["tag", &image, &prev_image])
                    .status()
                    .await
                    .map(|s| s.success())
                    .unwrap_or(false);
                if tagged_prev {
                    p.prev_image_tag = Some(prev_image.clone());
                    p.prev_deployed_epoch = p.last_deploy_epoch;
                }
                if !valid_relative_deploy_path(&dockerfile) {
                    note!("\n--- dockerfile path escapes the repo checkout; refusing to build\n");
                }
                let built = if valid_relative_deploy_path(&dockerfile) {
                    run_logged(
                        &mut log,
                        "docker build",
                        "docker",
                        &[
                            "build".to_string(),
                            "-t".to_string(),
                            image.clone(),
                            "-f".to_string(),
                            Path::new(&dir)
                                .join(&dockerfile)
                                .to_string_lossy()
                                .into_owned(),
                            dir.clone(),
                        ],
                        None,
                        900,
                        Some((live, &p.id)),
                    )
                    .await
                } else {
                    false
                };
                if !built {
                    false
                } else if p.blue_green
                    && !p.domain.trim().is_empty()
                    && container_is_running(&format!("carbon-{}", p.id)).await
                {
                    // ---- Blue/green swap (DEP-05) ----
                    let cname = format!("carbon-{}", p.id);
                    let bg_name = format!("{cname}-bg");
                    let port = if p.app_port == 0 { 80 } else { p.app_port };
                    let current_port = container_published_port(&cname, port).await.unwrap_or(port);
                    let new_port = alternate_port(current_port, port);
                    let bg_image = format!("carbon-deploy-{}:bg-{}", p.id, started);
                    let tagged = run_logged(
                        &mut log,
                        "docker tag bg image",
                        "docker",
                        &["tag".to_string(), image.clone(), bg_image.clone()],
                        None,
                        60,
                        Some((live, &p.id)),
                    )
                    .await;
                    let _ = run_logged(
                        &mut log,
                        "docker rm stale bg",
                        "docker",
                        &["rm".to_string(), "-f".to_string(), bg_name.clone()],
                        None,
                        60,
                        Some((live, &p.id)),
                    )
                    .await;
                    let mut bg_args = vec![
                        "run".to_string(),
                        "-d".to_string(),
                        "--name".to_string(),
                        bg_name.clone(),
                        "--restart".to_string(),
                        "unless-stopped".to_string(),
                        "-p".to_string(),
                        format!("127.0.0.1:{new_port}:{port}"),
                    ];
                    if shared_net {
                        bg_args.push("--network".to_string());
                        bg_args.push(crate::platform::docker_client::APP_NETWORK.to_string());
                    }
                    if env_file.exists() {
                        bg_args.push("--env-file".to_string());
                        bg_args.push(env_file.to_string_lossy().into_owned());
                    }
                    bg_args.push(bg_image.clone());
                    let bg_started = tagged
                        && run_logged(
                            &mut log,
                            "docker run bg",
                            "docker",
                            &bg_args,
                            None,
                            120,
                            Some((live, &p.id)),
                        )
                        .await;
                    let healthy =
                        bg_started && probe_http_health(new_port, &p.health_path, &mut log).await;
                    if !healthy {
                        note!("\n--- blue/green aborted: new version unhealthy; old version keeps serving\n");
                        let _ = run_logged(
                            &mut log,
                            "docker rm failed bg",
                            "docker",
                            &["rm".to_string(), "-f".to_string(), bg_name.clone()],
                            None,
                            60,
                            Some((live, &p.id)),
                        )
                        .await;
                        false
                    } else if !publish_pipeline_upstream(p, new_port).await {
                        note!("\n--- blue/green aborted: upstream switch failed; old version keeps serving\n");
                        let _ = run_logged(
                            &mut log,
                            "docker rm failed bg",
                            "docker",
                            &["rm".to_string(), "-f".to_string(), bg_name.clone()],
                            None,
                            60,
                            Some((live, &p.id)),
                        )
                        .await;
                        false
                    } else {
                        // Upstream flipped: drain + remove the old container,
                        // promote bg under the canonical name.
                        let _ = run_logged(
                            &mut log,
                            "docker stop old",
                            "docker",
                            &["stop".to_string(), cname.clone()],
                            None,
                            120,
                            Some((live, &p.id)),
                        )
                        .await;
                        let _ = run_logged(
                            &mut log,
                            "docker rm old",
                            "docker",
                            &["rm".to_string(), cname.clone()],
                            None,
                            60,
                            Some((live, &p.id)),
                        )
                        .await;
                        let _ = run_logged(
                            &mut log,
                            "docker rename bg",
                            "docker",
                            &["rename".to_string(), bg_name.clone(), cname.clone()],
                            None,
                            60,
                            Some((live, &p.id)),
                        )
                        .await;
                        note!(format!(
                            "\n--- blue/green complete: {} now served from port {} (was {})\n",
                            p.domain, new_port, current_port
                        ));
                        bg_active_port = Some(new_port);
                        true
                    }
                } else {
                    let cname = format!("carbon-{}", p.id);
                    let _ = run_logged(
                        &mut log,
                        "docker rm previous",
                        "docker",
                        &["rm".to_string(), "-f".to_string(), cname.clone()],
                        None,
                        60,
                        Some((live, &p.id)),
                    )
                    .await;
                    let port = if p.app_port == 0 { 80 } else { p.app_port };
                    let mut run_args = vec![
                        "run".to_string(),
                        "-d".to_string(),
                        "--name".to_string(),
                        cname,
                        "--restart".to_string(),
                        "unless-stopped".to_string(),
                        "-p".to_string(),
                        format!("127.0.0.1:{port}:{port}"),
                    ];
                    if shared_net {
                        run_args.push("--network".to_string());
                        run_args.push(crate::platform::docker_client::APP_NETWORK.to_string());
                    }
                    if env_file.exists() {
                        run_args.push("--env-file".to_string());
                        run_args.push(env_file.to_string_lossy().into_owned());
                    }
                    run_args.push(image);
                    let started_ok = run_logged(
                        &mut log,
                        "docker run",
                        "docker",
                        &run_args,
                        None,
                        120,
                        Some((live, &p.id)),
                    )
                    .await;
                    if started_ok {
                        let _ = probe_http_health(port, &p.health_path, &mut log).await;
                        // First blue/green deploy (no prior container to
                        // swap against): publish the upstream on the app
                        // port so the next deploy has a site to flip.
                        if p.blue_green
                            && !p.domain.trim().is_empty()
                            && publish_pipeline_upstream(p, port).await
                        {
                            bg_active_port = Some(port);
                            note!(format!(
                                "\n--- blue/green: published {} -> 127.0.0.1:{port} (first deploy)\n",
                                p.domain
                            ));
                        }
                    }
                    started_ok
                }
            }
            "static" => {
                let domain = p.domain.trim().to_ascii_lowercase();
                if domain.is_empty() || !crate::features::sites::vhosts::is_valid_domain(&domain) {
                    note!("\n--- static target requires a valid pipeline domain\n");
                    false
                } else {
                    let dist = Path::new(&dir).join("dist");
                    let docroot = if dist.is_dir() {
                        dist
                    } else {
                        Path::new(&dir).to_path_buf()
                    };
                    match crate::features::sites::vhosts::upsert_static_site(
                        &site_slug(&p.name, &p.id),
                        vec![domain],
                        &docroot.to_string_lossy(),
                    )
                    .await
                    {
                        Ok(_) => {
                            note!("\n--- static site updated\n");
                            true
                        }
                        Err(e) => {
                            note!(format!("\n--- static site update failed: {e}\n"));
                            false
                        }
                    }
                }
            }
            _ => {
                // compose (default, backward compatible)
                if !valid_relative_deploy_path(&p.compose_file) {
                    note!("\n--- compose_file escapes the repo checkout; refusing to deploy\n");
                    false
                } else {
                    let compose = Path::new(&dir).join(&p.compose_file);
                    let mut args = vec![
                        "compose".to_string(),
                        "-f".to_string(),
                        compose.to_string_lossy().into_owned(),
                    ];
                    // Put the compose project's default network onto the
                    // shared app network so services resolve provisioned DB
                    // containers by name.
                    if crate::platform::docker_client::ensure_app_network()
                        .await
                        .is_ok()
                    {
                        let override_path = pipeline_compose_override_path(&p.id);
                        let override_yaml = format!(
                            "networks:\n  default:\n    external: true\n    name: {}\n",
                            crate::platform::docker_client::APP_NETWORK
                        );
                        if crate::platform::paths::atomic_write(&override_path, override_yaml)
                            .is_ok()
                        {
                            args.push("-f".to_string());
                            args.push(override_path.to_string_lossy().into_owned());
                        }
                    }
                    if env_file.exists() {
                        args.push("--env-file".to_string());
                        args.push(env_file.to_string_lossy().into_owned());
                    }
                    args.push("up".to_string());
                    args.push("-d".to_string());
                    args.push("--build".to_string());
                    run_logged(
                        &mut log,
                        "docker compose",
                        "docker",
                        &args,
                        None,
                        900,
                        Some((live, &p.id)),
                    )
                    .await
                }
            }
        }
    } else {
        false
    };

    if deploy_ok && p.auto_publish && bg_active_port.is_none() && !p.domain.trim().is_empty() {
        let port = if p.app_port == 0 { 80 } else { p.app_port };
        if publish_pipeline_upstream(p, port).await {
            note!(format!("\n--- auto-published {}\n", p.domain));
        } else {
            note!(format!(
                "\n--- auto-publish warning: {} publishing failed\n",
                p.domain
            ));
        }
    }

    let current_head = if cloned {
        read_git_head(&dir).await
    } else {
        None
    };
    let commit_message = if cloned {
        read_git_head_message(&dir).await
    } else {
        None
    };
    if deploy_ok && previous_head.is_some() && previous_head != current_head {
        p.prev_commit = previous_head;
    }

    if log.len() > 16384 {
        // Keep the tail: the failure reason is at the end of a long build.
        let mut cut = log.len() - 16384;
        while cut < log.len() && !log.is_char_boundary(cut) {
            cut += 1;
        }
        log.drain(..cut);
    }
    let finished = now_secs();
    let status = if deploy_ok {
        "success".to_string()
    } else {
        "failed".to_string()
    };
    push_history(
        &mut p.history,
        DeployRun {
            status: status.clone(),
            started_epoch: started,
            duration_secs: finished.saturating_sub(started),
            commit: current_head,
            commit_message,
            note: if deploy_ok {
                "deploy succeeded".to_string()
            } else {
                "deploy failed".to_string()
            },
        },
    );
    // Lines were already streamed (and buffered for replay) by run_logged;
    // pushing the whole log again here duplicated every line for viewers.
    live.push_chunk(
        &p.id,
        &format!(
            "==> Deploy {} in {}s",
            status,
            finished.saturating_sub(started)
        ),
    );
    p.last_deploy_epoch = Some(finished);
    p.last_status = Some(status);
    p.last_log = Some(log);
}
