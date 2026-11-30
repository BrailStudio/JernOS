import { invoke } from "@tauri-apps/api/core";

export type AgentEvent =
  | { type: "token"; text: string }
  | { type: "tool_call"; name: string; args: unknown }
  | { type: "tool_result"; name: string; ok: boolean; output: string }
  | { type: "status"; text: string }
  | { type: "done" }
  | { type: "error"; message: string };

export type Approval = { id: string; tool: string; args: unknown; risk: string; summary?: string | null };
export type Mem = { total_mb: number; free_mb: number; used_pct: number };
export type ToolInfo = { name: string; description: string; risk: string };
export type AuditRow = { ts: number; tool: string; args: string; decision: string; result: string };
export type CloudProvider = {
  name: string;
  kind: string; // "openai" (any OpenAI-compatible API) or "anthropic"
  base_url: string;
  api_key: string;
  model: string;
  enabled: boolean;
};
export type EnvVar = { key: string; value: string };
export type McpServer = {
  name: string;
  command: string;
  args: string[];
  env: EnvVar[];
  url: string; // address of a server on the network (leave the program empty)
  headers: EnvVar[]; // for example Authorization: Bearer ...
  enabled: boolean;
};
export type ExtTool = { name: string; description: string; args: string; source: string };
export type McpTool = { name: string; description: string; schema: unknown };
export type PluginsInfo = {
  dir: string;
  errors: string[];
  plugins: { name: string; description: string; version: string; enabled: boolean; tools: { name: string; description: string }[] }[];
};
export type UpdateInfo = {
  current: string;
  latest: string;
  newer: boolean;
  page: string;
  notes: string;
  asset_name: string;
  asset_url: string;
};
export type Settings = {
  provider: string;
  ollama_url: string;
  ollama_model: string;
  keep_alive: string;
  num_ctx: number;
  cloud: CloudProvider[];
  preferred: string;
  stt_mode: string;
  stt_provider: string;
  stt_model: string;
  stt_language: string;
  whisper_path: string;
  whisper_model: string;
  wake_words: string;
  mcp_servers: McpServer[];
  plugins_dir: string;
  plugins_disabled: string[];
  key_names: string[];
  embed_mode: string;
  embed_model: string;
  embed_provider: string;
  auto_recall: boolean;
  recall_threshold: number;
  update_repo: string;
  update_check: boolean;
  browser_path: string;
  workspace: string;
  data_dir: string;
  setup_done: boolean;
  tool_policy: Record<string, string>;
};

export type FsEntry = { name: string; is_dir: boolean };

export type SetupOptions = {
  data_dir: string;
  ollama: boolean;
  ollama_model: string;
  embeddings: boolean;
  whisper: boolean;
  whisper_multilingual: boolean;
  desktop_shortcut: boolean;
  start_menu_shortcut: boolean;
  autostart: boolean;
};
export type SetupProgress = { step: string; text: string; percent: number | null };
export type NoteRow = { id: number; text: string; ts: number; indexed: boolean };
export type SetupResult = { ollama_model: string; embed_model: string; whisper_path: string; whisper_model: string; warnings: string[] };
export type UninstallOptions = { shortcuts: boolean; autostart: boolean; delete_components: boolean; uninstall_ollama: boolean };

export const api = {
  send: (text: string, coding: boolean) => invoke<void>("send_message", { text, coding }),
  resolve: (id: string, allow: boolean) => invoke<void>("resolve_approval", { id, allow }),
  clear: (coding: boolean) => invoke<void>("clear_chat", { coding }),
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  mem: () => invoke<Mem>("mem_status"),
  tools: () => invoke<ToolInfo[]>("list_tools"),
  audit: (limit: number) => invoke<AuditRow[]>("audit_log", { limit }),
  unload: () => invoke<void>("unload_model"),
  transcribe: (wavB64: string, wake = false) => invoke<string>("transcribe", { wavB64, wake }),
  showWindow: () => invoke<void>("show_window"),
  // setup wizard
  defaultDataDir: () => invoke<string>("default_data_dir"),
  runSetup: (opts: SetupOptions) => invoke<SetupResult>("run_setup", { opts }),
  runUninstall: (opts: UninstallOptions) => invoke<string[]>("run_uninstall", { opts }),
  openUninstaller: () => invoke<void>("open_uninstaller"),
  // Cowork editor (paths are relative to the project folder)
  fsList: (path: string) => invoke<FsEntry[]>("fs_list", { path }),
  fsRead: (path: string) => invoke<string>("fs_read", { path }),
  fsWrite: (path: string, content: string) => invoke<void>("fs_write", { path, content }),
  fsCreate: (path: string, isDir: boolean) => invoke<void>("fs_create", { path, isDir }),
  fsTrash: (path: string) => invoke<string>("fs_trash", { path }),
  runCommand: (command: string) => invoke<string>("run_command", { command }),
  openVscode: () => invoke<void>("open_in_vscode"),
  stop: () => invoke<void>("stop_run"),
  updateCheck: () => invoke<UpdateInfo>("update_check"),
  updateInstall: (url: string) => invoke<void>("update_install", { url }),
  // plugins, tool servers (MCP), secret store
  extTools: () => invoke<ExtTool[]>("list_ext_tools"),
  pluginsInfo: () => invoke<PluginsInfo>("plugins_info"),
  pluginsReload: () => invoke<PluginsInfo>("plugins_reload"),
  pluginsInstall: (path: string) => invoke<string>("plugins_install", { path }),
  pluginsExample: () => invoke<void>("plugins_example"),
  pluginsOpenFolder: () => invoke<void>("plugins_open_folder"),
  mcpRefresh: (name: string) => invoke<McpTool[]>("mcp_refresh", { name }),
  mcpStop: (name: string) => invoke<void>("mcp_stop", { name }),
  secretsStatus: () => invoke<{ available: boolean; store: string }>("secrets_status"),
  // memory notes
  notesList: (query: string | null, limit: number) => invoke<NoteRow[]>("notes_list", { query, limit }),
  notesAdd: (text: string) => invoke<string>("notes_add", { text }),
  notesDelete: (id: number) => invoke<void>("notes_delete", { id }),
  notesReindex: () => invoke<{ indexed: number; remaining: number }>("notes_reindex"),
  // git panel and one-shot questions
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  git: (op: string, args: Record<string, unknown> = {}) => invoke<any>("git_cmd", { op, args }),
  askOnce: (system: string, prompt: string) => invoke<string>("ask_once", { system, prompt }),
  // terminal
  termOpen: (cols: number, rows: number, shell: string) => invoke<void>("term_open", { cols, rows, shell }),
  termWrite: (data: string) => invoke<void>("term_write", { data }),
  termResize: (cols: number, rows: number) => invoke<void>("term_resize", { cols, rows }),
  termClose: () => invoke<void>("term_close"),
};
