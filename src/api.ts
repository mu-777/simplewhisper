// Types and wrappers mirroring the Rust commands/events (src-tauri/src/commands.rs, session.rs).
import { invoke } from "@tauri-apps/api/core";

export type RecordMode = "toggle" | "hold";

export interface Settings {
  hotkey: string;
  record_mode: RecordMode;
  input_device: string | null;
  voice_processing: boolean;
  language: string;
  model: string;
  use_gpu: boolean;
  live_enabled: boolean;
  live_model: string;
  vocabulary: string;
  sounds_enabled: boolean;
  auto_copy: boolean;
  segment_newlines: boolean;
  silence_warning_secs: number;
  silence_threshold_db: number;
}

export interface Segment {
  start_ms: number;
  end_ms: number;
  text: string;
  speaker: string | null;
}

export interface Transcript {
  segments: Segment[];
  language: string | null;
}

/** How the OS processed the recording (src-tauri/src/audio/capture.rs). */
export interface Processing {
  voice: boolean;
  effects: string[];
  note: string | null;
}

export interface HistoryEntry {
  id: string;
  created_at: string;
  duration_ms: number;
  device_name: string;
  audio_processing: Processing;
  model: string;
  transcript: Transcript;
  text: string;
  processing_ms: number;
  warning: string | null;
}

export type Status =
  | { state: "idle" }
  | { state: "starting" }
  | { state: "recording"; device_name: string; sample_rate: number; processing: Processing; live: boolean; paused: boolean }
  | { state: "transcribing"; duration_ms: number; model: string }
  | { state: "done"; entry: HistoryEntry }
  | { state: "cancelled"; reason: string | null }
  | { state: "error"; message: string; entry_id: string | null };

export interface LevelEvent {
  elapsed_ms: number;
  rms_db: number;
  peak_db: number;
  clipping: boolean;
  silent_ms: number;
  voiced_ms: number;
  no_data: boolean;
  device_error: string | null;
  wave: number;
}

export interface LiveEvent {
  committed: string;
  tentative: string;
}

export interface InputDevice {
  id: string;
  name: string;
  is_default: boolean;
}

export interface ModelStatus {
  id: string;
  label: string;
  file: string;
  size_mb: number;
  note: string;
  downloaded: boolean;
}

export interface DownloadEvent {
  id: string;
  downloaded: number;
  total: number | null;
  done: boolean;
  error: string | null;
}

export interface BackendInfo {
  gpu_backends: string[];
  gpu_devices: string[];
  whisper_version: string;
  app_version: string;
  build_id: string | null;
  system_info: string;
}

export type View = "recorder" | "history" | "settings";

export const EVENTS = {
  status: "status",
  level: "audio-level",
  live: "live-text",
  download: "model-download",
  navigate: "navigate",
} as const;

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<Settings>("set_settings", { settings }),
  getStatus: () => invoke<Status>("get_status"),
  startRecording: () => invoke<void>("start_recording"),
  stopRecording: () => invoke<void>("stop_recording"),
  pauseRecording: (paused: boolean) => invoke<void>("pause_recording", { paused }),
  cancelRecording: () => invoke<void>("cancel_recording"),
  listInputDevices: () => invoke<InputDevice[]>("list_input_devices"),
  listModels: () => invoke<ModelStatus[]>("list_models"),
  downloadModel: (id: string) => invoke<void>("download_model", { id }),
  cancelDownload: (id: string) => invoke<void>("cancel_download", { id }),
  deleteModel: (id: string) => invoke<void>("delete_model", { id }),
  backendInfo: () => invoke<BackendInfo>("backend_info"),
  listHistory: () => invoke<HistoryEntry[]>("list_history"),
  getHistory: (id: string) => invoke<HistoryEntry>("get_history", { id }),
  updateHistoryText: (id: string, text: string) => invoke<HistoryEntry>("update_history_text", { id, text }),
  deleteHistory: (id: string) => invoke<void>("delete_history", { id }),
  retranscribe: (id: string, model: string) => invoke<void>("retranscribe", { id, model }),
  getAudio: (id: string) => invoke<ArrayBuffer>("get_audio", { id }),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  saveText: (path: string, text: string) => invoke<void>("save_text", { path, text }),
  exportAudio: (id: string, path: string) => invoke<void>("export_audio", { id, path }),
  hideWindow: () => invoke<void>("hide_window"),
};

/** Hotkey string for display ("CommandOrControl" becomes Ctrl or Cmd). */
export function hotkeyLabel(hotkey: string): string {
  const isMac = navigator.userAgent.includes("Mac");
  return hotkey.replace("CommandOrControl", isMac ? "Cmd" : "Ctrl");
}

export function formatDuration(ms: number): string {
  const total = Math.floor(ms / 1000);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${s.toString().padStart(2, "0")}`;
}

/**
 * Plain text of a transcript, as the backend builds it (Transcript::text in
 * src-tauri/src/transcribe/mod.rs; keep the two in step). With `newlines`, one segment per line;
 * otherwise segments are joined, with a space only between two Latin-script words.
 */
export function transcriptText(segments: Segment[], newlines: boolean): string {
  const parts = segments.map((s) => s.text.trim()).filter((t) => t !== "");
  if (newlines) return parts.join("\n");
  let out = "";
  for (const part of parts) {
    const last = out.slice(-1);
    if (last && (/[A-Za-z0-9]/.test(last) || ".,!?;:".includes(last)) && /^[A-Za-z0-9]/.test(part)) out += " ";
    out += part;
  }
  return out;
}

/** "音声処理: ノイズ抑制・…" when the OS speech pipeline recorded, otherwise null. */
export function processingLabel(p: Processing): string | null {
  if (!p.voice) return null;
  return `音声処理: ${p.effects.length > 0 ? p.effects.join("・") : "OS の音声認識向け"}`;
}

export function errorMessage(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
