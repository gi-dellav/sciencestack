<script lang="ts">
  import { onMount } from "svelte";
  import type { ProjectView, SessionView } from "../lib/types";
  import { formatAge, shortRoot } from "../lib/view";

  interface Props {
    projects: ProjectView[];
    current: string;
    home: string | null;
    sessions: SessionView[];
    busy: boolean;
    running: boolean;
    onselect: (id: string) => void;
    onadd: (path: string) => Promise<string | null>;
    onforget: (id: string) => Promise<string | null>;
    onselectsession: (id: string) => void;
    onnew: () => void;
  }

  let {
    projects,
    current,
    home,
    sessions,
    busy,
    running,
    onselect,
    onadd,
    onforget,
    onselectsession,
    onnew,
  }: Props = $props();

  let adding = $state(false);
  let path = $state("");
  let addError = $state<string | null>(null);
  let forgetError = $state<string | null>(null);
  let pending = $state(false);
  let forgetting = $state<string | null>(null);
  /** Refreshed once a minute so the session ages stay honest. */
  let now = $state(Date.now() / 1000);

  onMount(() => {
    const timer = setInterval(() => (now = Date.now() / 1000), 60_000);
    return () => clearInterval(timer);
  });

  function openAdd() {
    adding = !adding;
    addError = null;
    forgetError = null;
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    if (pending || path.trim() === "") return;
    pending = true;
    addError = await onadd(path.trim());
    pending = false;
    if (addError === null) {
      path = "";
      adding = false;
    }
  }

  async function forget(id: string) {
    forgetting = id;
    forgetError = await onforget(id);
    forgetting = null;
  }
</script>

<aside class="sidebar">
  <div class="flex items-baseline gap-2 px-2">
    <h1 class="h2">sciencestack</h1>
    <span class="eyebrow">{running ? "running" : "idle"}</span>
  </div>

  <nav class="sidebar-scroll" aria-label="Projects and sessions">
    <section>
      <div class="sidebar-heading">
        <h2 class="eyebrow">Projects</h2>
        <button
          type="button"
          class="sidebar-action"
          aria-label="Add a project directory"
          aria-expanded={adding}
          onclick={openAdd}
        >
          {adding ? "Cancel" : "Add"}
        </button>
      </div>

      {#if adding}
        <form class="form px-2 pb-2" onsubmit={add}>
          <label class="sr-only" for="project-path">Project directory</label>
          <input
            id="project-path"
            class="input"
            bind:value={path}
            placeholder="~/data/run7"
            autocomplete="off"
            spellcheck="false"
            aria-invalid={addError !== null}
            aria-describedby={addError === null ? undefined : "project-path-error"}
          />
          {#if addError !== null}
            <p class="form-error" id="project-path-error" role="alert">{addError}</p>
          {/if}
          <button type="submit" class="btn-primary compact" aria-busy={pending} disabled={pending}>
            Add project
          </button>
        </form>
      {/if}

      <ul class="sidebar-list">
        {#each projects as project (project.id)}
          <li class="sidebar-row">
            <button
              type="button"
              class="sidebar-item"
              aria-current={project.id === current ? "true" : undefined}
              title={project.root}
              disabled={busy}
              onclick={() => onselect(project.id)}
            >
              <span class="truncate">{shortRoot(project.root, home ?? undefined)}</span>
              {#if project.running}
                <span class="badge" data-tone="idle">running</span>
              {/if}
            </button>
            {#if project.id !== current}
              <button
                type="button"
                class="sidebar-action"
                aria-label={`Forget ${project.root}`}
                aria-busy={forgetting === project.id}
                disabled={forgetting !== null}
                onclick={() => forget(project.id)}
              >
                Forget
              </button>
            {/if}
          </li>
        {/each}
      </ul>

      {#if forgetError !== null}
        <p class="form-error px-2" role="alert">{forgetError}</p>
      {/if}
    </section>

    <section>
      <div class="sidebar-heading">
        <h2 class="eyebrow">Sessions</h2>
        <button type="button" class="sidebar-action" disabled={running} onclick={onnew}>
          New
        </button>
      </div>

      {#if sessions.length === 0}
        <p class="hint px-2">No sessions yet. The first message opens one.</p>
      {:else}
        <ul class="sidebar-list">
          {#each sessions as session (session.id)}
            <li class="sidebar-row">
              <button
                type="button"
                class="sidebar-item"
                aria-current={session.active ? "true" : undefined}
                disabled={running}
                onclick={() => onselectsession(session.id)}
              >
                <span class="truncate">{session.title === "" ? "untitled session" : session.title}</span>
                <span class="hint shrink-0 tabular-nums">{formatAge(session.updated, now)}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  </nav>
</aside>
