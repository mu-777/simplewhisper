// Drives the real app (debug build, real Rust side, real Whisper) the way a user does, and keeps
// the evidence. Used by .claude/skills/verify-app; read that skill before running.
//
//   node scripts/verify-app.mjs doctor                         # can this machine run a verification?
//   node scripts/verify-app.mjs run record retranscribe settings
//   node scripts/verify-app.mjs run ./my-journey.mjs --no-build --keep
//
// Windows only: it reaches the WebView2 page through its DevTools port (WKWebView on macOS has none).
// Each run uses a fresh folder (SIMPLEWHISPER_DIR, see src-tauri/src/lib.rs) for settings, models and
// history, and its own WebView2 profile, so it never touches the user's data and can run beside an
// installed copy. Evidence goes to test/verify/<run id>/ and survives cleanup.
import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { copyFile, link, mkdir, readdir, readFile, rm, stat, writeFile } from "node:fs/promises";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const exe = path.join(root, "src-tauri", "target", "debug", "simplewhisper.exe");
const assets = path.join(root, "test-assets");
const DEV_PORT = 1420; // devUrl in src-tauri/tauri.conf.json
const CDP_PORT = 9333;

// Settings for every run: no hotkey clash with an installed copy, no sounds, clipboard left alone,
// the Base model on CPU (the debug build has no GPU backend).
const SETTINGS = {
  hotkey: "CommandOrControl+Alt+Shift+F9",
  model: "base",
  use_gpu: false,
  language: "ja",
  vocabulary: "会議",
  sounds_enabled: false,
  auto_copy: false,
};

// A history entry recorded earlier and not transcribed yet (journey "retranscribe").
const SEED_ID = "20261201-000000-000";
const SEED_TEXT = "(検証用の音声。まだ認識していません)";

function portFree(port) {
  return new Promise((resolve) => {
    const s = net.createServer();
    s.once("error", () => resolve(false));
    s.listen(port, "127.0.0.1", () => s.close(() => resolve(true)));
  });
}

async function doctor() {
  const problems = [];
  if (process.platform !== "win32") problems.push("Windows only (macOS WKWebView has no DevTools port). Verify macOS by hand.");
  if (!(await portFree(DEV_PORT))) problems.push(`port ${DEV_PORT} is in use (pnpm tauri dev or another run?). Stop it first.`);
  if (!(await portFree(CDP_PORT))) problems.push(`port ${CDP_PORT} is in use (another verification run?).`);
  for (const f of ["ggml-base.bin", "ja-48k-stereo.wav"]) {
    if (!existsSync(path.join(assets, f))) problems.push(`test-assets/${f} is missing (see src-tauri/tests/e2e_transcribe.rs).`);
  }
  if (!existsSync(exe)) problems.push("no debug build yet: `run` builds it, or run `cargo build` in src-tauri.");
  return problems;
}

async function linkOrCopy(from, to) {
  try {
    await link(from, to);
  } catch {
    await copyFile(from, to);
  }
}

/** Length of a PCM WAV file in ms, from its fmt and data chunks. */
async function wavDurationMs(file) {
  const b = await readFile(file);
  let byteRate = 0;
  for (let i = 12; i + 8 <= b.length; ) {
    const id = b.toString("ascii", i, i + 4);
    const size = b.readUInt32LE(i + 4);
    if (id === "fmt ") byteRate = b.readUInt32LE(i + 16);
    if (id === "data") return byteRate ? Math.round((size / byteRate) * 1000) : 0;
    i += 8 + size + (size % 2);
  }
  return 0;
}

async function seed(dir) {
  await mkdir(path.join(dir, "config"), { recursive: true });
  await writeFile(path.join(dir, "config", "settings.json"), JSON.stringify(SETTINGS, null, 2));
  await mkdir(path.join(dir, "data", "models"), { recursive: true });
  await linkOrCopy(path.join(assets, "ggml-base.bin"), path.join(dir, "data", "models", "ggml-base.bin"));
  const entryDir = path.join(dir, "data", "history", SEED_ID);
  await mkdir(entryDir, { recursive: true });
  await copyFile(path.join(assets, "ja-48k-stereo.wav"), path.join(entryDir, "audio.wav"));
  const entry = {
    id: SEED_ID,
    created_at: "2026-12-01T00:00:00+09:00",
    duration_ms: await wavDurationMs(path.join(entryDir, "audio.wav")),
    device_name: "検証用",
    model: "",
    transcript: { segments: [], language: null },
    text: SEED_TEXT,
    processing_ms: 0,
    warning: null,
  };
  await writeFile(path.join(entryDir, "entry.json"), JSON.stringify(entry, null, 2));
}

async function waitFor(check, ms, what) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await check().catch(() => null);
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out after ${ms / 1000}s waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 250));
  }
}

