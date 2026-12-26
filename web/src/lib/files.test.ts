import { expect, test } from "bun:test";
import { fileUrl, indent } from "./files";

test("file urls encode every segment and keep the separators", () => {
  expect(fileUrl("AGENTS.md")).toBe("/api/files/AGENTS.md");
  expect(fileUrl(".artifacts/plot/run.py")).toBe("/api/files/.artifacts/plot/run.py");
  expect(fileUrl("my notes/a#b.md")).toBe("/api/files/my%20notes/a%23b.md");
});

test("indentation follows the depth of the row", () => {
  expect(indent("run.py")).toBe("calc(0.5rem + 0rem)");
  expect(indent(".artifacts/plot/run.py")).toBe("calc(0.5rem + 1.5rem)");
});
