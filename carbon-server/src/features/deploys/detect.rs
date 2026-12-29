//! Zero-config repository stack detector & safe Dockerfile generator.
//!
//! Pure filesystem inspection (no shell-outs, no network). Detects Docker
//! Compose, existing Dockerfile, Node.js (Next.js / Vite / Express), Python
//! (FastAPI / Flask / Django), Go, and plain static sites. Never overwrites a
//! user's existing `Dockerfile`; generated templates are written as
//! `Dockerfile.carbon`.

use serde::Serialize;
use std::{fs, path::Path};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StackDetection {
    /// Target type compatible with `deploys.rs`: `compose` | `dockerfile` | `static`.
    pub target_type: String,
    /// Human-readable framework / runtime label.
    pub framework: String,
    /// Detected package manager if applicable (`npm`, `pnpm`, `yarn`, `pip`, `go`).
    pub package_manager: Option<String>,
    /// Suggested HTTP port exposed by the app.
    pub port: u16,
    /// Suggested compose file when `target_type == "compose"`.
    pub compose_file: Option<String>,
    /// Generated `Dockerfile.carbon` content when no `Dockerfile` exists.
    pub generated_dockerfile: Option<String>,
    /// Helpful notes/warnings for the operator or agent.
    pub warnings: Vec<String>,
}

