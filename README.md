# sciencestack

A local daemon and web UI that drives [`zerostack`](https://github.com/gi-dellav/zerostack)
through the [`zerostack-client-sdk`](https://crates.io/crates/zerostack-client-sdk), so a
scientist can point an agent at a data directory and get back figures and tables that can be
re-run.

```
cd web && bun install && bun run build   # once, and after any UI change
cargo run -- --project ~/my-analysis
# open http://127.0.0.1:7717/
```

## Requirements

- `zerostack` >= 1.8.0
- `python3` for artifact generation

## Development

```
cd web && bun run check && bun test    # UI: types and unit tests
cd web && bun run build                # UI: writes web/dist
cargo test
cargo clippy --all-targets
```

The UI is a Bun + TypeScript + Svelte project in `web/` (Vite, Tailwind CSS 4). `build.rs` embeds
everything `bun run build` writes to `web/dist` into the binary with `include_bytes!`, and the
server serves it from `/` — so `cargo test` and `cargo build` need a built bundle; they fail with
the `bun run build` command to run when it is missing. `bun run dev` proxies `/api` to a daemon on
port 7717 for iterating on the UI alone.

`web/DESIGN.md` is the design system the UI follows. It is imported from
[svelte-clean-template](https://github.com/gi-dellav/svelte-clean-template); see
`web/src/app.css` for what ships.
