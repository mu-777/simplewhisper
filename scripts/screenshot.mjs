// Screenshots of the UI for review, without the Rust side.
//
//   pnpm screenshot                 # every scenario
//   pnpm screenshot result settings # only these
//   pnpm screenshot --dark          # dark color scheme
//
// Starts Vite, opens the app in Edge (or Chrome) through playwright-core, and replaces Tauri's IPC
// with the mock below so every screen can be shown with sample data. Images go to test/screenshots/
// (<scenario>.png, overwritten; images of scenarios not run are kept).
// Native parts (tray menu, OS dialogs) are not covered: check those in the real app.
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const outDir = path.join(root, "test", "screenshots");
// Same size as the app window (src-tauri/tauri.conf.json).
const WINDOW = { width: 560, height: 600 };

const settings = {
  hotkey: "CommandOrControl+Shift+Space",
  record_mode: "toggle",
  input_device: null,
  voice_processing: true,
  language: "ja",
  model: "small",
  use_gpu: true,
  live_enabled: false,
  live_model: "base",
  vocabulary: "山田太郎\n株式会社サンプル\nKubernetes",
  sounds_enabled: true,
  auto_copy: true,
  segment_newlines: false,
  silence_warning_secs: 3,
  silence_threshold_db: -50,
};

const processing = { voice: true, effects: ["ビームフォーミング", "ノイズ抑制", "自動音量調整", "エコー除去"], note: null };

const segments = [
  { start_ms: 0, end_ms: 3200, text: " 今日は音声入力のテストをしています。", speaker: null },
  { start_ms: 3200, end_ms: 6100, text: " 明日の会議は午後3時からです。", speaker: null },
  { start_ms: 6100, end_ms: 9400, text: " 資料は共有フォルダに置いておきます。", speaker: null },
];

const entry = {
  id: "20261211-101500-000",
  created_at: "2026-12-11T10:15:00+09:00",
  duration_ms: 9400,
  device_name: "マイク配列 (Realtek High Definition Audio(SST))",
  audio_processing: processing,
  model: "small",
  transcript: { segments, language: "ja" },
  text: segments.map((s) => s.text.trim()).join(""),
  processing_ms: 4200,
  warning: null,
};

const fixtures = {
  settings,
  devices: [{ id: "wasapi:{0.0.1.00000000}.{mic}", name: entry.device_name, is_default: true }],
  models: [
    { id: "base", label: "Base", file: "ggml-base.bin", size_mb: 142, note: "軽い", downloaded: true },
    { id: "small", label: "Small", file: "ggml-small.bin", size_mb: 466, note: "標準", downloaded: true },
    { id: "medium", label: "Medium", file: "ggml-medium.bin", size_mb: 1500, note: "高精度", downloaded: false },
  ],
  backend: {
    gpu_backends: ["Vulkan"],
    gpu_devices: ["Intel(R) UHD Graphics 620"],
    whisper_version: "1.8.2",
    app_version: "0.1.0",
    build_id: "local",
    system_info: "AVX = 1 | AVX2 = 1 | ...",
  },
  history: [entry, { ...entry, id: "20261211-093000-000", created_at: "2026-12-11T09:30:00+09:00", text: "昨日の議事録を共有します。" }],
};

const recording = { state: "recording", device_name: entry.device_name, sample_rate: 16000, processing, live: false, paused: false };

/** Each scenario: initial status, optional settings overrides, steps run before the shot. */
const scenarios = {
  idle: { status: { state: "idle" } },
  recording: {
    status: recording,
    steps: async (page) => {
      for (let i = 0; i < 80; i++) {
        // `wave` is the block's peak amplitude (0..1), the meter's levels are dBFS.
        const wave = i < 10 ? 0.002 : 0.05 + 0.35 * Math.abs(Math.sin(i / 3)) * Math.random();
        const db = 20 * Math.log10(wave);
        await page.evaluate(
          ([i, wave, db]) =>
            window.__mock.emit("audio-level", {
              elapsed_ms: i * 100,
              rms_db: db - 8,
              peak_db: db,
              clipping: false,
              silent_ms: 0,
              voiced_ms: i * 100,
              no_data: false,
              device_error: null,
              wave,
            }),
          [i, wave, db],
        );
      }
    },
  },
  "recording-paused": {
    status: recording,
    steps: async (page) => {
      await scenarios.recording.steps(page);
      await page.evaluate((status) => window.__mock.emit("status", status), { ...recording, paused: true });
    },
  },
  "recording-fallback": {
    status: {
      ...recording,
      sample_rate: 48000,
      processing: { voice: false, effects: [], note: "OS の音声処理を使えなかったため、処理なしで録音しています(マイクを開けません)" },
    },
  },
  result: { status: { state: "done", entry } },
  "result-newlines": {
    status: { state: "done", entry },
    steps: async (page) => page.getByLabel("区間ごとに改行する").check(),
  },
  settings: {
    status: { state: "idle" },
    height: 1500,
    steps: async (page) => page.getByRole("button", { name: "設定", exact: true }).click(),
  },
  history: {
    status: { state: "idle" },
    steps: async (page) => {
      await page.getByRole("button", { name: "履歴", exact: true }).click();
      await page.locator(".history-item").first().click();
    },
  },
};

