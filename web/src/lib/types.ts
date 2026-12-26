export type Access = "read_only" | "accept_all" | "yolo" | "unchecked";

export const ACCESS_LABELS: ReadonlyArray<{ value: Access; label: string }> = [
  { value: "read_only", label: "read only" },
  { value: "accept_all", label: "project only" },
  { value: "yolo", label: "yolo" },
  { value: "unchecked", label: "no checks" },
];

export interface ProjectView {
  id: string;
  root: string;
  artifacts: string;
  running: boolean;
}

/** One conversation of the current project, as the sidebar lists it. */
export interface SessionView {
  id: string;
  title: string;
  /** Unix seconds of the last turn in it. */
  updated: number;
  active: boolean;
}

export interface StateView {
  current: string;
  projects: ProjectView[];
  home: string | null;
  session: string | null;
  sessions: SessionView[];
  access: Access;
  running: boolean;
  turn: number;
  stream: string;
  stderr: string;
  error: string | null;
  /** Bumped when a watched source file changes under the editor. */
  edits: EditsView;
}

/** How often the current project's LaTeX sources changed, and when. */
export interface EditsView {
  rev: number;
  changed_at: number;
}

export interface Entry {
  role: "user" | "assistant" | "tool_call" | "tool_result" | "system" | string;
  text: string;
  tool: string | null;
}

export interface TranscriptView {
  entries: Entry[];
  session: string | null;
  model: string;
  cost: number;
  input_tokens: number;
  output_tokens: number;
  error: string | null;
}

export type OutputKind = "image" | "html" | "pdf" | "text" | "other";

export interface OutputFile {
  path: string;
  size: number;
  kind: OutputKind;
}

export interface Artifact {
  name: string;
  has_script: boolean;
  /** True when the artifact holds a `.tex` the editor can open and compile. */
  tex: boolean;
  outputs: OutputFile[];
  updated: number;
  /** Artifacts its `artifact.json` manifest declares it reads from. */
  depends_on: string[];
  /** The newest run that created or rewrote it; `null` before any run. */
  last_turn: number | null;
}

/** One run in the project's history: a prompt or a Regenerate. */
export interface Turn {
  n: number;
  kind: "prompt" | "regenerate" | string;
  prompt: string;
  session: string | null;
  access: Access;
  started: number;
  finished: number;
  ok: boolean;
  code: number | null;
  error: string | null;
  /** Artifacts the run created or rewrote. */
  artifacts: string[];
}

/** One row of the project tree the floating explorer lists. */
export interface FileEntry {
  path: string;
  name: string;
  dir: boolean;
  size: number;
}

/** A file's text plus the version it is; a save quotes `hash` back. */
export interface FileText {
  path: string;
  mtime: number;
  hash: string;
  text: string;
}

/** An editable file inside an artifact, as the editor's file list shows it. */
export interface SourceFile {
  path: string;
  size: number;
  /** Unix milliseconds. */
  mtime: number;
  /** Content version; a write has to quote it back. */
  hash: string;
}

/** A source file's text plus the version it is. */
export interface SourceText {
  path: string;
  mtime: number;
  hash: string;
  text: string;
}

export interface Diagnostic {
  path: string | null;
  line: number | null;
  severity: "error" | "warning" | string;
  message: string;
}

export interface CompileView {
  job: number;
  state: "running" | "ok" | "failed" | string;
  ok: boolean;
  log: string;
  diagnostics: Diagnostic[];
  /** Path of the PDF inside `outputs/`, once the run succeeded. */
  pdf: string | null;
  finished: number;
}

/** The LaTeX engine the daemon will shell out to; `null` when it has none. */
export interface EngineView {
  name: string;
  version: string;
}

/** One provider the settings dialog can pick a key for. */
export interface ProviderView {
  name: string;
  custom: boolean;
  env_var: string | null;
  base_url: string | null;
  needs_key: boolean;
  has_key: boolean;
  stored_key: boolean;
}

export interface ProvidersView {
  /** Provider and model a turn will ask, config defaults included. */
  active: string;
  model: string;
  /** True while the daemon overrides zerostack's own config file. */
  overridden: boolean;
  config_file: string | null;
  providers: ProviderView[];
}

/** One environment variable of an MCP server; a secret's value is never sent. */
export interface McpVarView {
  key: string;
  hint: string;
  secret: boolean;
  /** The value in use, empty for a secret. */
  value: string;
  /** True while a value is set, a stored secret included. */
  set: boolean;
}

/** One MCP server the settings dialog can set up and switch on. */
export interface McpServerView {
  name: string;
  title: string;
  /** One phrase, for the row. */
  summary: string;
  /** How to get an account, a login or a local service working, when needed. */
  setup: string | null;
  docs: string;
  kind: "stdio" | "http";
  /** What to run once to get the server, when it is not just a URL. */
  install: string | null;
  enabled: boolean;
  /** The command line or URL a turn will use, defaults filled in. */
  target: string;
  default_target: string;
  /** True when the program a stdio command line starts is on PATH. */
  installed: boolean;
  oauth: boolean;
  logged_in: boolean;
  vars: McpVarView[];
}

export interface McpView {
  servers: McpServerView[];
  /** The config file OAuth servers are written to, when there is a TOML one. */
  config_file: string | null;
}

export interface RegenerateOutput {
  ok: boolean;
  code: number | null;
  log: string;
}
