import { describe, expect, test } from "bun:test";
import { artifactUrl, HttpError, putJson } from "./api";
import { lineEnd, lineOffset, syncFrom } from "./editor";

describe("syncFrom", () => {
  test("ignores a change that did not change the version", () => {
    expect(syncFrom(true, "aaa", "aaa")).toBe("ignore");
    expect(syncFrom(false, "aaa", "aaa")).toBe("ignore");
  });

  test("reloads a clean buffer and refuses to clobber a dirty one", () => {
    expect(syncFrom(true, "aaa", "bbb")).toBe("reload");
    expect(syncFrom(false, "aaa", "bbb")).toBe("conflict");
  });
});

describe("lineOffset", () => {
  const text = "one\ntwo\nthree";

  test("counts from one and clamps past the end", () => {
    expect(lineOffset(text, 1)).toBe(0);
    expect(lineOffset(text, 2)).toBe(4);
    expect(lineOffset(text, 3)).toBe(8);
    expect(lineOffset(text, 99)).toBe(text.length);
    expect(lineOffset(text, 0)).toBe(0);
  });

  test("lineEnd stops at the newline", () => {
    expect(lineEnd(text, 2)).toBe(7);
    expect(lineEnd(text, 3)).toBe(text.length);
  });

  test("an empty document has no lines to jump to", () => {
    expect(lineOffset("", 4)).toBe(0);
    expect(lineEnd("", 4)).toBe(0);
  });
});

describe("putJson", () => {
  const realFetch = globalThis.fetch;

  test("sends the version the buffer was based on", async () => {
    let sent: { method: string | undefined; headers: Record<string, string>; body: string } = {
      method: undefined,
      headers: {},
      body: "",
    };
    globalThis.fetch = (async (_url: string, init: RequestInit) => {
      sent = {
        method: init.method,
        headers: init.headers as Record<string, string>,
        body: init.body as string,
      };
      return new Response(JSON.stringify({ hash: "next" }), { status: 200 });
    }) as typeof fetch;

    const saved = await putJson<{ hash: string }>("/api/x", { text: "hi" }, "abc");
    expect(saved.hash).toBe("next");
    expect(sent.method).toBe("PUT");
    expect(sent.headers?.["if-match"]).toBe("abc");
    expect(sent.body).toBe('{"text":"hi"}');
    globalThis.fetch = realFetch;
  });

  test("keeps the status so a conflict is not read as a failure", async () => {
    globalThis.fetch = (async () =>
      new Response("main.tex changed on disk", { status: 409 })) as typeof fetch;

    let caught: unknown;
    try {
      await putJson("/api/x", { text: "hi" }, "abc");
    } catch (problem) {
      caught = problem;
    }
    expect(caught).toBeInstanceOf(HttpError);
    expect((caught as HttpError).status).toBe(409);
    expect((caught as HttpError).message).toBe("main.tex changed on disk");
    globalThis.fetch = realFetch;
  });
});

describe("artifactUrl stamping", () => {
  test("cache-busts without dropping the token", () => {
    expect(artifactUrl("file", "paper", "document.pdf", 123)).toBe(
      "/api/artifacts/paper/file/document.pdf?v=123",
    );
  });
});
