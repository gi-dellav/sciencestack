<script lang="ts">
  import { onMount } from "svelte";
  import Chat from "./components/Chat.svelte";
  import Editor from "./components/Editor.svelte";
  import Explorer from "./components/Explorer.svelte";
  import Mcp from "./components/Mcp.svelte";
  import Providers from "./components/Providers.svelte";
  import Shelf from "./components/Shelf.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import { deleteRequest, getJson, postJson, toMessage } from "./lib/api";
  import { opposite, type Theme } from "./lib/theme";
  import {
    ACCESS_LABELS,
    type Access,
    type Artifact,
    type StateView,
    type TranscriptView,
    type Turn,
  } from "./lib/types";
  import { clampSplit, nudgeSplit, shortRoot } from "./lib/view";

  let daemon = $state<StateView | null>(null);
  let transcript = $state<TranscriptView | null>(null);
  let artifacts = $state<Artifact[] | null>(null);
  /** The project's run history, newest first. */
  let turns = $state<Turn[] | null>(null);
  let shelfError = $state<string | null>(null);
  /** A failed action; cleared by the next one. */
  let notice = $state<string | null>(null);
  /** The last poll failure; cleared as soon as the daemon answers again. */
  let offline = $state<string | null>(null);
  let switching = $state(false);

  /** Already resolved by the inline script in `index.html`, so no flash. */
  let theme = $state<Theme>(
    document.documentElement.dataset["theme"] === "dark" ? "dark" : "light",
  );
  /** The conversation's share of the workbench width. */
  let split = $state(loadSplit());
  let chatCollapsed = $state(false);
  let shelfCollapsed = $state(false);
  /** Which of the two right-hand panes is showing. */
  let right = $state<"shelf" | "editor">("shelf");
  let dragging = $state(false);
  let grid = $state<HTMLDivElement | null>(null);

  // The last turn and project we rendered, so a poll only refetches what moved.
  let seenTurn = -1;
  let seenProject = "";
  let timer: ReturnType<typeof setTimeout> | undefined;

  const home = $derived(daemon?.home ?? null);
  const root = $derived.by(() => {
    const current = daemon?.projects.find((project) => project.id === daemon?.current);
    return current === undefined ? "" : shortRoot(current.root, home ?? undefined);
  });

  onMount(() => {
    void poll();
    return () => clearTimeout(timer);
  });

  async function poll() {
    try {
      const next = await getJson<StateView>("/api/state");
      offline = null;
      const moved = next.current !== seenProject;
      const finished = next.turn !== seenTurn;
      daemon = next;
      document.title = next.running ? "● sciencestack" : "sciencestack";
      if (moved || finished || transcript === null || artifacts === null) {
        seenProject = next.current;
        seenTurn = next.turn;
        await refresh();
      }
    } catch (problem) {
      offline = toMessage(problem);
    }
    timer = setTimeout(() => void poll(), daemon?.running === true ? 400 : 1500);
  }

  /** Refetch what the current project has produced. */
  async function refresh() {
    try {
      const [nextTranscript, nextArtifacts, nextTurns] = await Promise.all([
        getJson<TranscriptView>("/api/transcript"),
        getJson<Artifact[]>("/api/artifacts"),
        getJson<Turn[]>("/api/turns"),
      ]);
      transcript = nextTranscript;
      artifacts = nextArtifacts;
      turns = nextTurns;
      shelfError = null;
    } catch (problem) {
      shelfError = toMessage(problem);
    }
  }

  /** Forget what we rendered and pick the daemon's answer up immediately. */
  async function realign() {
    transcript = null;
    artifacts = null;
    turns = null;
    seenProject = "";
    seenTurn = -1;
    clearTimeout(timer);
    await poll();
  }

  async function send(text: string) {
    notice = null;
    try {
      await postJson("/api/prompt", { prompt: text });
      if (daemon !== null) daemon = { ...daemon, running: true, stream: "", stderr: "", error: null };
      clearTimeout(timer);
      await poll();
    } catch (problem) {
      notice = toMessage(problem);
    }
  }

  async function setAccess(access: Access) {
    notice = null;
    try {
      await postJson("/api/access", { access });
      if (daemon !== null) daemon = { ...daemon, access };
    } catch (problem) {
      notice = toMessage(problem);
    }
  }

  async function newSession() {
    notice = null;
    try {
      await postJson("/api/new");
      await realign();
    } catch (problem) {
      notice = toMessage(problem);
    }
  }

  async function selectSession(id: string) {
    if (id === daemon?.session) return;
    notice = null;
    try {
      await postJson(`/api/sessions/${encodeURIComponent(id)}/select`);
      await realign();
    } catch (problem) {
      notice = toMessage(problem);
    }
  }

  async function select(id: string) {
    if (id === daemon?.current) return;
    switching = true;
    notice = null;
    try {
      await postJson(`/api/projects/${encodeURIComponent(id)}/select`);
      await realign();
    } catch (problem) {
      notice = toMessage(problem);
    }
    switching = false;
  }

  /** Returns the error to show in the sidebar, or `null` when it worked. */
  async function add(path: string): Promise<string | null> {
    try {
      await postJson("/api/projects", { path });
      await realign();
      return null;
    } catch (problem) {
      return toMessage(problem);
    }
  }

  async function forget(id: string): Promise<string | null> {
    try {
      await deleteRequest(`/api/projects/${encodeURIComponent(id)}`);
      clearTimeout(timer);
      await poll();
      return null;
    } catch (problem) {
      return toMessage(problem);
    }
  }

  /** A stored split, or the default when there is nothing usable to read. */
  function loadSplit(): number {
    try {
      return clampSplit(Number(localStorage.getItem("sciencestack.split") ?? 0.55));
    } catch {
      return 0.55;
    }
  }

  function store(key: string, value: string) {
    try {
      localStorage.setItem(key, value);
    } catch {
      /* private mode: the preference just does not outlive the tab. */
    }
  }

  function toggleTheme() {
    theme = opposite(theme);
    document.documentElement.dataset["theme"] = theme;
    store("sciencestack.theme", theme);
  }

  /** One pane at a time: collapsing one reopens the other. */
  function collapse(which: "chat" | "shelf") {
    chatCollapsed = which === "chat";
    shelfCollapsed = which === "shelf";
  }

  function splitFrom(event: PointerEvent) {
    if (grid === null) return;
    const box = grid.getBoundingClientRect();
    if (box.width === 0) return;
    split = clampSplit((event.clientX - box.left) / box.width);
  }

  function dragStart(event: PointerEvent) {
    dragging = true;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function dragMove(event: PointerEvent) {
    if (dragging) splitFrom(event);
  }

  function dragEnd(event: PointerEvent) {
    if (!dragging) return;
    dragging = false;
    (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
    store("sciencestack.split", String(split));
  }

  function splitKey(event: KeyboardEvent) {
    const step = event.shiftKey ? 0.1 : 0.02;
    if (event.key === "ArrowLeft") split = nudgeSplit(split, -step);
    else if (event.key === "ArrowRight") split = nudgeSplit(split, step);
    else if (event.key === "Enter" || event.key === " ") split = 0.55;
    else return;
    event.preventDefault();
    store("sciencestack.split", String(split));
  }
</script>

<div class="shell">
  <Sidebar
    projects={daemon?.projects ?? []}
    current={daemon?.current ?? ""}
    sessions={daemon?.sessions ?? []}
    {home}
    busy={switching}
    running={daemon?.running ?? false}
    onselect={select}
    onadd={add}
    onforget={forget}
    onselectsession={selectSession}
    onnew={newSession}
  />

  <main class="workbench">
    <header class="shell-head">
      <p class="h2 font-mono">{root}</p>

      <span class="flex-1"></span>

      <button
        type="button"
        class="icon-btn"
        aria-label={`Switch to ${opposite(theme)} mode`}
        title={`Switch to ${opposite(theme)} mode`}
        onclick={toggleTheme}
      >
        <svg viewBox="0 0 16 16" class="size-4" fill="none" stroke="currentColor" stroke-width="1.4">
          {#if theme === "dark"}
            <circle cx="8" cy="8" r="3.2" />
            <path d="M8 1v1.6M8 13.4V15M1 8h1.6M13.4 8H15M3.05 3.05l1.13 1.13M11.82 11.82l1.13 1.13M12.95 3.05l-1.13 1.13M4.18 11.82l-1.13 1.13" />
          {:else}
            <path d="M13.5 9.6A5.6 5.6 0 0 1 6.4 2.5a5.6 5.6 0 1 0 7.1 7.1Z" />
          {/if}
        </svg>
      </button>

      <Explorer project={daemon?.current ?? ""} {root} />

      <Providers />

      <Mcp />

      <div class="toolbar">
        <label class="hint" for="access">access</label>
        <select
          id="access"
          class="select w-auto"
          value={daemon?.access ?? "accept_all"}
          onchange={(event) => setAccess(event.currentTarget.value as Access)}
        >
          {#each ACCESS_LABELS as option (option.value)}
            <option value={option.value}>{option.label}</option>
          {/each}
        </select>
      </div>
    </header>

    {#if offline !== null || notice !== null}
      <p class="alert mt-4" role="alert">
        {offline === null ? notice : `Lost the daemon: ${offline}. Is it still running?`}
      </p>
    {/if}

    <div class="workbench-grid" bind:this={grid} data-dragging={dragging} style={`--split: ${split}`}>
      {#if chatCollapsed}
        <button
          type="button"
          class="rail"
          aria-label="Show the conversation"
          onclick={() => (chatCollapsed = false)}
        >
          <svg viewBox="0 0 16 16" class="size-3.5" fill="none" stroke="currentColor" stroke-width="1.6">
            <path d="M6 3l5 5-5 5" />
          </svg>
          <span class="rail-label">Conversation</span>
        </button>
      {:else}
        <div class="pane pane-chat">
          <Chat {daemon} {transcript} onsend={send} oncollapse={() => collapse("chat")} />
        </div>
      {/if}

      {#if !chatCollapsed && !shelfCollapsed}
        <!-- An adjustable separator is focusable and driven by keys (WAI-ARIA APG). -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div
          class="splitter hidden md:block"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize the conversation and the shelf"
          aria-valuenow={Math.round(split * 100)}
          aria-valuemin={25}
          aria-valuemax={75}
          tabindex="0"
          data-dragging={dragging}
          onpointerdown={dragStart}
          onpointermove={dragMove}
          onpointerup={dragEnd}
          onpointercancel={dragEnd}
          ondblclick={() => {
            split = 0.55;
            store("sciencestack.split", "0.55");
          }}
          onkeydown={splitKey}
        ></div>
      {/if}

      {#if shelfCollapsed}
        <button
          type="button"
          class="rail"
          aria-label="Show the shelf"
          onclick={() => (shelfCollapsed = false)}
        >
          <svg viewBox="0 0 16 16" class="size-3.5" fill="none" stroke="currentColor" stroke-width="1.6">
            <path d="M10 3L5 8l5 5" />
          </svg>
          <span class="rail-label">Shelf</span>
        </button>
      {:else}
        <div class="pane pane-shelf">
          <nav class="pane-tabs" aria-label="Shelf and editor">
            <button
              type="button"
              class="pane-tab"
              aria-current={right === "shelf"}
              onclick={() => (right = "shelf")}
            >
              Shelf
            </button>
            <button
              type="button"
              class="pane-tab"
              aria-current={right === "editor"}
              onclick={() => (right = "editor")}
            >
              Editor
            </button>
          </nav>

          {#if right === "editor"}
            <Editor
              project={daemon?.current ?? ""}
              {artifacts}
              edits={daemon?.edits ?? null}
              oncollapse={() => collapse("shelf")}
              onreload={async () => {
                await refresh();
              }}
            />
          {:else}
            <Shelf
              project={daemon?.current ?? ""}
              {artifacts}
              {turns}
              error={shelfError}
              oncollapse={() => collapse("shelf")}
              onreload={async () => {
                await refresh();
              }}
            />
          {/if}
        </div>
      {/if}
    </div>
  </main>
</div>
