# Carbon Panel vs. Real-World Panels

*Updated December 2026 (Carbon Panel v4).*

| Capability | **Carbon Panel (v4)** | **aaPanel** | **1Panel** | **Coolify / Dokploy** |
| :--- | :--- | :--- | :--- | :--- |
| **Footprint** | **Single ~5–6 MB static Rust binary** | Heavy Python + plugins | Go + Docker (~1–2 GB) | Laravel/Swarm + DBs (~2 GB min) |
| **License / Cost** | **MIT, 100% free, zero upsells** | Freemium + Pro plugins | OSS + Pro/Ent tiers | Apache-2.0 / partial Pro |
| **AI / MCP** | **104 tools, 12 resources, OAuth 2.1 + PKCE, 10s pairing, SSE approvals, kill-switch, jobs, undo, runbook** | None | AI gateway / hosted agents | Scoped API/MCP tokens |
| **Databases** | **16 engines + 5 Admin UIs + user/grant CRUD, password rotation, `.sql.gz`, SQL console, tuning, query kill** | MySQL/PG/Redis + phpMyAdmin | GUI CRUD + Admin UIs | Engines + S3 dumps |
| **WAF & Security** | **Free native Nginx WAF, Fail2ban + persistent bans, tamper watch (`chattr +i`), audit score, SSH hardening** | Pro WAF / Tamper | Pro WAF / Tamper | Proxy-level only |
| **Monitoring** | **Uptime probes + `/status` + site log analytics + 7d telemetry** | Basic / Pro stats | Pro website monitoring | Basic logs/metrics |
| **Deploys** | **Stack auto-detect, `Dockerfile.carbon`, health probe, auto-publish, `:prev` rollback** | Basic Git deploy | Via apps/sites | Buildpacks + PR previews |
| **Networking & Edge** | **Direct HTTPS (Nginx + ACME) + optional Cloudflare Tunnel integration** | Public VPS focus | Public VPS focus | Public VPS focus |
| **Backups** | **Local + `scp` + `db:` `.sql.gz` + `rclone` (R2/S3/MinIO/B2/WebDAV/SFTP) + AES-256 + migration bundle** | Cloud plugins | 11 cloud targets | S3 DB/volume backups |
| **App Catalog** | **44 typed-manifest templates** | 100+ plugins | 187+ apps | 360+ services |
| **Classic PHP/WordPress** | Docker WordPress stack only | **Best-in-class native LNMP** | Strong | Container-only |

## Honest Remaining Gaps
- **Catalog breadth:** 44 templates vs 187+ (1Panel) / 360+ (Coolify).
- **Native multi-version PHP host runtime** (Docker-first by design).
- **PR preview deployments** (`AUTO-05`).
- **Field validation:** Real Debian/Ubuntu VPS + ARM64 board burn-in and `vitest` UI tests.
