<script lang="ts">
  import { onMount } from "svelte";
  import Chat from "./components/Chat.svelte";
  import Providers from "./components/Providers.svelte";
  import Shelf from "./components/Shelf.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import { deleteRequest, getJson, postJson, toMessage } from "./lib/api";
  import { ACCESS_LABELS, type Access, type Artifact, type StateView, type TranscriptView } from "./lib/types";
  import { shortRoot } from "./lib/view";

  let daemon = $state<StateView | null>(null);
  let transcript = $state<TranscriptView | null>(null);
  let artifacts = $state<Artifact[] | null>(null);
  let shelfError = $state<string | null>(null);
  /** A failed action; cleared by the next one. */
  let notice = $state<string | null>(null);
  /** The last poll failure; cleared as soon as the daemon answers again. */
  let offline = $state<string | null>(null);
  let switching = $state(false);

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
      const [nextTranscript, nextArtifacts] = await Promise.all([
        getJson<TranscriptView>("/api/transcript"),
        getJson<Artifact[]>("/api/artifacts"),
      ]);
      transcript = nextTranscript;
      artifacts = nextArtifacts;
      shelfError = null;
    } catch (problem) {
      shelfError = toMessage(problem);
    }
  }

  /** Forget what we rendered and pick the daemon's answer up immediately. */
  async function realign() {
    transcript = null;
    artifacts = null;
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
      <p class="h2 font-mono text-sm">{root}</p>

      <span class="flex-1"></span>

      <Providers />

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

    <div class="workbench-grid">
      <Chat {daemon} {transcript} onsend={send} />
      <Shelf
        project={daemon?.current ?? ""}
        {artifacts}
        error={shelfError}
        onreload={async () => {
          await refresh();
        }}
      />
    </div>
  </main>
</div>
