/** Light/dark, resolved the same way on load and on toggle. */

export type Theme = "light" | "dark";

/** A stored choice wins; otherwise follow the OS. Anything else is light. */
export function resolveTheme(stored: string | null, systemDark: boolean): Theme {
  if (stored === "light" || stored === "dark") return stored;
  return systemDark ? "dark" : "light";
}

export function opposite(theme: Theme): Theme {
  return theme === "dark" ? "light" : "dark";
}