fn parse_expose_port(dockerfile: &str) -> Option<u16> {
    for line in dockerfile.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("EXPOSE ")
            .or_else(|| trimmed.strip_prefix("expose "))
        {
            for tok in rest.split_whitespace() {
                let port_str = tok.split('/').next().unwrap_or(tok);
                if let Ok(p) = port_str.parse::<u16>() {
                    if p > 0 {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

fn detect_node(dir: &Path) -> Option<StackDetection> {
    let pkg_raw = fs::read_to_string(dir.join("package.json")).ok()?;
    let pkg: serde_json::Value = serde_json::from_str(&pkg_raw).ok()?;
    let pm = if dir.join("pnpm-lock.yaml").exists() {
        "pnpm"
    } else if dir.join("yarn.lock").exists() {
        "yarn"
    } else {
        "npm"
    };
    let deps_text = format!(
        "{} {}",
        pkg.get("dependencies").unwrap_or(&serde_json::Value::Null),
        pkg.get("devDependencies")
            .unwrap_or(&serde_json::Value::Null)
    );
    let scripts_text = pkg
        .get("scripts")
        .unwrap_or(&serde_json::Value::Null)
        .to_string();

    let (framework, target_type, port, generated_dockerfile, warnings) = if deps_text
        .contains("\"next\"")
    {
        (
                "Next.js",
                "dockerfile",
                3000,
                match pm {
                    "pnpm" => "FROM node:22-alpine AS build\nWORKDIR /app\nRUN corepack enable\nCOPY package.json pnpm-lock.yaml ./\nRUN pnpm install --frozen-lockfile\nCOPY . .\nRUN pnpm build\nFROM node:22-alpine\nWORKDIR /app\nENV NODE_ENV=production\nCOPY --from=build /app ./\nUSER node\nEXPOSE 3000\nCMD [\"npx\",\"next\",\"start\",\"-H\",\"0.0.0.0\",\"-p\",\"3000\"]\n",
                    "yarn" => "FROM node:22-alpine AS build\nWORKDIR /app\nCOPY package.json yarn.lock ./\nRUN yarn install --frozen-lockfile\nCOPY . .\nRUN yarn build\nFROM node:22-alpine\nWORKDIR /app\nENV NODE_ENV=production\nCOPY --from=build /app ./\nUSER node\nEXPOSE 3000\nCMD [\"yarn\",\"start\",\"-H\",\"0.0.0.0\",\"-p\",\"3000\"]\n",
                    _ => "FROM node:22-alpine AS build\nWORKDIR /app\nCOPY package*.json ./\nRUN npm ci\nCOPY . .\nRUN npm run build\nFROM node:22-alpine\nWORKDIR /app\nENV NODE_ENV=production\nCOPY --from=build /app ./\nUSER node\nEXPOSE 3000\nCMD [\"npm\",\"start\",\"--\",\"-H\",\"0.0.0.0\",\"-p\",\"3000\"]\n",
                }.to_string(),
                vec!["Ensure Next.js binds 0.0.0.0:3000 in production.".to_string()],
            )
    } else if deps_text.contains("\"vite\"") && !scripts_text.contains("node ") {
        (
                "Vite Static",
                "dockerfile",
                80,
                format!(
                    "FROM node:22-alpine AS build\nWORKDIR /app\nCOPY package*.json ./\nRUN corepack enable && {pm} install\nCOPY . .\nRUN {pm} run build\nFROM nginx:1.27-alpine\nCOPY --from=build /app/dist /usr/share/nginx/html\nEXPOSE 80\n"
                ),
                vec!["Assumes Vite outputs static files to dist/.".to_string()],
            )
    } else {
        (
                "Node.js",
                "dockerfile",
                3000,
                format!(
                    "FROM node:22-alpine\nWORKDIR /app\nENV NODE_ENV=production\nCOPY package*.json ./\nRUN {pm} install --omit=dev || {pm} install\nCOPY . .\nUSER node\nEXPOSE 3000\nCMD [\"{pm}\",\"start\"]\n"
                ),
                vec!["Ensure your start script listens on 0.0.0.0 and port 3000 (or adjust PORT).".to_string()],
            )
    };

    Some(StackDetection {
        target_type: target_type.to_string(),
        framework: framework.to_string(),
        package_manager: Some(pm.to_string()),
        port,
        compose_file: None,
        generated_dockerfile: Some(generated_dockerfile),
        warnings,
    })
}

fn detect_python(dir: &Path) -> Option<StackDetection> {
    let req = fs::read_to_string(dir.join("requirements.txt")).ok();
    let pyproj = fs::read_to_string(dir.join("pyproject.toml")).ok();
    if req.is_none() && pyproj.is_none() {
        return None;
    }
    let combined = format!(
        "{}\n{}",
        req.unwrap_or_default().to_ascii_lowercase(),
        pyproj.unwrap_or_default().to_ascii_lowercase()
    );
    let (framework, cmd, port, warning) = if combined.contains("fastapi") {
        (
            "FastAPI",
            "[\"uvicorn\",\"main:app\",\"--host\",\"0.0.0.0\",\"--port\",\"8000\"]",
            8000,
            "Assumes ASGI entrypoint is main:app; adjust CMD if yours differs.",
        )
    } else if combined.contains("django") {
        (
            "Django",
            "[\"python\",\"manage.py\",\"runserver\",\"0.0.0.0:8000\"]",
            8000,
            "Switch CMD to gunicorn for heavy production traffic.",
        )
    } else if combined.contains("flask") {
        (
            "Flask",
            "[\"gunicorn\",\"-b\",\"0.0.0.0:5000\",\"app:app\"]",
            5000,
            "Assumes WSGI entrypoint app:app and gunicorn installed.",
        )
    } else {
        (
            "Python",
            "[\"python\",\"app.py\"]",
            8000,
            "Generic Python template — verify CMD entrypoint and port.",
        )
    };

    let df = format!(
        "FROM python:3.12-slim\nWORKDIR /app\nCOPY requirements.txt* pyproject.toml* ./\nRUN if [ -f requirements.txt ]; then pip install --no-cache-dir -r requirements.txt; fi\nCOPY . .\nRUN useradd -m app && chown -R app:app /app\nUSER app\nEXPOSE {port}\nCMD {cmd}\n"
    );
    Some(StackDetection {
        target_type: "dockerfile".to_string(),
        framework: framework.to_string(),
        package_manager: Some("pip".to_string()),
        port,
        compose_file: None,
        generated_dockerfile: Some(df),
        warnings: vec![warning.to_string()],
    })
}

fn detect_go(dir: &Path) -> Option<StackDetection> {
    if !dir.join("go.mod").exists() {
        return None;
    }
    let df = "FROM golang:1.23-alpine AS build\nWORKDIR /src\nCOPY go.mod go.sum* ./\nRUN go mod download\nCOPY . .\nRUN CGO_ENABLED=0 go build -o /out/app .\nFROM alpine:3.20\nRUN adduser -D app\nCOPY --from=build /out/app /app\nUSER app\nEXPOSE 8080\nCMD [\"/app\"]\n".to_string();
    Some(StackDetection {
        target_type: "dockerfile".to_string(),
        framework: "Go".to_string(),
        package_manager: Some("go".to_string()),
        port: 8080,
        compose_file: None,
        generated_dockerfile: Some(df),
        warnings: vec!["Assumes main package is at repo root and listens on :8080.".to_string()],
    })
}

/// Inspect a repository directory and recommend a deployment configuration.
pub fn detect_repo(dir: &Path) -> StackDetection {
    for candidate in [
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
    ] {
        if dir.join(candidate).exists() {
            return StackDetection {
                target_type: "compose".to_string(),
                framework: "Docker Compose".to_string(),
                package_manager: None,
                port: 0,
                compose_file: Some(candidate.to_string()),
                generated_dockerfile: None,
                warnings: Vec::new(),
            };
        }
    }

    if dir.join("Dockerfile").exists() {
        let port = fs::read_to_string(dir.join("Dockerfile"))
            .ok()
            .and_then(|s| parse_expose_port(&s))
            .unwrap_or(3000);
        return StackDetection {
            target_type: "dockerfile".to_string(),
            framework: "Dockerfile".to_string(),
            package_manager: None,
            port,
            compose_file: None,
            generated_dockerfile: None,
            warnings: Vec::new(),
        };
    }

    if let Some(d) = detect_node(dir) {
        return d;
    }
    if let Some(d) = detect_python(dir) {
        return d;
    }
    if let Some(d) = detect_go(dir) {
        return d;
    }

    if dir.join("index.html").exists() {
        return StackDetection {
            target_type: "static".to_string(),
            framework: "Static HTML".to_string(),
            package_manager: None,
            port: 80,
            compose_file: None,
            generated_dockerfile: None,
            warnings: Vec::new(),
        };
    }

    StackDetection {
        target_type: "static".to_string(),
        framework: "Unknown".to_string(),
        package_manager: None,
        port: 80,
        compose_file: None,
        generated_dockerfile: None,
        warnings: vec![
            "Could not auto-detect stack — add a Dockerfile or compose.yml.".to_string(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("carbon-detect-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_compose_and_dockerfile_without_overwriting() {
        let d = scratch("compose");
        fs::write(d.join("compose.yaml"), "services: {}\n").unwrap();
        fs::write(d.join("package.json"), r#"{"dependencies":{"next":"15"}}"#).unwrap();
        let res = detect_repo(&d);
        assert_eq!(res.target_type, "compose");
        assert_eq!(res.compose_file.as_deref(), Some("compose.yaml"));
        assert!(res.generated_dockerfile.is_none());
        let _ = fs::remove_dir_all(&d);

        let d2 = scratch("df");
        fs::write(d2.join("Dockerfile"), "FROM scratch\nEXPOSE 4040/tcp\n").unwrap();
        let res2 = detect_repo(&d2);
        assert_eq!(res2.framework, "Dockerfile");
        assert_eq!(res2.port, 4040);
        assert!(res2.generated_dockerfile.is_none());
        let _ = fs::remove_dir_all(&d2);
    }

    #[test]
    fn detects_node_variants() {
        let d = scratch("next");
        fs::write(
            d.join("package.json"),
            r#"{"dependencies":{"next":"15.0"}}"#,
        )
        .unwrap();
        fs::write(d.join("pnpm-lock.yaml"), "").unwrap();
        let res = detect_repo(&d);
        assert_eq!(res.framework, "Next.js");
        assert_eq!(res.package_manager.as_deref(), Some("pnpm"));
        assert_eq!(res.port, 3000);
        assert!(res.generated_dockerfile.unwrap().contains("USER node"));
        let _ = fs::remove_dir_all(&d);

        let d2 = scratch("vite");
        fs::write(
            d2.join("package.json"),
            r#"{"devDependencies":{"vite":"6.0"},"scripts":{"build":"vite build"}}"#,
        )
        .unwrap();
        let res2 = detect_repo(&d2);
        assert_eq!(res2.framework, "Vite Static");
        assert_eq!(res2.port, 80);
        let _ = fs::remove_dir_all(&d2);
    }

    #[test]
    fn detects_python_go_and_static() {
        let d = scratch("py");
        fs::write(d.join("requirements.txt"), "fastapi\nuvicorn\n").unwrap();
        let res = detect_repo(&d);
        assert_eq!(res.framework, "FastAPI");
        assert_eq!(res.port, 8000);
        let _ = fs::remove_dir_all(&d);

        let d2 = scratch("go");
        fs::write(d2.join("go.mod"), "module example.com/app\n").unwrap();
        let res2 = detect_repo(&d2);
        assert_eq!(res2.framework, "Go");
        assert_eq!(res2.port, 8080);
        let _ = fs::remove_dir_all(&d2);

        let d3 = scratch("static");
        fs::write(d3.join("index.html"), "<h1>hi</h1>").unwrap();
        let res3 = detect_repo(&d3);
        assert_eq!(res3.target_type, "static");
        assert_eq!(res3.framework, "Static HTML");
        let _ = fs::remove_dir_all(&d3);
    }
}
