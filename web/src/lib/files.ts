/** The floating explorer's helpers: the tree it renders and the URLs it calls. */

/** URL for one file inside the current project, encoding every segment. */
export function fileUrl(path: string): string {
  const segments = path
    .split("/")
    .map(encodeURIComponent)
    .join("/");
  return `/api/files/${segments}`;
}

/** Left padding for a tree row: one step per path segment leading to it. */
export function indent(path: string): string {
  const depth = path.split("/").length - 1;
  return `calc(0.5rem + ${depth * 0.75}rem)`;
}
