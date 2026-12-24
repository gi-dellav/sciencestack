/** What the editor decides when the watched file on disk moved under it. */
export type Sync = "ignore" | "reload" | "conflict";

/**
 * The buffer is based on `baseHash`; the disk now holds `diskHash`. Same
 * version means nothing happened; a different one is only safe to load into a
 * buffer the scientist has no unsaved work in.
 */
export function syncFrom(clean: boolean, baseHash: string, diskHash: string): Sync {
  if (diskHash === baseHash) return "ignore";
  return clean ? "reload" : "conflict";
}

/** Offset in `text` where 1-based `line` starts, clamped to the end. */
export function lineOffset(text: string, line: number): number {
  if (line <= 1) return 0;
  let offset = 0;
  for (let seen = 1; seen < line; seen += 1) {
    const next = text.indexOf("\n", offset);
    if (next === -1) return text.length;
    offset = next + 1;
  }
  return offset;
}

/** The whole of `line`, for selecting it after a jump from a diagnostic. */
export function lineEnd(text: string, line: number): number {
  const start = lineOffset(text, line);
  const next = text.indexOf("\n", start);
  return next === -1 ? text.length : next;
}
