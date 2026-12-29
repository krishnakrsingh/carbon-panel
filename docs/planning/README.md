# Planning & Architecture Tracking

This directory tracks architectural decisions, the frozen API/MCP contract, and the structural debt ratchet.

| File | Purpose |
|---|---|
| [TRACKER.md](TRACKER.md) | Live status board and latest verified metrics |
| [DECISIONS.md](DECISIONS.md) | Architecture Decision Records (ADR-001 … ADR-010) |
| [HANDOFF.md](HANDOFF.md) | Append-only session log |
| [baseline/CONTRACT.md](baseline/CONTRACT.md) | **Generated** frozen contract (234 REST routes, 104 MCP tools, 13 resources) — CI fails on drift |
| [baseline/STRUCTURE.md](baseline/STRUCTURE.md) | **Generated** per-file LOC, test count, and static count report |
| [baseline/boundaries.json](baseline/boundaries.json) | Ratchet baseline enforced by `scripts/check_boundaries.py` |

Regenerate inventories after intentional structural or API changes:

```bash
python scripts/route_inventory.py
python scripts/route_inventory.py --check-contract
python scripts/check_boundaries.py
```

*(The superseded `baseline/INVENTORY.md` was removed once `CONTRACT.md` and `STRUCTURE.md` replaced it.)*
