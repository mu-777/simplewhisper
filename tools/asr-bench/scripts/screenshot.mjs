// Screenshots of the ASR Bench UI against a running server (uv run python -m asr_bench).
//
//   node tools/asr-bench/scripts/screenshot.mjs            # every scenario
//   node tools/asr-bench/scripts/screenshot.mjs live       # only these
//
// Uses playwright-core from the repository's node_modules and Edge (or Chrome). Images go to
// tools/asr-bench/data/screenshots/. "batch" and "realtime-result" open the newest saved result
// (ASR_BENCH_RESULT=<id> picks the batch result);
// "live" starts a two-pass run on the longest clip and shoots it mid-way.
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const here = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.join(here, "..", "data", "screenshots");
const base = process.env.ASR_BENCH_URL ?? "http://127.0.0.1:8765/";

async function openNewest(page, kind) {
  await page.click("#tabs button[data-tab=history]");
  await page.waitForSelector(".hist-item");
  const id = process.env.ASR_BENCH_RESULT;
  const items = page.locator(".hist-item", { hasText: kind === "batch" ? "バッチ" : "リアルタイム" });
  await (id && kind === "batch" ? page.locator(`[data-open="${id}"]`) : items.first().locator("[data-open]")).click();
  await page.waitForTimeout(800);
}

const scenarios = {
  batch: (page) => openNewest(page, "batch"),
  "realtime-result": (page) => openNewest(page, "realtime"),
  "batch-pickers": async () => {},
  "realtime-config": async (page) => {
    await page.click("#tabs button[data-tab=realtime]");
    await page.selectOption("#rt-strategy", "two_pass");
  },
  clips: (page) => page.click("#tabs button[data-tab=clips]"),
  models: (page) => page.click("#tabs button[data-tab=models]"),
  live: async (page) => {
    await page.click("#tabs button[data-tab=realtime]");
    await page.selectOption("#rt-strategy", "two_pass");
    const longest = await page.$$eval(
      "#rt-clip option",
      (os) => os.map((o) => [o.value, Number(o.textContent.match(/([\d.]+) 秒/)?.[1] ?? 0)]).sort((a, b) => b[1] - a[1])[0][0],
    );
    await page.selectOption("#rt-clip", longest);
    await page.click("#rt-start");
    await page.waitForSelector("#rt-stop:not([disabled])", { timeout: 120_000 });
    await page.waitForTimeout(15_000);
    await page.evaluate(() => window.scrollTo(0, 0));
  },
};

async function launchBrowser() {
  for (const channel of ["msedge", "chrome"]) {
    try {
      return await chromium.launch({ channel });
    } catch {}
  }
  throw new Error("Edge も Chrome も見つからない");
}

const names = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(scenarios);
await mkdir(outDir, { recursive: true });
const browser = await launchBrowser();
for (const name of names) {
  const page = await browser.newPage({ viewport: { width: 1360, height: 900 } });
  await page.goto(base);
  await page.waitForSelector("#batch-models label");
  await scenarios[name](page);
  const file = path.join(outDir, `${name}.png`);
  await page.screenshot({ path: file, fullPage: name !== "live" });
  console.log(file);
  if (name === "live") await page.click("#rt-stop").catch(() => {});
  await page.waitForTimeout(name === "live" ? 3000 : 0);
  await page.close();
}
await browser.close();
