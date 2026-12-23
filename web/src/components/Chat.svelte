<script lang="ts">
  import { renderMarkdown } from "../lib/markdown";
  import type { StateView, TranscriptView } from "../lib/types";
  import { toolSummary, transcriptMeta } from "../lib/view";

  interface Props {
    daemon: StateView | null;
    transcript: TranscriptView | null;
    onsend: (text: string) => Promise<void>;
  }

  let { daemon, transcript, onsend }: Props = $props();

  let text = $state("");
  let sending = $state(false);
  let box = $state<HTMLDivElement | null>(null);

  const running = $derived(daemon?.running ?? false);
  const meta = $derived(transcriptMeta(transcript));
  // Changes only when there is something new to look at, so a scroll-up stays
  // put while the same turn is still running.
  const fingerprint = $derived(
    [
      transcript?.session ?? "",
      transcript?.entries.length ?? -1,
      daemon?.stream.length ?? 0,
      daemon?.stderr.length ?? 0,
      daemon?.error ?? "",
      running,
    ].join("|"),
  );

  $effect(() => {
    if (fingerprint !== "" && box !== null) box.scrollTop = box.scrollHeight;
  });

  async function submit() {
    const value = text.trim();
    if (value === "" || running || sending) return;
    sending = true;
    text = "";
    await onsend(value);
    sending = false;
  }

  function keydown(event: KeyboardEvent) {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void submit();
    }
  }
</script>

<section class="column" aria-labelledby="conversation-heading">
  <div class="flex items-baseline justify-between gap-3">
    <h2 id="conversation-heading" class="h2">Conversation</h2>
    {#if meta.length > 0}
      <p class="hint tabular-nums">{meta.join(" · ")}</p>
    {/if}
  </div>

  <div class="column-scroll" bind:this={box}>
    {#if transcript === null}
      <div class="skeleton h-28 w-full"></div>
    {:else}
      {#if transcript.entries.length === 0 && !running}
        <p class="empty">
          No turns yet. Ask for an analysis, a figure or a table — every turn runs headless and stays
          in this project's session.
        </p>
      {/if}

      <div class="entries">
        {#each transcript.entries as entry, index (index)}
          <article class="entry">
            {#if entry.role === "tool_call" || entry.role === "tool_result"}
              <details>
                <summary class="tool-summary">{toolSummary(entry)}</summary>
                <div class="log tool-log">{entry.text}</div>
              </details>
            {:else}
              <p class="entry-role">{entry.role}</p>
              {#if entry.role === "user" || entry.role === "assistant"}
                <div class="markdown">{@html renderMarkdown(entry.text)}</div>
              {:else}
                <p class="entry-quiet">{entry.text}</p>
              {/if}
            {/if}
          </article>
        {/each}

        {#if running}
          <article class="entry">
            <p class="entry-role">running</p>
            {#if daemon?.stream}
              <div class="log tool-log">{daemon.stream}</div>
            {/if}
            {#if daemon?.stderr}
              <div class="log tool-log log-danger">{daemon.stderr}</div>
            {/if}
            {#if !daemon?.stream && !daemon?.stderr}
              <p class="entry-quiet">waiting for zerostack…</p>
            {/if}
          </article>
        {/if}

        {#if daemon?.error}
          <article class="entry">
            <p class="entry-role" data-tone="danger">error</p>
            <p class="entry-error">{daemon.error}</p>
          </article>
        {/if}
      </div>
    {/if}
  </div>

  <form
    class="composer"
    onsubmit={(event) => {
      event.preventDefault();
      void submit();
    }}
  >
    <label class="sr-only" for="prompt">Message</label>
    <textarea
      id="prompt"
      class="textarea composer-input"
      bind:value={text}
      placeholder="Ask for an analysis, a figure, a table…  (Ctrl+Enter to send)"
      onkeydown={keydown}
    ></textarea>
    <button
      type="submit"
      class="btn-primary"
      aria-busy={sending}
      disabled={running || sending || text.trim() === ""}
    >
      Send
    </button>
  </form>
</section>
