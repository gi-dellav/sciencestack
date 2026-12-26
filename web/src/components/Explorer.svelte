<script lang="ts">
  import { getJson, HttpError, putJson, toMessage } from "../lib/api";
  import { fileUrl, indent } from "../lib/files";
  import type { FileEntry, FileText } from "../lib/types";

  interface Props {
    /** Id of the project on screen; switching one forgets the open file. */
    project: string;
    /** The project root, already shortened for display. */
    root: string;
  }

  let { project, root }: Props = $props();

  let dialog = $state<HTMLDialogElement | null>(null);
  let tree = $state<FileEntry[] | null>(null);
  /** Path of the file the buffer holds, relative to the project root. */
  let open = $state("");
  let buffer = $state("");
  /** Version of the file on disk; a save quotes it back. */
  let hash = $state("");
  let dirty = $state(false);
  let saving = $state(false);
  let notice = $state<string | null>(null);
  /** Not display: a project switch must not re-trigger itself. */
  let seenProject = "";

  function show() {
    notice = null;
    dialog?.showModal();
    void loadTree();
  }

  function close() {
    dialog?.close();
  }

  async function loadTree() {
    try {
      tree = await getJson<FileEntry[]>("/api/files");
    } catch (problem) {
      tree = [];
      notice = toMessage(problem);
    }
  }

  async function loadFile(path: string) {
    try {
      const file = await getJson<FileText>(fileUrl(path));
      open = path;
      buffer = file.text;
      hash = file.hash;
      dirty = false;
      notice = null;
    } catch (problem) {
      notice = toMessage(problem);
    }
  }

  /** Save the buffer; `false` when the file did not reach the disk. */
  async function save(): Promise<boolean> {
    if (open === "" || saving) return false;
    saving = true;
    try {
      const file = await putJson<FileText>(fileUrl(open), { text: buffer }, hash);
      buffer = file.text;
      hash = file.hash;
      dirty = false;
      notice = null;
      saving = false;
      return true;
    } catch (problem) {
      notice =
        problem instanceof HttpError && problem.status === 409
          ? `${open} changed on disk while this copy was unsaved.`
          : toMessage(problem);
      saving = false;
      return false;
    }
  }

  /** Autosave what is open before showing another file, so nothing is lost. */
  async function pick(path: string) {
    if (path === open) return;
    if (dirty && !(await save())) return;
    await loadFile(path);
  }

  function keydown(event: KeyboardEvent) {
    if (event.key.toLowerCase() !== "s" || !(event.metaKey || event.ctrlKey)) return;
    event.preventDefault();
    void save();
  }

  // A project switch forgets the tree and the buffer; anything still unsaved
  // belongs to the project the dialog was opened on.
  $effect(() => {
    const current = project;
    if (current === seenProject) return;
    seenProject = current;
    tree = null;
    open = "";
    buffer = "";
    hash = "";
    dirty = false;
    notice = null;
    if (dialog?.open === true) void loadTree();
  });
</script>

<button type="button" class="btn-ghost" onclick={show}>Files…</button>

<dialog bind:this={dialog} class="explorer" aria-labelledby="explorer-heading">
  <div class="flex h-full min-h-0 flex-col">
    <header class="flex shrink-0 items-center gap-3 border-b border-line px-4 py-2.5">
      <h2 id="explorer-heading" class="h2">Files</h2>
      <p class="hint truncate font-mono" title={root}>{open === "" ? root : `${root}/${open}`}</p>

      <span class="flex-1"></span>

      <div class="toolbar compact">
        <button type="button" class="btn-secondary" disabled={open === "" || !dirty} onclick={() => void save()}>
          {saving ? "Saving" : "Save"}
        </button>
        <button
          type="button"
          class="btn-ghost"
          disabled={open === ""}
          onclick={() => void loadFile(open)}
        >
          Reload
        </button>
        <button type="button" class="icon-btn" aria-label="Refresh the file tree" onclick={() => void loadTree()}>
          <svg viewBox="0 0 16 16" class="size-4" fill="none" stroke="currentColor" stroke-width="1.4">
            <path d="M13 8a5 5 0 1 1-1.5-3.6M13 2.5V5h-2.5" />
          </svg>
        </button>
        <button type="button" class="icon-btn" aria-label="Close the explorer" onclick={close}>
          <svg viewBox="0 0 16 16" class="size-4" fill="none" stroke="currentColor" stroke-width="1.6">
            <path d="M4 4l8 8M12 4l-8 8" />
          </svg>
        </button>
      </div>
    </header>

    {#if notice !== null}
      <p class="alert mx-4 mt-3 shrink-0" role="alert">{notice}</p>
    {/if}

    <div class="explorer-grid">
      <nav class="explorer-tree" aria-label="Project files">
        {#if tree === null}
          <p class="hint px-2 py-1">Reading the project…</p>
        {:else if tree.length === 0}
          <p class="hint px-2 py-1">This project has no files yet.</p>
        {:else}
          <ul class="flex flex-col gap-px">
            {#each tree as entry (entry.path)}
              <li>
                {#if entry.dir}
                  <p class="explorer-dir" style={`padding-left: ${indent(entry.path)}`}>{entry.name}</p>
                {:else}
                  <button
                    type="button"
                    class="explorer-file"
                    aria-current={entry.path === open ? "true" : undefined}
                    style={`padding-left: ${indent(entry.path)}`}
                    onclick={() => void pick(entry.path)}
                  >
                    {entry.name}
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </nav>

      <section class="flex min-h-0 min-w-0 flex-col" aria-label="File contents">
        <textarea
          class="explorer-buffer"
          value={buffer}
          oninput={(event) => {
            buffer = event.currentTarget.value;
            dirty = true;
          }}
          onkeydown={keydown}
          spellcheck="false"
          autocomplete="off"
          aria-label={open === "" ? "No file open" : `Contents of ${open}`}
          placeholder="Pick a file on the left."
          disabled={open === ""}
        ></textarea>
      </section>
    </div>
  </div>
</dialog>
