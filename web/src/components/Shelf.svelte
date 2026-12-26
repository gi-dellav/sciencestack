<script lang="ts">
  import { artifactUrl, exportUrl, getText, postJson, toMessage } from "../lib/api";
  import type { Artifact, RegenerateOutput, Turn } from "../lib/types";
  import { formatAge, formatBytes } from "../lib/view";

  interface Props {
    /** Id of the project on screen; keys the per-artifact logs below. */
    project: string;
    /** `null` while the shelf has not loaded for this project yet. */
    artifacts: Artifact[] | null;
    /** The project's run history, newest first. */
    turns: Turn[] | null;
    error: string | null;
    onreload: () => Promise<void>;
    oncollapse: () => void;
  }

  let { project, artifacts, turns, error, onreload, oncollapse }: Props = $props();

  interface Log {
    ok: boolean;
    text: string;
  }

  let logs = $state<Record<string, Log>>({});
  let texts = $state<Record<string, string>>({});
  let busy = $state<string | null>(null);

  const now = Date.now() / 1000;

  // One row per artifact, with the log that belongs to this project already
  // looked up and the runs that touched it, newest first.
  const cards = $derived(
    (artifacts ?? []).map((artifact) => ({
      artifact,
      log: logs[`${project}/${artifact.name}`],
      runs: (turns ?? []).filter((turn) => turn.artifacts.includes(artifact.name)),
    })),
  );

  async function regenerate(name: string) {
    busy = name;
    try {
      const result = await postJson<RegenerateOutput>(
        `/api/artifacts/${encodeURIComponent(name)}/regenerate`,
      );
      logs[`${project}/${name}`] = { ok: result.ok, text: result.log || "(no output)" };
      if (result.ok) await onreload();
    } catch (problem) {
      logs[`${project}/${name}`] = { ok: false, text: toMessage(problem) };
    }
    busy = null;
  }

  async function source(name: string) {
    const key = `${project}/${name}`;
    try {
      logs[key] = { ok: true, text: await getText(artifactUrl("source", name)) };
    } catch (problem) {
      logs[key] = { ok: false, text: toMessage(problem) };
    }
  }

  async function load(name: string, path: string) {
    const key = `${project}/${name}/${path}`;
    if (key in texts) return;
    texts[key] = "loading…";
    try {
      texts[key] = (await getText(artifactUrl("file", name, path))).slice(0, 200_000);
    } catch (problem) {
      texts[key] = toMessage(problem);
    }
  }
</script>

