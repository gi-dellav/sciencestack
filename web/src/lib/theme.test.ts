import { describe, expect, test } from "bun:test";
import { opposite, resolveTheme } from "./theme";
import { clampSplit, nudgeSplit } from "./view";

describe("resolveTheme", () => {
  test("uses the stored choice over the OS", () => {
    expect(resolveTheme("light", true)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
  });

  test("follows the OS when nothing is stored", () => {
    expect(resolveTheme(null, true)).toBe("dark");
    expect(resolveTheme(null, false)).toBe("light");
  });

  test("ignores a value it does not know", () => {
    expect(resolveTheme("sepia", false)).toBe("light");
  });
});

describe("opposite", () => {
  test("flips both ways", () => {
    expect(opposite("dark")).toBe("light");
    expect(opposite("light")).toBe("dark");
  });
});

describe("clampSplit", () => {
  test("keeps both panes usable", () => {
    expect(clampSplit(0.02)).toBe(0.25);
    expect(clampSplit(0.99)).toBe(0.75);
    expect(clampSplit(0.4)).toBe(0.4);
  });

  test("falls back to the default on garbage", () => {
    expect(clampSplit(Number.NaN)).toBe(0.55);
  });
});

describe("nudgeSplit", () => {
  test("steps and stops at the ends", () => {
    expect(nudgeSplit(0.5, 0.05)).toBeCloseTo(0.55);
    expect(nudgeSplit(0.74, 0.05)).toBe(0.75);
    expect(nudgeSplit(0.26, -0.05)).toBe(0.25);
  });
});
