/** Pure display helpers: everything the components would otherwise inline. */

import type { Entry, TranscriptView } from "./types";

/** `~/data/run7` instead of `/home/sci/data/run7`; the full path stays in `title`. */
export function shortRoot(root: string, home: string | undefined): string {
  if (home === undefined || home === "") return root;
  if (root === home) return "~";
  return root.startsWith(`${home}/`) ? `~${root.slice(home.length)}` : root;
}

/** One-line label for a collapsed tool call. */
export function toolSummary(entry: Entry): string {
  const label = entry.tool ?? entry.role;
  const oneLine = entry.text.replace(/\s+/g, " ").trim();
  const preview = oneLine.length > 120 ? `${oneLine.slice(0, 120)}…` : oneLine;
  return preview === "" ? label : `${label} — ${preview}`;
}

/** Model, cost and tokens as one row; empty string when there is nothing to say. */
export function transcriptMeta(transcript: TranscriptView | null): string[] {
  if (transcript === null) return [];
  const parts: string[] = [];
  if (transcript.model !== "") parts.push(transcript.model);
  if (transcript.input_tokens + transcript.output_tokens > 0) {
    parts.push(`${transcript.input_tokens} in / ${transcript.output_tokens} out`);
  }
  if (transcript.cost > 0) parts.push(`$${transcript.cost.toFixed(4)}`);
  return parts;
}

/** "just now", "12 min ago", "3 h ago", "2 d ago" — seconds since the epoch. */
export function formatAge(updated: number, now: number): string {
  const seconds = Math.max(0, Math.round(now - updated));
  if (seconds < 90) return "just now";
  const minutes = Math.round(seconds / 60);
  if (minutes < 90) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 36) return `${hours} h ago`;
  return `${Math.round(hours / 24)} d ago`;
}

/** Bytes as `1.2 kB` for the shelf. */
export function formatBytes(size: number): string {
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(size < 10240 ? 1 : 0)} kB`;
  return `${(size / (1024 * 1024)).toFixed(1)} MB`;
}

/** Keeps a column drag inside the range where both panes stay readable. */
export function clampSplit(fraction: number): number {
  if (!Number.isFinite(fraction)) return 0.55;
  return Math.min(0.75, Math.max(0.25, fraction));
}

/** Jump the divider by `delta` of the workbench width; `unit` is the step. */
export function nudgeSplit(fraction: number, delta: number): number {
  return clampSplit(fraction + delta);
}
