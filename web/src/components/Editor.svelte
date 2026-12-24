<script lang="ts">
  import { onMount, tick } from "svelte";
  import { artifactUrl, getJson, HttpError, postJson, putJson, toMessage } from "../lib/api";
  import { lineEnd, lineOffset, syncFrom } from "../lib/editor";
  import type {
    Artifact,
    CompileView,
    Diagnostic,
    EditsView,
    EngineView,
    SourceFile,
    SourceText,
  } from "../lib/types";

  interface Props {
    /** Id of the project on screen; switching one forgets the open file. */
    project: string;
    /** `null` while the shelf has not listed this project's artifacts yet. */
    artifacts: Artifact[] | null;
    /** Bumped by the daemon's watcher whenever a source file changed. */
    edits: EditsView | null;
    onreload: () => Promise<void>;
    oncollapse: () => void;
  }

  let { project, artifacts, edits, onreload, oncollapse }: Props = $props();

  /** A pause in typing, then save; and a longer one, then compile. */
  const SAVE_AFTER_MS = 800;
  const COMPILE_AFTER_MS = 1200;
  const POLL_MS = 500;

  let name = $state("");
  let files = $state<SourceFile[]>([]);
  /** Path of the buffer on screen. */
  let open = $state("");
  let buffer = $state("");
  /** Version of the buffer on disk; a save quotes it back. */
  let hash = $state("");
  let status = $state<"clean" | "dirty" | "saving" | "conflict">("clean");
  /** The disk version that won, while the scientist decides what to do. */
  let conflict = $state<SourceText | null>(null);
  let notice = $state<string | null>(null);
  let engine = $state<EngineView | null>(null);
  let engineKnown = $state(false);
  let job = $state<CompileView | null>(null);
  let box = $state<HTMLTextAreaElement | null>(null);

  // Bookkeeping, not display: these must not retrigger the effects that read
  // them, so they stay plain `let` the way `App.svelte` keeps its own.
  let seenProject = "";
  let seenRev = -1;
  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  let compileTimer: ReturnType<typeof setTimeout> | undefined;
  let pollTimer: ReturnType<typeof setTimeout> | undefined;

  /** Artifacts with a `.tex`, so the picker never offers a figure shelf. */
  const candidates = $derived((artifacts ?? []).filter((artifact) => artifact.tex).map((a) => a.name));
  const running = $derived(job?.state === "running");
  const pdfUrl = $derived(
    job?.pdf == null ? "" : artifactUrl("file", name, job.pdf, job.finished),
  );

  onMount(async () => {
    try {
      engine = await getJson<EngineView | null>("/api/latex");
    } catch {
      engine = null;
    }
    engineKnown = true;
  });

  // A project switch forgets everything; a new artifact list picks the first.
  $effect(() => {
    const current = project;
    const list = candidates;
    const first = list[0];
    if (current !== seenProject) {
      seenProject = current;
      seenRev = -1;
      reset();
      if (first !== undefined) void select(first);
      return;
    }
    if (first === undefined) {
      if (name !== "") reset();
    } else if (!list.includes(name)) {
      void select(first);
    }
  });

  // The watcher spoke: pull the file the buffer is based on, and either load
  // the new version or ask, rather than overwrite unsaved work.
  $effect(() => {
    const rev = edits?.rev ?? -1;
    if (rev === seenRev) return;
    seenRev = rev;
    if (name !== "" && open !== "") void sync();
  });

  function reset() {
    clearTimeout(saveTimer);
    clearTimeout(compileTimer);
    clearTimeout(pollTimer);
    name = "";
    files = [];
    open = "";
    buffer = "";
    hash = "";
    status = "clean";
    conflict = null;
    job = null;
    notice = null;
  }

  function sourcesUrl(artifact: string) {
    return `/api/artifacts/${encodeURIComponent(artifact)}/sources`;
  }

  function sourceUrl(artifact: string, path: string) {
    const segments = path
      .split("/")
      .map(encodeURIComponent)
      .join("/");
    return `/api/artifacts/${encodeURIComponent(artifact)}/source/${segments}`;
  }

  function compileUrl(artifact: string) {
    return `/api/artifacts/${encodeURIComponent(artifact)}/compile`;
  }

  async function select(artifact: string) {
    clearTimeout(saveTimer);
    clearTimeout(compileTimer);
    clearTimeout(pollTimer);
    name = artifact;
    files = [];
    open = "";
    buffer = "";
    hash = "";
    status = "clean";
    conflict = null;
    job = null;
    notice = null;
    if (artifact === "") return;
    try {
      files = await getJson<SourceFile[]>(sourcesUrl(artifact));
    } catch (problem) {
      notice = toMessage(problem);
      return;
    }
    if (name !== artifact) return;
    const first = files[0];
    if (first === undefined) {
      notice = "No .tex or .bib sources in this artifact.";
      return;
    }
    await loadFile(first.path);
    void latest(artifact);
  }

  /** Open one file, saving what is on screen first so no edit is dropped. */
  async function loadFile(path: string) {
    if (status === "dirty" || status === "saving") await save();
    const artifact = name;
    try {
      const file = await getJson<SourceText>(sourceUrl(artifact, path));
      if (name !== artifact) return;
      open = path;
      buffer = file.text;
      hash = file.hash;
      status = "clean";
      conflict = null;
      notice = null;
    } catch (problem) {
      notice = toMessage(problem);
    }
  }

  function edit(event: Event) {
    buffer = (event.currentTarget as HTMLTextAreaElement).value;
    if (status !== "dirty") status = "dirty";
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => void save(), SAVE_AFTER_MS);
  }

  /** Autosave: the buffer is written once typing pauses, never on every key. */
  async function save() {
    if (open === "" || status !== "dirty") return;
    const artifact = name;
    const path = open;
    status = "saving";
    try {
      const saved = await putJson<SourceText>(sourceUrl(artifact, path), { text: buffer }, hash);
      if (name !== artifact || open !== path) return;
      hash = saved.hash;
      status = "clean";
      files = files.map((file) =>
        file.path === path ? { ...file, hash: saved.hash, mtime: saved.mtime } : file,
      );
      scheduleCompile();
    } catch (problem) {
      if (problem instanceof HttpError && problem.status === 409) {
        conflict = await diskVersion(artifact, path);
        status = "conflict";
        return;
      }
      status = "dirty";
      notice = toMessage(problem);
    }
  }

  async function diskVersion(artifact: string, path: string): Promise<SourceText | null> {
    try {
      return await getJson<SourceText>(sourceUrl(artifact, path));
    } catch (problem) {
      notice = toMessage(problem);
      return null;
    }
  }

  /** Keep the buffer, overwriting the version that landed meanwhile. */
  async function keep() {
    if (conflict === null || open === "") return;
    const artifact = name;
    const path = open;
    status = "saving";
    try {
      const saved = await putJson<SourceText>(sourceUrl(artifact, path), { text: buffer }, conflict.hash);
      if (name !== artifact || open !== path) return;
      hash = saved.hash;
      status = "clean";
      conflict = null;
      scheduleCompile();
    } catch (problem) {
      status = "conflict";
      notice = toMessage(problem);
    }
  }

  /** Take the disk version and drop what was typed over it. */
  function discard() {
    if (conflict === null) return;
    buffer = conflict.text;
    hash = conflict.hash;
    conflict = null;
    status = "clean";
    notice = null;
  }

  /** The watched file list moved: reload what is clean, ask about what is not. */
  async function sync() {
    const artifact = name;
    const path = open;
    if (artifact === "" || path === "") return;
    let list: SourceFile[];
    try {
      list = await getJson<SourceFile[]>(sourcesUrl(artifact));
    } catch {
      return;
    }
    if (name !== artifact) return;
    files = list;
    const entry = list.find((file) => file.path === path);
    if (entry === undefined) {
      notice = `${path} is no longer on disk.`;
      return;
    }
    const decision = syncFrom(status === "clean", hash, entry.hash);
    if (decision === "reload") {
      await loadFile(path);
    } else if (decision === "conflict") {
      conflict = await diskVersion(artifact, path);
      if (conflict !== null) status = "conflict";
    }
  }

  function scheduleCompile() {
    if (engine === null) return;
    clearTimeout(compileTimer);
    compileTimer = setTimeout(() => void compile(), COMPILE_AFTER_MS);
  }

  async function compile() {
    if (name === "") return;
    clearTimeout(compileTimer);
    notice = null;
    try {
      job = await postJson<CompileView>(compileUrl(name));
      if (job.state === "running") void follow();
      else if (job.ok) await onreload();
    } catch (problem) {
      notice = toMessage(problem);
    }
  }

  /** Pick up a job that was already running when this artifact opened. */
  async function latest(artifact: string) {
    try {
      const current = await getJson<CompileView | null>(compileUrl(artifact));
      if (name !== artifact || current === null) return;
      job = current;
      if (current.state === "running") void follow();
    } catch {
      /* no job yet: the Compile button is the way in. */
    }
  }

  async function follow() {
    const artifact = name;
    clearTimeout(pollTimer);
    pollTimer = setTimeout(async () => {
      try {
        const next = await getJson<CompileView | null>(compileUrl(artifact));
        if (name !== artifact) return;
        if (next !== null) job = next;
        if (next?.state === "running") {
          void follow();
          return;
        }
        if (next?.ok === true) await onreload();
      } catch (problem) {
        notice = toMessage(problem);
      }
    }, POLL_MS);
  }

  /** Put the caret on the line the compiler blamed. */
  async function jump(diagnostic: Diagnostic) {
    const artifact = name;
    if (diagnostic.path !== null && diagnostic.path !== open) {
      if (!files.some((file) => file.path === diagnostic.path)) return;
      await loadFile(diagnostic.path);
      if (name !== artifact) return;
    }
    const line = diagnostic.line ?? 1;
    // Let the textarea take the freshly loaded text before selecting in it.
    await tick();
    if (box === null) return;
    box.focus();
    box.setSelectionRange(lineOffset(buffer, line), lineEnd(buffer, line));
  }

  const statusText = $derived.by(() => {
    if (status === "conflict") return "changed on disk";
    if (status === "saving") return "saving…";
    if (status === "dirty") return "unsaved";
    return "saved";
  });
