## Summary

<!-- What does this PR do, and why? Link the roadmap item it serves. -->

## Roadmap / issue

<!-- e.g. Closes #12, or "Phase 2 — exec sandboxing". Features outside the golden path or safety model need an explicit justification. -->

## Type of change

- [ ] Bug fix
- [ ] Safety / security hardening
- [ ] Golden-path improvement
- [ ] Docs
- [ ] CI / build
- [ ] Refactor (no behavior change)
- [ ] New feature (explain why it belongs in scope)

## Checklist

- [ ] `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` pass in `carbon-server/`
- [ ] `npm test` and `npm run build` pass in `carbon-ui/` (if the UI changed)
- [ ] `python3 scripts/golden_path.py` passes
- [ ] Mutating actions are written to the activity log
- [ ] New MCP tools declare a scope, are in the right toolsets, and use approval gates where destructive
- [ ] No secrets, tokens or local config committed
- [ ] Verified on a real host where relevant (note OS/arch)
