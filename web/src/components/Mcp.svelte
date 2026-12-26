<script lang="ts">
  import { getJson, postJson, toMessage } from "../lib/api";
  import type { McpServerView, McpView } from "../lib/types";

  let dialog = $state<HTMLDialogElement | null>(null);
  let help = $state<HTMLDialogElement | null>(null);
  let view = $state<McpView | null>(null);
  let error = $state<string | null>(null);
  /** What is being typed, per server; secrets start empty and are never sent back. */
  let drafts = $state<Record<string, { target: string; env: Record<string, string> }>>({});
  let busy = $state<string | null>(null);

  async function open() {
    error = null;
    dialog?.showModal();
    await reload();
  }

  function close() {
    dialog?.close();
  }

  function apply(next: McpView) {
    view = next;
    const fresh: Record<string, { target: string; env: Record<string, string> }> = {};
    for (const server of next.servers) {
      const env: Record<string, string> = {};
      for (const variable of server.vars) {
        env[variable.key] = variable.secret ? "" : variable.value;
      }
      fresh[server.name] = { target: server.target, env };
    }
    drafts = fresh;
  }

  async function reload() {
    try {
      apply(await getJson<McpView>("/api/mcp"));
      error = null;
    } catch (problem) {
      error = toMessage(problem);
    }
  }

  /** Save one server: the toggle alone, or the toggle plus the fields. */
  async function save(server: McpServerView, enabled: boolean, fields: boolean) {
    if (busy !== null) return;
    busy = server.name;
    try {
      const draft = drafts[server.name] ?? { target: "", env: {} };
      const body: Record<string, unknown> = { enabled };
      if (fields) {
        if (server.kind === "stdio") body["command"] = draft.target;
        else body["url"] = draft.target;
        const env: Record<string, string> = {};
        for (const variable of server.vars) {
          const value = (draft.env[variable.key] ?? "").trim();
          // an untouched secret keeps what the daemon stored
          if (variable.secret && value === "") continue;
          env[variable.key] = value;
        }
        body["env"] = env;
      }
      apply(await postJson<McpView>(`/api/mcp/${encodeURIComponent(server.name)}`, body));
      error = null;
    } catch (problem) {
      error = toMessage(problem);
    }
    busy = null;
  }

  async function clearVar(server: McpServerView, key: string) {
    if (busy !== null) return;
    busy = server.name;
    try {
      apply(
        await postJson<McpView>(`/api/mcp/${encodeURIComponent(server.name)}`, {
          enabled: server.enabled,
          env: { [key]: null },
        }),
      );
      error = null;
    } catch (problem) {
      error = toMessage(problem);
    }
    busy = null;
  }
</script>

<button type="button" class="btn-ghost" onclick={open}>MCP…</button>