const readJson = async (p) => JSON.parse(await readFile(p, "utf8"));

/** Built-in journeys. Each throws on failure; ctx.note() lines end up in the report. */
const journeys = {
  /** Record 3 s from the real default mic, stop, and check what was saved. */
  async record(ctx) {
    const { page } = ctx;
    const before = new Set(await readdir(ctx.historyDir));
    await page.getByRole("button", { name: "録音", exact: true }).click();
    await page.getByRole("button", { name: "録音開始" }).click();
    const stop = page.getByRole("button", { name: "停止して文字起こし" });
    await stop.waitFor({ timeout: 15000 });
    await page.waitForTimeout(3000);
    const device = (await page.locator(".rec-device").textContent())?.trim();
    ctx.note(`recording shows mic: ${device}`);
    if (!device || device === "🎤") throw new Error("recording view shows no mic name");
    if (await page.getByText("マイクから音声データが届いていません").count()) throw new Error("no audio data from the mic");
    await ctx.shot("recording");
    await stop.click();
    await page.locator(".result").waitFor({ timeout: 180000 });
    await ctx.shot("result");
    const added = (await readdir(ctx.historyDir)).filter((d) => !before.has(d));
    if (added.length !== 1) throw new Error(`expected 1 new history entry, found ${added.length}`);
    const dir = path.join(ctx.historyDir, added[0]);
    const entry = await readJson(path.join(dir, "entry.json"));
    const wav = await stat(path.join(dir, "audio.wav"));
    ctx.note(`saved ${added[0]}: ${entry.duration_ms} ms, audio.wav ${wav.size} bytes, processing ${JSON.stringify(entry.audio_processing)}`);
    ctx.note(entry.warning ? `warning: ${entry.warning}` : `text: ${entry.text}`);
    if (entry.duration_ms < 2500) throw new Error(`recording too short: ${entry.duration_ms} ms`);
    if (wav.size <= 44) throw new Error("audio.wav has no samples");
  },

  /** Re-transcribe the seeded Japanese clip with Base from the history screen. */
  async retranscribe(ctx) {
    const { page } = ctx;
    await page.getByRole("button", { name: "履歴", exact: true }).click();
    await page.locator(".history-item", { hasText: SEED_TEXT }).click();
    await page.getByLabel("再認識に使うモデル").selectOption("base");
    await page.getByRole("button", { name: "このモデルで認識し直す" }).click();
    const box = page.locator("textarea.result-text");
    await waitFor(async () => (await box.inputValue()).includes("会議"), 300000, "text with 会議 in the result box");
    await ctx.shot("retranscribed");
    const entry = await readJson(path.join(ctx.historyDir, SEED_ID, "entry.json"));
    ctx.note(`entry.json: model=${entry.model}, ${entry.transcript.segments.length} segments, ${entry.processing_ms} ms`);
    ctx.note(`text: ${entry.text}`);
    if (entry.model !== "base" || !entry.text.includes("会議") || entry.transcript.segments.length === 0) {
      throw new Error("entry.json was not updated with the new transcript");
    }
  },

  /** Turn a setting on, check it reached settings.json and survives a reload, then turn it off. */
  async settings(ctx) {
    const { page } = ctx;
    const label = "開始・終了の効果音を鳴らす";
    const file = path.join(ctx.dir, "config", "settings.json");
    await page.getByRole("button", { name: "設定", exact: true }).click();
    await page.getByLabel(label).check();
    await waitFor(async () => (await readJson(file)).sounds_enabled === true, 5000, "sounds_enabled=true in settings.json");
    await page.reload();
    await page.getByRole("button", { name: "設定", exact: true }).click();
    if (!(await page.getByLabel(label).isChecked())) throw new Error("setting was not kept after reload");
    await ctx.shot("settings");
    await page.getByLabel(label).uncheck();
    await waitFor(async () => (await readJson(file)).sounds_enabled === false, 5000, "sounds_enabled=false in settings.json");
    ctx.note("sounds_enabled went true -> settings.json -> reload -> false");
  },
};

