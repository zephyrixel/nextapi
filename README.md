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

## Documentation

- [Current refactoring plan](docs/15-refactor2-plan.md) · [Technical design](docs/04-technical-design.md) · [Known issues](docs/12-known-issues.md)
- [Integration guide](docs/07-integrations.md) · [Client compatibility](docs/08-client-adaptation.md) · [Deployment](deploy/README.md)
- [Frontend design](docs/10-frontend-design.md) · [Sub2API research](docs/01-research.md) · [Feature matrix](docs/03-feature-matrix.md)
- [Compatibility and migration references](docs/05-implementation/README.md) · [Accounting baseline](docs/14-refactor/accounting.md)