<dialog bind:this={dialog} class="dialog dialog-wide" aria-labelledby="mcp-heading">
  <div class="flex items-center gap-2">
    <h2 id="mcp-heading" class="h2">MCP servers</h2>
    <button
      type="button"
      class="icon-btn font-mono text-[13px]"
      aria-label="Setup help for the servers that need an account, a login or a runtime"
      title="Setup help"
      disabled={view === null}
      onclick={() => help?.showModal()}
    >
      ?
    </button>
  </div>
  <p class="hint mt-1">
    An enabled server's tools reach every turn as
    <code class="code">mcp__&lt;server&gt;__&lt;tool&gt;</code>. Keys stay in the daemon's state
    directory; hosted servers that ask for a login are written to zerostack's config instead.
    {#if view !== null && view.config_file !== null}
      <code class="code">{view.config_file}</code>
    {/if}
  </p>

  {#if error !== null}
    <p class="alert mt-4" role="alert">{error}</p>
  {/if}

  {#if view === null}
    <div class="skeleton mt-4 h-28 w-full"></div>
  {:else}
    <ul class="provider-list mt-4">
      {#each view.servers as server (server.name)}
        <li class="provider-row">
          <div class="flex flex-wrap items-baseline gap-2">
            <span class="text-[13px] font-medium text-fg">{server.title}</span>
            {#if server.enabled}
              <span class="badge">enabled</span>
            {:else}
              <span class="badge" data-tone="idle">off</span>
            {/if}
            {#if !server.installed}
              <span class="badge" data-tone="danger">not on PATH</span>
            {/if}
            {#if server.oauth}
              {#if server.logged_in}
                <span class="badge">logged in</span>
              {:else}
                <span class="badge" data-tone="idle">needs login</span>
              {/if}
            {/if}
            <span class="flex-1"></span>
            <button
              type="button"
              class={server.enabled ? "btn-ghost" : "btn-secondary"}
              aria-busy={busy === server.name}
              disabled={busy !== null}
              onclick={() => save(server, !server.enabled, false)}
            >
              {server.enabled ? "Disable" : "Enable"}
            </button>
          </div>

          <p class="hint mt-1">{server.summary}</p>

          <details class="mt-1">
            <summary class="tool-summary">Configure</summary>

            <form
              class="form mt-2"
              onsubmit={(event) => {
                event.preventDefault();
                void save(server, server.enabled, true);
              }}
            >
              <div class="field">
                <label class="label" for={`target-${server.name}`}>
                  {server.kind === "stdio" ? "Command" : "URL"}
                </label>
                <input
                  id={`target-${server.name}`}
                  class="input font-mono"
                  bind:value={drafts[server.name]!.target}
                  placeholder={server.default_target}
                  autocomplete="off"
                  spellcheck="false"
                />
              </div>

              {#each server.vars as variable (variable.key)}
                <div class="field">
                  <label class="label" for={`${server.name}-${variable.key}`}>
                    {variable.key}
                  </label>
                  <div class="toolbar compact">
                    <input
                      id={`${server.name}-${variable.key}`}
                      class="input flex-1"
                      type={variable.secret ? "password" : "text"}
                      bind:value={drafts[server.name]!.env[variable.key]}
                      placeholder={variable.secret && variable.set
                        ? "stored — type to replace it"
                        : variable.hint}
                      autocomplete="off"
                      spellcheck="false"
                    />
                    {#if variable.secret && variable.set}
                      <button
                        type="button"
                        class="btn-danger"
                        aria-label={`Clear the stored ${variable.key} for ${server.title}`}
                        disabled={busy !== null}
                        onclick={() => clearVar(server, variable.key)}
                      >
                        Clear
                      </button>
                    {/if}
                  </div>
                  <span class="hint">{variable.hint}</span>
                </div>
              {/each}

              {#if server.install !== null}
                <p class="hint">
                  Install once: <code class="code">{server.install}</code>
                </p>
              {/if}
              {#if server.oauth}
                <p class="hint">
                  Needs a one-time login: run <code class="code">zerostack</code> in the project
                  and type <code class="code">/mcp login {server.name}</code>.
                </p>
              {/if}

              <div class="toolbar">
                <button type="submit" class="btn-secondary" disabled={busy !== null}>Save</button>
                <a class="link-inline text-[13px]" href={server.docs} target="_blank" rel="noreferrer">
                  Docs
                </a>
              </div>
            </form>
          </details>
        </li>
      {/each}
    </ul>
  {/if}

  <div class="toolbar mt-4">
    <button type="button" class="btn-ghost" onclick={close}>Close</button>
  </div>
</dialog>

<dialog bind:this={help} class="dialog dialog-wide" aria-labelledby="mcp-help-heading">
  <h2 id="mcp-help-heading" class="h2">Servers that need more setup</h2>
  <p class="hint mt-1">
    These ask for an account or a login, or something set up outside this dialog. The
    <code class="code">zerostack</code> commands run in the project directory.
  </p>

  <ul class="provider-list mt-4">
    {#each (view?.servers ?? []).filter((server) => server.setup !== null) as server (server.name)}
      <li class="provider-row">
        <span class="text-[13px] font-medium text-fg">{server.title}</span>
        <p class="mt-1 text-[13px] leading-6 text-fg-soft">{server.setup}</p>
      </li>
    {/each}
  </ul>

  <p class="hint mt-4">
    arXiv needs no account: it starts through <code class="code">uvx</code>, which fetches the
    server on first use.
  </p>

  <div class="toolbar mt-4">
    <button type="button" class="btn-ghost" onclick={() => help?.close()}>Close</button>
  </div>
</dialog>
