/** Thin `fetch` layer for the daemon API: attaches the token and turns HTTP
 * failures into `Error` messages the server wrote in prose. */

const token =
  typeof location === "undefined" ? "" : (new URLSearchParams(location.search).get("token") ?? "");

/** Append `?token=` when the daemon was started with one. */
export function withToken(path: string, value: string): string {
  if (value === "") return path;
  return `${path}${path.includes("?") ? "&" : "?"}token=${encodeURIComponent(value)}`;
}

/** A URL for an artifact output. `stamp` cache-busts a re-generated file that
 * keeps its URL: `<img src>` and `<iframe src>` bypass `fetch` revalidation. */
export function artifactUrl(
  kind: "source" | "file",
  name: string,
  path = "",
  stamp: string | number = "",
): string {
  const base = `/api/artifacts/${encodeURIComponent(name)}`;
  if (kind === "source") return withToken(`${base}/source`, token);
  const segments = path
    .split("/")
    .map(encodeURIComponent)
    .join("/");
  const url = `${base}/file/${segments}`;
  return withToken(stamp === "" ? url : `${url}?v=${stamp}`, token);
}

/** A URL for the whole shelf as a zip bundle, or as a standalone report. */
export function exportUrl(kind: "bundle" | "report"): string {
  return withToken(`/api/export/${kind}`, token);
}

/** An HTTP failure that kept its status, so a caller can tell 409 from 500. */
export class HttpError extends Error {
  readonly status: number;

  constructor(message: string, status: number) {
    super(message);
    this.status = status;
  }
}

async function failure(response: Response): Promise<string> {
  const text = (await response.text()).trim();
  if (text !== "") return text;
  return `Request failed: ${response.status} ${response.statusText}`.trim();
}

export async function getJson<T>(path: string): Promise<T> {
  const response = await fetch(withToken(path, token));
  if (!response.ok) throw new Error(await failure(response));
  return (await response.json()) as T;
}

export async function postJson<T>(path: string, body: unknown = {}): Promise<T> {
  const response = await fetch(withToken(path, token), {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new Error(await failure(response));
  // Routes that change state without saying anything answer 200 or 204 with
  // an empty body, and `JSON.parse("")` swallows the whole call.
  const text = await response.text();
  return (text === "" ? undefined : JSON.parse(text)) as T;
}

/** `If-Match` names the version the buffer was based on; the daemon refuses a
 * stale one with 409 and the current file it holds. */
export async function putJson<T>(
  path: string,
  body: unknown,
  ifMatch: string,
): Promise<T> {
  const response = await fetch(withToken(path, token), {
    method: "PUT",
    headers: { "content-type": "application/json", "if-match": ifMatch },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new HttpError(await failure(response), response.status);
  const text = await response.text();
  return (text === "" ? undefined : JSON.parse(text)) as T;
}

export async function deleteRequest(path: string): Promise<void> {
  const response = await fetch(withToken(path, token), { method: "DELETE" });
  if (!response.ok) throw new Error(await failure(response));
}

export async function getText(path: string): Promise<string> {
  const response = await fetch(withToken(path, token));
  if (!response.ok) throw new Error(await failure(response));
  return await response.text();
}

/** Normalize anything thrown into a line of prose for the page. */
export function toMessage(error: unknown): string {
  if (error instanceof Error && error.message !== "") return error.message;
  if (typeof error === "string" && error !== "") return error;
  return "Something went wrong.";
}
