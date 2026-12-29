# NextAPI

A complete, elegant rebuild of the Sub2API AI API gateway: Rust modular monolith backend, Bun + React frontend.

Framework and type scaffold. The Rust workspace lives in [crates/](crates/) and the React application in [web/](web/). Business functions and page components are placeholders.

## Check the scaffold

Use Rust 1.101, Bun 1.5 and Node 24 for the Vite toolchain.

```sh
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cd web
bun install --frozen-lockfile
bun run generate --check
bun run typecheck
bun run build
```

Run the shared control tests with `bun run test:ui` in `web/`. Install Chromium once with `bunx playwright install chromium` if needed. Playwright serves the test page on loopback and closes the server after the suite.

After editing the control API, run `bun run generate` in `web/` to regenerate the TypeScript schema and endpoint map. The generator uses `cargo run --locked -p nextapi -- export-contract` and needs no database or service configuration.

## Design and implementation plans

- [01 · Research](docs/01-research.md) — Sub2API v0.2.33 investigation
- [02 · Rebuild plan](docs/02-rebuild-plan.md) — scope, architecture, migration, milestones
- [03 · Feature matrix](docs/03-feature-matrix.md) — 304 keep/simplify/drop decisions
- [04 · Technical design](docs/04-technical-design.md) — crates, gateway lifecycle, ledger, protocol compatibility, frontend
- [05 · Implementation plans](docs/05-implementation/README.md) — crate contracts, frontend modules and verification
