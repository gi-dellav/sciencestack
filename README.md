# sciencestack

A local daemon and web UI that drives [`zerostack`](https://github.com/gi-dellav/zerostack)
through the [`zerostack-client-sdk`](https://crates.io/crates/zerostack-client-sdk), so a
scientist can point an agent at a data directory and get back figures and tables that can be
re-run.

## Install

Prebuilt binaries for Linux (x86_64, aarch64 — static musl), macOS (Intel, Apple silicon) and
Windows (x86_64) are attached to every release, from a `v*` tag.

```sh
curl -fsSL https://raw.githubusercontent.com/gi-dellav/sciencestack/main/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/gi-dellav/sciencestack/main/install.ps1 | iex
```

Both scripts put `sciencestack` in `/usr/local/bin` (falling back to `~/.local/bin`) or, on
Windows, in `%LOCALAPPDATA%\sciencestack\bin`. Set `SCIENCESTACK_VERSION` to pin a tag (for example
`v0.2.0`), `SCIENCESTACK_INSTALL_DIR` to choose the destination directory.

Or grab an archive from
[the releases page](https://github.com/gi-dellav/sciencestack/releases) — each one is
`sciencestack-<target>.tar.gz` (`.zip` on Windows) with a `.sha256` next to it — and put the
binary on your `PATH`.

From source:

```sh
cd web && bun install && bun run build   # once, and after any UI change
cargo build --release                   # target/release/sciencestack
```

Then point it at a project:

```
sciencestack --project ~/my-analysis
# open http://127.0.0.1:7717/
```

## Requirements

- `zerostack` >= 1.8.0
- `python3` for artifact generation (`python` by default on Windows; override with `--python`)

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

Pushing a `v*` tag (for example `git tag v0.2.0 && git push origin v0.2.0`) runs
`.github/workflows/release.yml`, which creates the GitHub Release and builds every platform's
binary on GitHub runners. `install.sh` and `install.ps1` resolve the assets by those target names,
so keep the names in the workflow and the scripts in sync.

`web/DESIGN.md` is the design system the UI follows. It is imported from
[svelte-clean-template](https://github.com/gi-dellav/svelte-clean-template); see
`web/src/app.css` for what ships.