async function run(args) {
  const build = !args.includes("--no-build");
  const keep = args.includes("--keep");
  const names = args.filter((a) => !a.startsWith("--"));
  if (names.length === 0) throw new Error(`name journeys: ${Object.keys(journeys).join(", ")}, or a .mjs file`);

  const runId = new Date().toISOString().replace(/[:.]/g, "-");
  const evidence = path.join(root, "test", "verify", runId);
  const dir = path.join(os.tmpdir(), `simplewhisper-verify-${runId}`);
  await mkdir(evidence, { recursive: true });
  const report = { runId, evidence, dir, journeys: [] };
  console.log(`evidence: ${evidence}\nscratch:  ${dir}`);

  if (build) {
    console.log("cargo build (debug)...");
    const r = spawnSync("cargo", ["build", "--manifest-path", path.join(root, "src-tauri", "Cargo.toml")], {
      encoding: "utf8",
      shell: true,
    });
    await writeFile(path.join(evidence, "build.log"), `${r.stdout}\n${r.stderr}`);
    if (r.status !== 0) throw new Error(`cargo build failed, see ${path.join(evidence, "build.log")}`);
  }
  const problems = await doctor();
  if (problems.length) throw new Error(`doctor:\n- ${problems.join("\n- ")}`);
  await seed(dir);

  const server = await createServer({ root, logLevel: "error", server: { port: DEV_PORT, strictPort: true } });
  await server.listen();
  const logPath = path.join(evidence, "app.log");
  const app = spawn(exe, [], {
    cwd: root,
    env: {
      ...process.env,
      SIMPLEWHISPER_DIR: dir,
      WEBVIEW2_USER_DATA_FOLDER: path.join(dir, "webview2"),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${CDP_PORT}`,
      RUST_BACKTRACE: "1",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const log = [];
  app.stdout.on("data", (d) => log.push(d));
  app.stderr.on("data", (d) => log.push(d));
  let browser;
  try {
    await waitFor(async () => (await fetch(`http://127.0.0.1:${CDP_PORT}/json/version`)).ok, 60000, "the WebView2 DevTools port");
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${CDP_PORT}`);
    const page = await waitFor(
      async () => browser.contexts().flatMap((c) => c.pages()).find((p) => p.url().startsWith(`http://localhost:${DEV_PORT}`)),
      30000,
      "the app page",
    );
    // Ready = settings loaded and the tabs drawn (App renders nothing before that).
    await page.getByRole("button", { name: "設定", exact: true }).waitFor({ timeout: 30000 });
    console.log(`app ready (pid ${app.pid})`);

    for (const name of names) {
      const notes = [];
      const shots = [];
      const ctx = {
        page,
        dir,
        historyDir: path.join(dir, "data", "history"),
        evidence,
        note: (s) => {
          notes.push(s);
          console.log(`  ${s}`);
        },
        shot: async (label) => {
          const base = path.join(evidence, `${path.basename(name, ".mjs")}-${label}`);
          await page.screenshot({ path: `${base}.png` });
          await writeFile(`${base}.aria.yml`, await page.locator("body").ariaSnapshot());
          shots.push(`${base}.png`);
        },
      };
      const fn = journeys[name] ?? (await import(pathToFileURL(path.resolve(name)).href)).default;
      if (typeof fn !== "function") throw new Error(`unknown journey: ${name}`);
      console.log(`- ${name}`);
      const started = Date.now();
      try {
        await fn(ctx);
        report.journeys.push({ name, ok: true, ms: Date.now() - started, notes, shots });
        console.log("  PASS");
      } catch (e) {
        await ctx.shot("failure").catch(() => {});
        report.journeys.push({ name, ok: false, ms: Date.now() - started, error: String(e?.message ?? e), notes, shots });
        console.log(`  FAIL: ${e?.message ?? e}`);
      }
      // Back to a neutral screen for the next journey.
      await page.reload().catch(() => {});
      await page.getByRole("button", { name: "設定", exact: true }).waitFor({ timeout: 30000 }).catch(() => {});
    }
  } finally {
    // Kill only what this run started: the app and its Whisper worker (process tree).
    await browser?.close().catch(() => {});
    spawnSync("taskkill", ["/PID", String(app.pid), "/T", "/F"], { stdio: "ignore" });
    await server.close();
    await writeFile(logPath, Buffer.concat(log));
    await writeFile(path.join(evidence, "report.json"), JSON.stringify(report, null, 2));
    if (keep) console.log(`kept scratch folder: ${dir}`);
    else await rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 }).catch(() => {});
  }
  const failed = report.journeys.filter((j) => !j.ok);
  console.log(`${report.journeys.length - failed.length}/${report.journeys.length} passed. report: ${path.join(evidence, "report.json")}`);
  return failed.length ? 1 : 0;
}

const [cmd, ...rest] = process.argv.slice(2);
if (cmd === "doctor") {
  const problems = await doctor();
  console.log(problems.length ? `not ready:\n- ${problems.join("\n- ")}` : "ready");
  process.exit(problems.length ? 1 : 0);
} else if (cmd === "run") {
  try {
    process.exit(await run(rest));
  } catch (e) {
    console.error(String(e?.message ?? e));
    process.exit(1);
  }
} else {
  console.error("usage: node scripts/verify-app.mjs doctor | run <journey|file.mjs>... [--no-build] [--keep]");
  process.exit(2);
}