</script>

<section class="column" aria-labelledby="editor-heading">
  <div class="flex items-center justify-between gap-3">
    <div class="flex min-w-0 items-baseline gap-3">
      <h2 id="editor-heading" class="h2">Editor</h2>
      {#if name !== ""}
        <p class="hint truncate font-mono">{name}</p>
      {/if}
    </div>
    <div class="toolbar compact">
      <button
        type="button"
        class="btn-secondary"
        aria-busy={running}
        disabled={running || name === "" || engine === null}
        onclick={() => void compile()}
      >
        {running ? "Compiling" : "Compile"}
      </button>
      <button type="button" class="icon-btn" aria-label="Collapse the editor" onclick={oncollapse}>
        <svg viewBox="0 0 16 16" class="size-4" fill="none" stroke="currentColor" stroke-width="1.6">
          <path d="M6.5 3l5 5-5 5" />
        </svg>
      </button>
    </div>
  </div>

  <div class="column-scroll flex flex-col gap-3">
    {#if engineKnown && engine === null}
      <p class="alert">
        No LaTeX engine found. Install <code class="code">tectonic</code>,
        <code class="code">latexmk</code> or <code class="code">pdflatex</code> to compile here;
        editing works either way.
      </p>
    {/if}

    {#if notice !== null}
      <p class="alert" role="alert">{notice}</p>
    {/if}

    {#if candidates.length === 0}
      <p class="empty">
        Nothing to edit yet. A <code class="code">main.tex</code> under
        <code class="code">.artifacts/&lt;name&gt;/</code> opens here for editing and compiling.
      </p>
    {:else}
      {#if candidates.length > 1}
        <div class="toolbar">
          <label class="hint" for="editor-artifact">artifact</label>
          <select
            id="editor-artifact"
            class="select w-auto"
            value={name}
            onchange={(event) => void select(event.currentTarget.value)}
          >
            {#each candidates as candidate (candidate)}
              <option value={candidate}>{candidate}</option>
            {/each}
          </select>
        </div>
      {/if}

      {#if files.length > 0}
        <div class="toolbar compact">
          {#each files as file (file.path)}
            <button
              type="button"
              class="file-tab"
              aria-current={file.path === open}
              onclick={() => void loadFile(file.path)}
            >
              {file.path}
            </button>
          {/each}
          <span class="flex-1"></span>
          <p class="hint">{statusText}</p>
        </div>
      {/if}

      {#if conflict !== null}
        <div class="alert" role="alert">
          <p>
            <code class="code">{conflict.path}</code> changed on disk while this copy was unsaved.
          </p>
          <div class="toolbar compact mt-2">
            <button type="button" class="btn-primary" onclick={() => void keep()}>
              Keep mine
            </button>
            <button type="button" class="btn-secondary" onclick={discard}>Take the disk version</button>
          </div>
        </div>
      {/if}

      <textarea
        class="editor-buffer"
        bind:this={box}
        value={buffer}
        oninput={edit}
        spellcheck="false"
        autocomplete="off"
        aria-label="LaTeX source"
        disabled={open === ""}
      ></textarea>

      {#if job !== null && job.diagnostics.length > 0}
        <ul class="diagnostics">
          {#each job.diagnostics as diagnostic, index (index)}
            <li>
              <button
                type="button"
                class="diagnostic"
                data-severity={diagnostic.severity}
                onclick={() => void jump(diagnostic)}
              >
                <span class="font-mono"
                  >{diagnostic.path ?? open}{diagnostic.line === null ? "" : `:${diagnostic.line}`}</span
                >
                <span>{diagnostic.message}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}

      {#if job !== null}
        <details open={job.state !== "ok"}>
          <summary class="tool-summary">
            {job.state === "running" ? "compiling…" : job.ok ? "compile ok" : "compile failed"} · log
          </summary>
          <div class={["log", "tool-log", job.ok ? "" : "log-danger"]}>{job.log || "(no output)"}</div>
        </details>
      {/if}

      {#if pdfUrl !== ""}
        <iframe class="pdf-frame" src={pdfUrl} title={`${name} preview`}></iframe>
      {/if}
    {/if}
  </div>
</section>
