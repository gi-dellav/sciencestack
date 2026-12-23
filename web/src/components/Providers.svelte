<script lang="ts">
  import { deleteRequest, getJson, postJson, toMessage } from "../lib/api";
  import type { ProvidersView } from "../lib/types";

  let dialog = $state<HTMLDialogElement | null>(null);
  let view = $state<ProvidersView | null>(null);
  let error = $state<string | null>(null);
  let provider = $state("");
  let model = $state("");
  let saving = $state(false);
  let busyKey = $state<string | null>(null);
  /** Keys being typed, per provider; never sent back by the daemon. */
  let drafts = $state<Record<string, string>>({});

  async function open() {
    error = null;
    drafts = {};
    dialog?.showModal();
    await reload();
  }

  function close() {
    dialog?.close();
  }

  function apply(next: ProvidersView) {
    view = next;
    provider = next.active;
    model = next.model;
  }

  async function reload() {
    try {
      apply(await getJson<ProvidersView>("/api/providers"));
      error = null;
    } catch (problem) {
      error = toMessage(problem);
    }
  }

  async function saveActive(event: SubmitEvent) {
    event.preventDefault();
    if (saving) return;
    saving = true;
    try {
      apply(await postJson<ProvidersView>("/api/providers/active", { provider, model }));
      error = null;
    } catch (problem) {
      error = toMessage(problem);
    }
    saving = false;
  }

  async function saveKey(name: string) {
    busyKey = name;
    try {
      apply(await postJson<ProvidersView>(`/api/providers/${encodeURIComponent(name)}/key`, {
        key: drafts[name] ?? "",
      }));
      drafts[name] = "";
      error = null;
    } catch (problem) {
      error = toMessage(problem);
    }
    busyKey = null;
  }

  async function clearKey(name: string) {
    busyKey = name;
    try {
      await deleteRequest(`/api/providers/${encodeURIComponent(name)}/key`);
      await reload();
    } catch (problem) {
      error = toMessage(problem);
    }
    busyKey = null;
  }
</script>

<button type="button" class="btn-ghost" onclick={open}>Providers…</button>

<dialog bind:this={dialog} class="dialog dialog-wide" aria-labelledby="providers-heading">
  <h2 id="providers-heading" class="h2">Providers</h2>
  <p class="hint mt-1">
    Keys stay in the daemon's own state directory and reach zerostack as an environment variable —
    never in <code class="code">ps</code> output, never in a shared config file.
    {#if view !== null && view.config_file !== null}
      Custom providers come from <code class="code">{view.config_file}</code>.
    {/if}
  </p>

  {#if error !== null}
    <p class="alert mt-4" role="alert">{error}</p>
  {/if}

  {#if view === null}
    <div class="skeleton mt-4 h-28 w-full"></div>
  {:else}
    <form class="form mt-4" onsubmit={saveActive}>
      <div class="field">
        <label class="label" for="active-provider">Provider</label>
        <select id="active-provider" class="select" bind:value={provider}>
          <option value="">zerostack's config</option>
          {#each view.providers as item (item.name)}
            <option value={item.name}>{item.name}</option>
          {/each}
        </select>
      </div>
      <div class="field">
        <label class="label" for="active-model">Model</label>
        <input
          id="active-model"
          class="input"
          bind:value={model}
          placeholder="the provider's default"
          autocomplete="off"
          spellcheck="false"
        />
      </div>
      <div class="toolbar">
        <button type="submit" class="btn-primary" aria-busy={saving} disabled={saving}>
          Use for turns
        </button>
        <button type="button" class="btn-ghost" onclick={close}>Close</button>
      </div>
    </form>

    <ul class="provider-list mt-6">
      {#each view.providers as item (item.name)}
        <li class="provider-row">
          <div class="flex flex-wrap items-baseline gap-2">
            <span class="font-mono text-sm text-neutral-900">{item.name}</span>
            {#if item.custom}
              <span class="badge" data-tone="idle">custom</span>
            {/if}
            {#if item.has_key}
              <span class="badge">key set</span>
            {:else if item.needs_key}
              <span class="badge" data-tone="idle">no key</span>
            {/if}
            <span class="hint">
              {item.env_var === null ? "no env var" : item.env_var}
              {#if item.base_url !== null}· {item.base_url}{/if}
            </span>
          </div>

          {#if item.needs_key || item.stored_key}
            <form
              class="toolbar compact mt-2"
              onsubmit={(event) => {
                event.preventDefault();
                void saveKey(item.name);
              }}
            >
              <label class="sr-only" for={`key-${item.name}`}>API key for {item.name}</label>
              <input
                id={`key-${item.name}`}
                class="input flex-1"
                type="password"
                autocomplete="off"
                spellcheck="false"
                placeholder={item.stored_key ? "a key is stored — type to replace it" : "paste a key"}
                bind:value={drafts[item.name]}
              />
              <button
                type="submit"
                class="btn-secondary"
                aria-busy={busyKey === item.name}
                disabled={busyKey !== null || (drafts[item.name] ?? "").trim() === ""}
              >
                Save
              </button>
              {#if item.stored_key}
                <button
                  type="button"
                  class="btn-danger"
                  aria-label={`Clear the stored API key for ${item.name}`}
                  disabled={busyKey !== null}
                  onclick={() => clearKey(item.name)}
                >
                  Clear
                </button>
              {/if}
            </form>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</dialog>
