## Summary

- What changed and why?
- Linked Issue (required for new features, new dependencies, UI surface changes, or multi-crate refactors): `#`

## Scope & Architecture Checks

- [ ] Does not introduce any Non-Goal listed in [`CONTRIBUTING.md`](../CONTRIBUTING.md)
- [ ] Respects 4-crate unidirectional boundaries (`core` <- `presenter` <- `gpui`, `host` independent) and `#![forbid(unsafe_code)]` in `qollect-gpui`
- [ ] Every modified/added non-test production Rust file stays `< 1,000` LOC (and `qollect-gpui` stays within HUD/view budgets)
- [ ] Preserves the intranet SMTP email relay (`qollect-core::email` + `lettre`)
- [ ] Added or updated regression tests for bug fixes or state-machine changes

## Verification

- [ ] `cargo test -p <crate> --lib` (list crates run)
- [ ] `cargo check -p qollect-gpui --bin qollect-gpui` (if touching `qollect-gpui`)
- [ ] `RUSTFLAGS="-D warnings" cargo check -p qollect-host -p qollect-gpui --target x86_64-pc-windows-gnu` (if touching `qollect-host` or Windows `cfg` paths)
- [ ] `cd collector && go vet ./... && go test -race ./...` (if touching `collector/`)

## UI Screenshots (if applicable)

Attach screenshots covering Light/Dark themes and `Mini (320×450)` / `Normal (480×560)` layouts when modifying the UI.
