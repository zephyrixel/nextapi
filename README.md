# NextAPI

A complete, elegant rebuild of the Sub2API AI API gateway: Rust modular monolith backend, Bun + React frontend.

The console uses the control API for sign-in, account management, pricing, billing and operations. Start with the [integration guide](docs/07-integrations.md). Build the console with `bun run build` in [web/](web/), then run `cargo build --locked -p nextapi --features embed-web` in the workspace root to include the assets in the server. Open `/home` to sign in or check API key usage.

## Check the workspace

Use a current Rust toolchain with rustfmt and Clippy, Bun and a Node release supported by Vite.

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
- [06 · 三方差异与补齐计划](docs/06-gap-plan.md) — Sub2API、CLIProxyAPI、NextAPI 对照及 236 项验收分组
- [07 · 集成配置与本地核验](docs/07-integrations.md) — 真实模型推理、OAuth、外部登录、支付渠道与隔离测试