/** Runs in the page before the app: stands in for Tauri's IPC. */
function installMock({ fixtures, status }) {
  const state = structuredClone({ ...fixtures, status });
  const listeners = {};
  const callbacks = {};
  let nextId = 1;

  function silentWav() {
    const n = 1600;
    const buf = new ArrayBuffer(44 + n * 2);
    const v = new DataView(buf);
    const text = (o, s) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
    text(0, "RIFF");
    v.setUint32(4, 36 + n * 2, true);
    text(8, "WAVEfmt ");
    v.setUint32(16, 16, true);
    v.setUint16(20, 1, true);
    v.setUint16(22, 1, true);
    v.setUint32(24, 16000, true);
    v.setUint32(28, 32000, true);
    v.setUint16(32, 2, true);
    v.setUint16(34, 16, true);
    text(36, "data");
    v.setUint32(40, n * 2, true);
    return buf;
  }

  const handlers = {
    get_settings: () => state.settings,
    set_settings: ({ settings }) => (state.settings = settings),
    get_status: () => state.status,
    list_input_devices: () => state.devices,
    list_models: () => state.models,
    backend_info: () => state.backend,
    list_history: () => state.history,
    get_history: ({ id }) => state.history.find((e) => e.id === id),
    update_history_text: ({ id, text }) => {
      const e = state.history.find((x) => x.id === id) ?? state.status.entry;
      e.text = text;
      return e;
    },
    get_audio: () => silentWav(),
    "plugin:event|listen": ({ event, handler }) => {
      (listeners[event] ??= []).push(handler);
      return nextId++;
    },
  };

  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback(cb) {
      const id = nextId++;
      callbacks[id] = cb;
      return id;
    },
    unregisterCallback(id) {
      delete callbacks[id];
    },
    convertFileSrc: (p) => p,
    invoke: async (cmd, args) => (handlers[cmd] ? handlers[cmd](args ?? {}) : null),
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__mock = {
    emit(event, payload) {
      for (const id of listeners[event] ?? []) callbacks[id]?.({ event, id, payload });
    },
  };
}

async function launchBrowser() {
  for (const channel of ["msedge", "chrome"]) {
    try {
      return await chromium.launch({ channel });
    } catch {}
  }
  throw new Error("Edge か Chrome が必要です");
}

const args = process.argv.slice(2);
const dark = args.includes("--dark");
const names = args.filter((a) => !a.startsWith("--"));
const unknown = names.filter((n) => !scenarios[n]);
if (unknown.length > 0) {
  console.error(`unknown scenario: ${unknown.join(", ")}\navailable: ${Object.keys(scenarios).join(", ")}`);
  process.exit(1);
}

const server = await createServer({ root, logLevel: "error", server: { port: 1430, strictPort: false } });
await server.listen();
const url = server.resolvedUrls.local[0];
const browser = await launchBrowser();
try {
  await mkdir(outDir, { recursive: true });
  for (const name of names.length > 0 ? names : Object.keys(scenarios)) {
    const sc = scenarios[name];
    const page = await browser.newPage({
      viewport: { width: WINDOW.width, height: sc.height ?? WINDOW.height },
      colorScheme: dark ? "dark" : "light",
      locale: "ja-JP",
    });
    page.on("dialog", (d) => d.accept());
    page.on("pageerror", (e) => console.error(`[${name}] ${e.message}`));
    await page.addInitScript(installMock, { fixtures, status: sc.status });
    await page.goto(url);
    await page.locator(".app").waitFor();
    if (sc.steps) await sc.steps(page);
    await page.waitForTimeout(300);
    const file = path.join(outDir, `${name}${dark ? "-dark" : ""}.png`);
    await page.screenshot({ path: file });
    console.log(file);
    await page.close();
  }
} finally {
  await browser.close();
  await server.close();
}
