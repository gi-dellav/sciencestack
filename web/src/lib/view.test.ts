import { afterEach, describe, expect, test } from "bun:test";
import { artifactUrl, postJson, toMessage, withToken } from "./api";
import { formatAge, formatBytes, shortRoot, toolSummary, transcriptMeta } from "./view";
import type { Entry, TranscriptView } from "./types";

describe("withToken", () => {
  test("leaves the path alone without a token", () => {
    expect(withToken("/api/state", "")).toBe("/api/state");
  });

  test("appends and encodes the token", () => {
    expect(withToken("/api/state", "a b")).toBe("/api/state?token=a%20b");
  });

  test("keeps an existing query string valid", () => {
    expect(withToken("/api/state?x=1", "t")).toBe("/api/state?x=1&token=t");
  });
});

describe("artifactUrl", () => {
  test("encodes every segment of an output path", () => {
    expect(artifactUrl("file", "umap", "figures/a plot.png")).toBe(
      "/api/artifacts/umap/file/figures/a%20plot.png",
    );
  });

  test("points at the script", () => {
    expect(artifactUrl("source", "umap")).toBe("/api/artifacts/umap/source");
  });
});

describe("toMessage", () => {
  test("prefers the error message, then the string, then a fallback", () => {
    expect(toMessage(new Error("boom"))).toBe("boom");
    expect(toMessage("boom")).toBe("boom");
    expect(toMessage(new Error(""))).toBe("Something went wrong.");
    expect(toMessage(null)).toBe("Something went wrong.");
  });
});

describe("postJson", () => {
  const realFetch = globalThis.fetch;

  afterEach(() => {
    globalThis.fetch = realFetch;
  });

  function stub(status: number, body: string | null) {
    globalThis.fetch = (async () => new Response(body, { status })) as typeof fetch;
  }

  test("survives an empty body, whatever the success status", async () => {
    stub(200, "");
    expect(await postJson("/api/new")).toBeUndefined();
    stub(204, null);
    expect(await postJson("/api/new")).toBeUndefined();
  });

  test("still parses a JSON body", async () => {
    stub(200, '{"ok":true}');
    expect(await postJson("/api/artifacts/x/regenerate")).toEqual({ ok: true });
  });

  test("throws the server's prose on failure", async () => {
    stub(409, "an agent is already running in this project");
    await expect(postJson("/api/prompt")).rejects.toThrow("already running");
  });
});

describe("shortRoot", () => {
  test("replaces the home prefix", () => {
    expect(shortRoot("/home/sci/data/run7", "/home/sci")).toBe("~/data/run7");
    expect(shortRoot("/home/sci", "/home/sci")).toBe("~");
  });

  test("leaves other paths and a missing home alone", () => {
    expect(shortRoot("/srv/data", "/home/sci")).toBe("/srv/data");
    expect(shortRoot("/home/scipio/x", "/home/sci")).toBe("/home/scipio/x");
    expect(shortRoot("/srv/data", undefined)).toBe("/srv/data");
  });
});

describe("toolSummary", () => {
  const entry: Entry = { role: "tool_call", text: "line one\n\nline two", tool: "bash" };
  test("uses the tool name and a one-line preview", () => {
    expect(toolSummary(entry)).toBe("bash — line one line two");
  });

  test("falls back to the role", () => {
    expect(toolSummary({ role: "tool_result", text: "", tool: null })).toBe("tool_result");
  });

  test("truncates long output", () => {
    const long = toolSummary({ role: "tool_result", text: "x".repeat(200), tool: null });
    expect(long.endsWith("…")).toBe(true);
    expect(long.length).toBeLessThan(140);
  });
});

describe("transcriptMeta", () => {
  const empty: TranscriptView = {
    entries: [],
    session: null,
    model: "",
    cost: 0,
    input_tokens: 0,
    output_tokens: 0,
    error: null,
  };

  test("is empty before the first turn and for a transcript that has not loaded", () => {
    expect(transcriptMeta(null)).toEqual([]);
    expect(transcriptMeta(empty)).toEqual([]);
  });

  test("reports model, tokens and cost", () => {
    expect(
      transcriptMeta({ ...empty, model: "claude", input_tokens: 10, output_tokens: 2, cost: 0.01234 }),
    ).toEqual(["claude", "10 in / 2 out", "$0.0123"]);
  });
});

describe("formatAge", () => {
  const now = 1_000_000;

  test("reads as prose at every scale", () => {
    expect(formatAge(now - 10, now)).toBe("just now");
    expect(formatAge(now - 600, now)).toBe("10 min ago");
    expect(formatAge(now - 3 * 3600, now)).toBe("3 h ago");
    expect(formatAge(now - 2 * 86400, now)).toBe("2 d ago");
  });

  test("clamps a timestamp in the future", () => {
    expect(formatAge(now + 60, now)).toBe("just now");
  });
});

describe("formatBytes", () => {
  test("scales through B, kB and MB", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(2048)).toBe("2.0 kB");
    expect(formatBytes(20480)).toBe("20 kB");
    expect(formatBytes(3 * 1024 * 1024)).toBe("3.0 MB");
  });
});
