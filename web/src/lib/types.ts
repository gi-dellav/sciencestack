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
  outputs: OutputFile[];
  updated: number;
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

export interface RegenerateOutput {
  ok: boolean;
  code: number | null;
  log: string;
}
