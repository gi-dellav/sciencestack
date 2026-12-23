import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";

// The bundle is embedded into the Rust binary (`build.rs` → `include_bytes!`),
// so it is always served from the daemon root. `bun run dev` proxies the API to
// a daemon started with `cargo run`.
export default defineConfig({
  plugins: [svelte(), tailwindcss()],
  build: { outDir: "dist", emptyOutDir: true },
  server: {
    proxy: { "/api": "http://127.0.0.1:7717" },
  },
});