<section class="column" aria-labelledby="shelf-heading">
  <div class="flex items-center justify-between gap-3">
    <div class="flex min-w-0 items-baseline gap-3">
      <h2 id="shelf-heading" class="h2">Shelf</h2>
      {#if artifacts !== null && artifacts.length > 0}
        <p class="hint tabular-nums">{artifacts.length} artifacts</p>
      {/if}
    </div>
    <div class="toolbar compact">
      {#if artifacts !== null && artifacts.length > 0}
        <a class="btn-ghost" href={exportUrl("bundle")} download>Bundle</a>
        <a class="btn-ghost" href={exportUrl("report")} target="_blank" rel="noreferrer">Report</a>
      {/if}
      <button type="button" class="icon-btn" aria-label="Collapse the shelf" onclick={oncollapse}>
        <svg viewBox="0 0 16 16" class="size-4" fill="none" stroke="currentColor" stroke-width="1.6">
          <path d="M6.5 3l5 5-5 5" />
        </svg>
      </button>
    </div>
  </div>

  <div class="column-scroll flex flex-col gap-3">
    {#if error !== null}
      <p class="alert" role="alert">{error}</p>
    {/if}

    {#if artifacts === null}
      <div class="skeleton h-28 w-full"></div>
    {:else if artifacts.length === 0}
      <p class="empty">
        No artifacts yet. Ask the agent for a figure or a table; each result lands in
        <code class="code">.artifacts/&lt;name&gt;/</code> with a <code class="code">run.py</code> you
        can re-run.
      </p>
    {:else}
      {#each cards as { artifact, log, runs } (artifact.name)}
        <article class="artifact">
          <header class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="artifact-name">{artifact.name}</h3>
            <div class="toolbar compact">
              {#if artifact.has_script}
                <button type="button" class="btn-ghost" onclick={() => source(artifact.name)}>
                  Script
                </button>
                <button
                  type="button"
                  class="btn-secondary"
                  aria-busy={busy === artifact.name}
                  disabled={busy !== null}
                  onclick={() => regenerate(artifact.name)}
                >
                  Regenerate
                </button>
              {:else}
                <span class="badge" data-tone="idle">no run.py</span>
              {/if}
            </div>
          </header>

          <p class="hint mt-1 tabular-nums">
            {artifact.outputs.length}
            {artifact.outputs.length === 1 ? "output" : "outputs"} · updated
            {formatAge(artifact.updated, now)}
            {#if artifact.depends_on.length > 0}
              · reads {artifact.depends_on.join(", ")}
            {/if}
          </p>

          {#if runs.length > 0}
            <details class="mt-2">
              <summary class="tool-summary">
                {runs.length === 1 ? `produced by run #${runs[0]?.n}` : `${runs.length} runs touched it`}
              </summary>
              <ul class="mt-1 flex flex-col gap-1">
                {#each runs as turn (turn.n)}
                  <li class="hint">
                    <span class="tabular-nums">#{turn.n}</span> · {formatAge(turn.finished, now)} ·
                    <span class="text-fg">{turn.prompt}</span>
                  </li>
                {/each}
              </ul>
            </details>
          {/if}

          {#each artifact.outputs as file (file.path)}
            {#if file.kind === "image"}
              <a
                href={artifactUrl("file", artifact.name, file.path)}
                target="_blank"
                rel="noreferrer"
              >
                <img
                  class="output-image"
                  src={artifactUrl("file", artifact.name, file.path)}
                  alt={file.path}
                  loading="lazy"
                />
              </a>
              <p class="hint mt-1 font-mono">{file.path} · {formatBytes(file.size)}</p>
            {:else if file.kind === "text" || file.kind === "html"}
              <details
                class="mt-2"
                ontoggle={(event) => {
                  if (event.currentTarget.open) void load(artifact.name, file.path);
                }}
              >
                <summary class="tool-summary">{file.path} · {formatBytes(file.size)}</summary>
                <div class="log tool-log">{texts[`${project}/${artifact.name}/${file.path}`] ?? ""}</div>
              </details>
            {:else}
              <p class="mt-2">
                <a
                  class="link-inline font-mono text-xs"
                  href={artifactUrl("file", artifact.name, file.path)}
                  target="_blank"
                  rel="noreferrer"
                >
                  {file.path}
                </a>
                <span class="hint"> · {formatBytes(file.size)}</span>
              </p>
            {/if}
          {/each}

          {#if log !== undefined}
            <div class={["log tool-log", log.ok ? "" : "log-danger"]}>{log.text}</div>
          {/if}
        </article>
      {/each}
    {/if}

    {#if turns !== null && turns.length > 0}
      <details>
        <summary class="tool-summary">Run history · {turns.length} runs</summary>
        <ul class="mt-2 flex flex-col gap-1.5">
          {#each turns as turn (turn.n)}
            <li class="hint">
              <span class="tabular-nums">#{turn.n}</span>
              <span class="badge" data-tone={turn.ok ? undefined : "danger"}>
                {turn.kind === "regenerate" ? "regenerate" : "prompt"}
              </span>
              {formatAge(turn.finished, now)} · <span class="text-fg">{turn.prompt}</span>
              {#if turn.artifacts.length > 0}
                <span class="font-mono">→ {turn.artifacts.join(", ")}</span>
              {/if}
            </li>
          {/each}
        </ul>
      </details>
    {/if}
  </div>
</section>
