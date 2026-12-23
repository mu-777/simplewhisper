// ASR Bench UI. No build step: plain ES module talking to the local Python server.

const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

async function api(path, opts = {}) {
  const r = await fetch(path, opts);
  if (!r.ok) {
    const body = await r.json().catch(() => ({ detail: r.statusText }));
    throw new Error(body.detail || r.statusText);
  }
  return r.json();
}
const post = (path, body) =>
  api(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });

const fmtS = (s) => (s == null ? "—" : s < 10 ? `${s.toFixed(2)} s` : `${s.toFixed(1)} s`);
const fmtMB = (b) => (b ? `${Math.round(b / 1048576)} MB` : "—");
const fmtPct = (x) => (x == null ? "—" : `${(x * 100).toFixed(1)}%`);
const cerClass = (c) => (c == null ? "" : c < 0.08 ? "cer-good" : c < 0.2 ? "cer-mid" : "cer-bad");
const ENGINE_LABEL = { whisper_cpp: "whisper.cpp(アプリ)", sherpa: "sherpa-onnx", kanaria: "ONNX Runtime" };
const store = {
  get: (k, d) => {
    try {
      return JSON.parse(localStorage.getItem(`asr-bench:${k}`)) ?? d;
    } catch {
      return d;
    }
  },
  set: (k, v) => localStorage.setItem(`asr-bench:${k}`, JSON.stringify(v)),
};

const state = { system: null, models: [], clips: [], strategies: [] };

// ---------------------------------------------------------------- tabs
for (const b of $$("#tabs button")) {
  b.addEventListener("click", () => showTab(b.dataset.tab));
}
function showTab(name) {
  for (const b of $$("#tabs button")) b.classList.toggle("active", b.dataset.tab === name);
  for (const t of $$(".tab")) t.classList.toggle("active", t.id === `tab-${name}`);
  if (name === "history") renderHistory();
  if (name === "models") refreshModels();
}

// ---------------------------------------------------------------- shared option forms
function optionsForm(el, key, defaults) {
  const saved = { ...defaults, ...store.get(key, {}) };
  const workers = state.system?.workers ?? [];
  const workerOptions = workers
    .map(
      (w) =>
        `<option value="${esc(w.exe)}" ${w.exe === saved.worker_exe ? "selected" : ""}>${esc(shortExe(w.exe))}(${esc(w.gpu_backends.join(", ") || "CPU のみ")})</option>`,
    )
    .join("");
  el.innerHTML = `
    <div class="row"><label>スレッド数</label><input type="number" min="1" max="64" data-opt="threads" value="${saved.threads}"></div>
    <div class="row"><label>区切る長さの上限(秒)</label><input type="number" min="0" max="600" step="1" data-opt="max_seconds" value="${saved.max_seconds ?? 0}">
      <small>長い音声を静かな所で切ってから渡す。0 = モデルごとの既定(Whisper は切らない、短い発話向けのモデルは 8 秒)</small></div>
    <div class="row checkrow"><label><input type="checkbox" data-opt="use_gpu" ${saved.use_gpu ? "checked" : ""}> Whisper で GPU を使う</label></div>
    <div class="row checkrow"><label>Whisper のワーカー(アプリのビルド)</label>
      <select data-opt="worker_exe">${workerOptions || '<option value="">見つからない(pnpm tauri dev でビルドする)</option>'}</select></div>`;
  el.addEventListener("change", () => store.set(key, readOptions(el)));
}
function readOptions(el) {
  const o = { language: "ja" };
  for (const i of $$("[data-opt]", el)) {
    o[i.dataset.opt] = i.type === "checkbox" ? i.checked : i.type === "number" ? Number(i.value) : i.value;
  }
  return o;
}
function shortExe(p) {
  const m = p.replace(/\\/g, "/").match(/([^/]+\/[^/]+)\/[^/]+$/);
  return m ? m[1] : p;
}
// Lightness at a glance: speed and memory measured on this PC (newest batch run), else the download size.
const speedText = (m) => (m.measured ? `${(1 / m.measured.rtf).toFixed(1)}倍速${m.measured.use_gpu ? "(GPU)" : ""}` : "速さ未計測");
const memText = (m) => (m.measured?.peak_mem ? `メモリ ${fmtMB(m.measured.peak_mem)}` : `DL ${m.size_mb} MB`);
function modelOptions(selected) {
  return state.models
    .map(
      (m) =>
        `<option value="${m.id}" ${m.id === selected ? "selected" : ""} ${m.installed ? "" : "disabled"}>${esc(m.label)}${
          m.installed ? `  — ${esc(m.languages)} · ${speedText(m)} · ${memText(m)}` : "(未ダウンロード)"
        }</option>`,
    )
    .join("");
}

// ---------------------------------------------------------------- system / models
async function loadSystem() {
  state.system = await api("/api/system");
  const s = state.system;
  const w = s.workers.find((x) => x.exe === s.default_worker);
  $("#system").innerHTML = `${esc(s.cpu)} · ${s.cores_physical} コア / ${s.cores_logical} スレッド · ${fmtMB(s.memory)}<br>Whisper: ${
    w
      ? `${esc(shortExe(w.exe))}(${esc(w.gpu_backends.join(", ") || "CPU")}${w.gpu_devices.length ? ` · ${esc(w.gpu_devices.join(", "))}` : ""})`
      : "アプリのビルドなし"
  }`;
}

let modelPoll = null;
async function refreshModels() {
  state.models = await api("/api/models");
  $("#model-list").innerHTML = state.models
    .map((m) => {
      let status;
      if (m.progress && m.progress.stage !== "error") {
        const pct = m.progress.total ? (100 * m.progress.done) / m.progress.total : 0;
        status = `${m.progress.stage === "extracting" ? "展開中…" : `${pct.toFixed(0)}%`}<div class="mini-bar"><div style="width:${pct}%"></div></div>`;
      } else if (m.installed) {
        status = `<span class="status-ok">✓ 使える</span>${m.location === "app" ? ' <span class="meta">(アプリのモデル)</span>' : ""}`;
      } else {
        status = `<button data-dl="${m.id}">ダウンロード</button>${m.progress?.error ? `<div class="error">${esc(m.progress.error)}</div>` : ""}`;
      }
      const ms = m.measured;
      return `<tr><td><b>${esc(m.label)}</b><div>${esc(m.traits)}</div><div class="meta">${esc(m.note)} · ${ENGINE_LABEL[m.engine] ?? m.engine}</div></td>
        <td>${esc(m.languages)}</td><td>${m.punctuation ? "あり" : "なし"}</td>
        <td class="num">${ms ? `${(1 / ms.rtf).toFixed(1)}倍速${ms.use_gpu ? '<div class="meta">GPU</div>' : ""}` : '<span class="meta">—</span>'}</td>
        <td class="num">${ms?.peak_mem ? fmtMB(ms.peak_mem) : '<span class="meta">—</span>'}</td>
        <td class="num">${ms ? fmtS(ms.load_s) : '<span class="meta">—</span>'}</td>
        <td class="num ${cerClass(ms?.cer)}">${ms?.cer != null ? fmtPct(ms.cer) : '<span class="meta">—</span>'}</td>
        <td class="num">${m.size_mb} MB</td><td>${status}</td></tr>`;
    })
    .join("");
  for (const b of $$("[data-dl]")) {
    b.addEventListener("click", async () => {
      b.disabled = true;
      await post(`/api/models/${b.dataset.dl}/download`);
      refreshModels();
    });
  }
  const downloading = state.models.some((m) => m.progress && ["downloading", "extracting"].includes(m.progress.stage));
  clearTimeout(modelPoll);
  if (downloading) modelPoll = setTimeout(refreshModels, 1000);
  else {
    renderBatchPickers();
    renderRealtimeRoles();
  }
}

// ---------------------------------------------------------------- clips
async function refreshClips() {
  state.clips = await api("/api/clips");
  $("#clip-list").innerHTML = state.clips.length
    ? state.clips
        .map(
          (c) => `<div class="clip" data-id="${c.id}">
        <div><input type="text" data-f="name" value="${esc(c.name)}"><div class="meta">${c.seconds} 秒 · ${esc(c.source || "")}</div>
          <audio controls preload="none" src="/api/clips/${c.id}/audio"></audio></div>
        <div><textarea data-f="reference" placeholder="正解の文(話した内容をそのまま書く)">${esc(c.reference)}</textarea></div>
        <div><button class="danger" data-del>削除</button></div></div>`,
        )
        .join("")
    : '<div class="empty">音声がない。ファイルを追加するか、マイクで録音するか、アプリの履歴から取り込む。</div>';
  for (const el of $$(".clip")) {
    for (const f of $$("[data-f]", el)) {
      f.addEventListener("change", () =>
        api(`/api/clips/${el.dataset.id}`, {
          method: "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ [f.dataset.f]: f.value }),
        }).then(refreshClipPickers),
      );
    }
    $("[data-del]", el).addEventListener("click", async () => {
      if (!confirm("この音声を削除する?")) return;
      await api(`/api/clips/${el.dataset.id}`, { method: "DELETE" });
      refreshClips();
    });
  }
  refreshClipPickers();
}
async function refreshClipPickers() {
  state.clips = await api("/api/clips");
  renderBatchPickers();
  const sel = $("#rt-clip");
  const cur = sel.value || store.get("rt", {}).clip;
  sel.innerHTML = state.clips
    .map(
      (c) =>
        `<option value="${c.id}" ${c.id === cur ? "selected" : ""}>${esc(c.name)}(${c.seconds} 秒${c.reference ? "" : "・正解なし"})</option>`,
    )
    .join("");
}

$("#clip-file").addEventListener("change", async (e) => {
  for (const file of e.target.files) {
    const fd = new FormData();
    fd.append("file", file);
    fd.append("name", file.name.replace(/\.[^.]+$/, ""));
    try {
      await api("/api/clips/upload", { method: "POST", body: fd });
    } catch (err) {
      alert(`${file.name}: ${err.message}`);
    }
  }
  e.target.value = "";
  refreshClips();
});

let clipRec = null;
$("#clip-rec").addEventListener("click", async () => {
  const btn = $("#clip-rec");
  if (clipRec) {
    const rec = clipRec;
    clipRec = null;
    rec.mic.stop();
    btn.textContent = "マイクで録音";
    const total = rec.chunks.reduce((n, c) => n + c.length, 0);
    const all = new Float32Array(total);
    let o = 0;
    for (const c of rec.chunks) {
      all.set(c, o);
      o += c.length;
    }
    const name = prompt("名前", `録音 ${new Date().toLocaleString("ja-JP")}`);
    if (name === null) {
      $("#clip-rec-state").textContent = "";
      return;
    }
    await api(`/api/clips/raw?name=${encodeURIComponent(name)}`, { method: "POST", body: all.buffer });
    $("#clip-rec-state").textContent = "";
    refreshClips();
    return;
  }
  const chunks = [];
  try {
    const mic = await startMic((c) => {
      chunks.push(c);
      const secs = chunks.length / 10;
      $("#clip-rec-state").textContent = `録音中 ${secs.toFixed(1)} 秒 · 入力 ${levelDb(c).toFixed(0)} dB`;
    }, true);
    clipRec = { mic, chunks };
    btn.textContent = "録音を止めて保存";
  } catch (err) {
    alert(`マイクを開けない: ${err.message}`);
  }
});

$("#clip-app").addEventListener("click", async () => {
  const box = $("#app-history");
  if (!box.classList.contains("hidden")) {
    box.classList.add("hidden");
    return;
  }
  const entries = await api("/api/app-history");
  box.innerHTML = entries.length
    ? entries
        .map(
          (e) => `<div class="hist-row"><span>${esc(e.created_at.slice(0, 19).replace("T", " "))}</span><span>${e.seconds} 秒</span>
        <span class="t" title="${esc(e.text)}">${esc(e.text || e.device)}</span>
        <button data-imp="${e.id}" ${e.imported ? "disabled" : ""}>${e.imported ? "取り込み済み" : "取り込む"}</button></div>`,
        )
        .join("")
    : '<div class="hint">アプリの履歴に録音がない。</div>';
  box.classList.remove("hidden");
  for (const b of $$("[data-imp]", box)) {
    b.addEventListener("click", async () => {
      b.disabled = true;
      await post(`/api/app-history/${b.dataset.imp}/import`);
      b.textContent = "取り込み済み";
      refreshClips();
    });
  }
});

// ---------------------------------------------------------------- microphone
async function startMic(onChunk, processing) {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: processing, noiseSuppression: processing, autoGainControl: processing },
  });
  let ctx;
  try {
    ctx = new AudioContext({ sampleRate: 16000 });
  } catch {
    ctx = new AudioContext();
  }
  await ctx.audioWorklet.addModule("mic-worklet.js");
  const src = ctx.createMediaStreamSource(stream);
  const node = new AudioWorkletNode(ctx, "capture", { processorOptions: { targetRate: 16000 } });
  node.port.onmessage = (e) => onChunk(e.data);
  const mute = ctx.createGain();
  mute.gain.value = 0;
  src.connect(node).connect(mute).connect(ctx.destination);
  return {
    stop() {
      node.port.onmessage = null;
      src.disconnect();
      for (const t of stream.getTracks()) t.stop();
      ctx.close();
    },
  };
}
function levelDb(chunk) {
  let s = 0;
  for (const v of chunk) s += v * v;
  return 10 * Math.log10(Math.max(s / chunk.length, 1e-10));
}

// ---------------------------------------------------------------- batch
function renderBatchPickers() {
  const savedClips = new Set(store.get("batch-clips", []));
  $("#batch-clips").innerHTML =
    state.clips
      .map(
        (c) =>
          `<label><input type="checkbox" value="${c.id}" ${savedClips.has(c.id) ? "checked" : ""}> <span>${esc(c.name)} <small>${c.seconds} 秒${c.reference ? "" : "・正解なし"}</small></span></label>`,
      )
      .join("") || '<div class="hint">「音声」タブで追加する</div>';
  const savedModels = new Set(store.get("batch-models", []));
  $("#batch-models").innerHTML = state.models
    .map(
      (m) =>
        `<label class="${m.installed ? "" : "disabled"}"><input type="checkbox" value="${m.id}" ${m.installed ? "" : "disabled"} ${m.installed && savedModels.has(m.id) ? "checked" : ""}> <span title="${esc(m.note)}">${esc(m.label)}<small class="facts">${m.installed ? `${speedText(m)} · ${memText(m)}` : `未ダウンロード · DL ${m.size_mb} MB`}</small><small class="facts">${esc(m.languages)} · ${esc(m.traits)}</small></span></label>`,
    )
    .join("");
}
for (const id of ["batch-clips", "batch-models"]) {
  $(`#${id}`).addEventListener("change", () => store.set(id, checked(id)));
}
for (const b of $$("[data-check]")) {
  b.addEventListener("click", () => {
    const [id, mode] = b.dataset.check.split(":");
    for (const i of $$(`#${id} input:not(:disabled)`)) i.checked = mode === "all";
    store.set(id, checked(id));
  });
}
const checked = (id) => $$(`#${id} input:checked`).map((i) => i.value);

let batchJob = null;
$("#batch-run").addEventListener("click", async () => {
  const body = { clips: checked("batch-clips"), models: checked("batch-models"), options: readOptions($("#batch-options")) };
  if (!body.clips.length || !body.models.length) {
    alert("音声とモデルを 1 つ以上選ぶ");
    return;
  }
  const { job } = await post("/api/batch", body);
  batchJob = job;
  $("#batch-run").disabled = true;
  $("#batch-cancel").classList.remove("hidden");
  $("#batch-progress").classList.remove("hidden");
  pollBatch();
});
$("#batch-cancel").addEventListener("click", () => batchJob && post(`/api/batch/${batchJob}/cancel`));

async function pollBatch() {
  const s = await api(`/api/batch/${batchJob}`);
  $("#batch-progress .bar div").style.width = `${s.total ? (100 * s.done) / s.total : 0}%`;
  $("#batch-progress .stage").textContent = s.status === "running" ? s.stage : "";
  if (s.result?.models) renderBatch(s.result, $("#batch-result"));
  if (s.status === "running") {
    setTimeout(pollBatch, 700);
    return;
  }
  $("#batch-run").disabled = false;
  $("#batch-cancel").classList.add("hidden");
  $("#batch-progress").classList.add("hidden");
  if (s.status === "error") $("#batch-result").insertAdjacentHTML("afterbegin", `<div class="error">${esc(s.error)}</div>`);
}

function diffHtml(score) {
  return score.diff
    .map((r) =>
      r.op === "eq"
        ? esc(r.hyp)
        : r.op === "sub"
          ? `<span class="sub" title="正解: ${esc(r.ref)}">${esc(r.hyp)}</span>`
          : r.op === "ins"
            ? `<span class="ins" title="余分">${esc(r.hyp)}</span>`
            : `<span class="del" title="抜け">${esc(r.ref)}</span>`,
    )
    .join("");
}
const DIFF_LEGEND = '<span class="legend"><span class="sub">置換</span><span class="ins">余分</span><span class="del">抜け</span></span>';

function renderBatch(r, el) {
  const showDiff = store.get("show-diff", true);
  const models = [...r.models].sort(
    (a, b) => (a.summary?.cer ?? 9) - (b.summary?.cer ?? 9) || (a.summary?.rtf ?? 9) - (b.summary?.rtf ?? 9),
  );
  const maxRtf = Math.max(...models.map((m) => m.summary?.rtf ?? 0), 0.0001);
  const maxCer = Math.max(...models.map((m) => m.summary?.cer ?? 0), 0.0001);
  const o = r.options || {};
  const rows = models
    .map((m) => {
      const s = m.summary;
      if (m.error) return `<tr><td class="model">${esc(m.label)}</td><td colspan="7" class="error">${esc(m.error)}</td></tr>`;
      if (!s) return `<tr><td class="model">${esc(m.label)}</td><td colspan="7" class="hint">実行中…</td></tr>`;
      return `<tr><td class="model">${esc(m.label)}<div class="meta">${ENGINE_LABEL[m.engine] ?? ""}</div></td>
        <td class="num">${fmtS(m.load_s)}</td>
        <td class="num">${fmtS(s.wall_s)}</td>
        <td class="num cell-bar"><span class="b" style="width:${(100 * (s.rtf ?? 0)) / maxRtf}%"></span><span class="v">${s.rtf == null ? "—" : s.rtf.toFixed(3)}${
          s.rtf ? ` <small class="meta">(${(1 / s.rtf).toFixed(1)}倍速)</small>` : ""
        }</span></td>
        <td class="num">${fmtS(s.cpu_s)}</td>
        <td class="num">${fmtMB(m.peak_mem)}</td>
        <td class="num cell-bar"><span class="b" style="width:${(100 * (s.cer ?? 0)) / maxCer}%"></span><span class="v ${cerClass(s.cer)}">${fmtPct(s.cer)}</span></td>
        <td class="num">${s.errors ? `<span class="error">${s.errors}</span>` : ""}</td></tr>`;
    })
    .join("");
  const byClip = r.clips
    .map((c) => {
      const lines = models
        .map((m) => {
          const run = m.runs?.find((x) => x.clip_id === c.id);
          if (!run) return "";
          const body = run.error
            ? `<div class="error">${esc(run.error)}</div>`
            : showDiff && run.score
              ? `<div class="text diff">${diffHtml(run.score)}</div>`
              : `<div class="text">${esc(run.text) || '<span class="hint">(空)</span>'}</div>`;
          return `<div class="hyp-row"><div class="who">${esc(m.label)}<small class="meta">${fmtS(run.wall_s)}${run.score ? ` · <span class="${cerClass(run.score.cer)}">CER ${fmtPct(run.score.cer)}</span>` : ""}</small></div>${body}</div>`;
        })
        .join("");
      return `<div class="clip-block"><h3 class="section-title">${esc(c.name)} <small class="meta">${c.seconds} 秒</small></h3>
        ${c.reference ? `<div class="ref"><span class="meta">正解: </span>${esc(c.reference)}</div>` : '<div class="hint">正解の文がないので CER は出ない(「音声」タブで入れる)</div>'}
        ${lines}</div>`;
    })
    .join("");
  el.innerHTML = `
    <div class="meta">${esc(r.created)} · スレッド ${o.threads ?? "—"} · Whisper の GPU ${o.use_gpu ? "使う" : "使わない"}${o.worker_exe ? ` · ${esc(shortExe(o.worker_exe))}` : ""}</div>
    <h3 class="section-title">まとめ <small class="meta">CER の低い順。RTF = 処理時間 ÷ 音声の長さ(1 未満なら実時間より速い)。読み込みは初回の空回し込み。CPU 時間は全コアの合計</small></h3>
    <table class="summary-table"><thead><tr><th>モデル</th><th>読み込み</th><th>処理時間</th><th>RTF</th><th>CPU 時間</th><th>メモリ(ピーク)</th><th>CER</th><th>失敗</th></tr></thead><tbody>${rows}</tbody></table>
    <h3 class="section-title">音声ごとの結果 <label class="meta"><input type="checkbox" id="show-diff" ${showDiff ? "checked" : ""}> 正解との差分を表示(句読点・空白を除いた形)</label> ${showDiff ? DIFF_LEGEND : ""}</h3>
    ${byClip}`;
  $("#show-diff", el).addEventListener("change", (e) => {
    store.set("show-diff", e.target.checked);
    renderBatch(r, el);
  });
}

// ---------------------------------------------------------------- realtime
const ROLE_DEFAULTS = {
  model: ["whisper-base", "sensevoice-small-int8"],
  fast: ["sensevoice-small-int8", "moonshine-base-ja"],
  accurate: ["kanaria-v1.0", "haas-ja-v1.0", "whisper-small"],
};

function renderRealtimeConfig() {
  const saved = store.get("rt", {});
  $("#rt-strategy").innerHTML = state.strategies
    .map((s) => `<option value="${s.id}" ${s.id === saved.strategy ? "selected" : ""}>${esc(s.label)}</option>`)
    .join("");
  if (saved.source) $(`input[name=rt-source][value=${saved.source}]`).checked = true;
  renderRealtimeRoles();
}
function currentStrategy() {
  return state.strategies.find((s) => s.id === $("#rt-strategy").value) ?? state.strategies[0];
}
function renderRealtimeRoles() {
  const st = currentStrategy();
  if (!st) return;
  const saved = store.get("rt", {});
  const savedModels = saved.models?.[st.id] ?? {};
  const savedParams = saved.params?.[st.id] ?? {};
  $("#rt-strategy-desc").textContent = st.description;
  $("#rt-roles").innerHTML = st.roles
    .map((r) => {
      const installed = state.models.filter((m) => m.installed).map((m) => m.id);
      const pick = savedModels[r.id] ?? (ROLE_DEFAULTS[r.id] ?? []).find((id) => installed.includes(id)) ?? installed[0];
      return `<div class="options"><div class="row checkrow"><label>${esc(r.label)}のモデル</label><select data-role="${r.id}">${modelOptions(pick)}</select>
        <small data-traits="${r.id}">${esc(traitsLine(pick))}</small></div></div>`;
    })
    .join("");
  $("#rt-params").innerHTML = st.params
    .map((p) => {
      const v = savedParams[p.id] ?? p.default;
      if (typeof p.default === "boolean") {
        return `<div class="row checkrow"><label><input type="checkbox" data-param="${p.id}" ${v ? "checked" : ""}> ${esc(p.label)}</label>${p.help ? `<small>${esc(p.help)}</small>` : ""}</div>`;
      }
      return `<div class="row"><label>${esc(p.label)}(${esc(p.unit)})</label><input type="number" data-param="${p.id}" min="${p.min}" max="${p.max}" step="${p.step}" value="${v}">${
        p.help ? `<small>${esc(p.help)}</small>` : ""
      }</div>`;
    })
    .join("");
}
function traitsLine(id) {
  const m = state.models.find((x) => x.id === id);
  return m ? `${speedText(m)} · ${memText(m)} · ${m.traits}(${m.punctuation ? "句読点あり" : "句読点なし"})` : "";
}
function readRealtimeConfig() {
  const st = currentStrategy();
  const models = Object.fromEntries($$("[data-role]").map((s) => [s.dataset.role, s.value]));
  const params = Object.fromEntries($$("[data-param]").map((i) => [i.dataset.param, i.type === "checkbox" ? i.checked : Number(i.value)]));
  const source = $("input[name=rt-source]:checked").value;
  const saved = store.get("rt", {});
  store.set("rt", {
    ...saved,
    strategy: st.id,
    source,
    clip: $("#rt-clip").value,
    models: { ...saved.models, [st.id]: models },
    params: { ...saved.params, [st.id]: params },
  });
  return { st, models, params, source };
}
$("#rt-strategy").addEventListener("change", () => {
  readRealtimeConfig();
  renderRealtimeRoles();
});
for (const sel of ["#rt-roles", "#rt-params", "#rt-clip"]) $(sel).addEventListener("change", () => readRealtimeConfig());
$("#rt-roles").addEventListener("change", (e) => {
  const role = e.target.dataset?.role;
  if (role) $(`[data-traits=${role}]`).textContent = traitsLine(e.target.value);
});
for (const r of $$("input[name=rt-source]")) r.addEventListener("change", () => readRealtimeConfig());

const rt = { ws: null, mic: null, audio: null, t0: 0, raf: 0, calls: [], roleInfo: {}, duration: null, labels: {} };

$("#rt-start").addEventListener("click", startRealtime);
$("#rt-stop").addEventListener("click", () => {
  rt.ws?.send(JSON.stringify({ type: "stop" }));
  stopRealtimeIO();
  $("#rt-status").textContent = "停止。最後の部分を確定中…";
});

function startRealtime() {
  const { st, models, params, source } = readRealtimeConfig();
  if (source === "clip" && !$("#rt-clip").value) {
    alert("音声がない(「音声」タブで追加する)");
    return;
  }
  for (const r of st.roles) {
    if (!state.models.find((m) => m.id === models[r.id])?.installed) {
      alert(`${r.label}のモデルがダウンロードされていない`);
      return;
    }
  }
  const options = readOptions($("#rt-options"));
  rt.calls = [];
  rt.roleInfo = {};
  rt.duration = null;
  rt.labels = Object.fromEntries(st.roles.map((r) => [r.id, r.label]));
  $("#rt-text .committed").textContent = "";
  $("#rt-text .tentative").textContent = "";
  $("#rt-log").innerHTML = "";
  $("#rt-summary").innerHTML = "";
  $("#rt-timeline").innerHTML = "";
  $("#rt-clock").textContent = "0.0 s";
  $("#rt-roles-live").innerHTML = st.roles
    .map((r) => {
      const m = state.models.find((x) => x.id === models[r.id]);
      return `<div class="role-card" data-rc="${r.id}"><div class="name"><span class="busy"></span>${esc(r.label)}: ${esc(m.label)}</div>
        <dl><dt>認識</dt><dd data-k="calls">0 回</dd><dt>直近の処理</dt><dd data-k="wall">—</dd><dt>表示の遅れ</dt><dd data-k="lag">—</dd><dt>忙しくて飛ばした</dt><dd data-k="skipped">0</dd></dl></div>`;
    })
    .join("");
  const config = {
    type: "start",
    strategy: st.id,
    params,
    models,
    options,
    source:
      source === "clip"
        ? { kind: "clip", clip_id: $("#rt-clip").value }
        : { kind: "mic", save: $("#rt-mic-save").checked, name: `マイク ${new Date().toLocaleString("ja-JP")}` },
  };
  const ws = new WebSocket(`ws://${location.host}/api/realtime`);
  rt.ws = ws;
  ws.onopen = () => ws.send(JSON.stringify(config));
  ws.onmessage = (e) => onRealtimeMessage(JSON.parse(e.data), config);
  ws.onclose = () => {
    if (rt.ws === ws) finishRealtimeUi();
  };
  $("#rt-start").classList.add("hidden");
  $("#rt-stop").classList.remove("hidden");
  $("#rt-stop").disabled = true;
  $("#rt-status").textContent = "接続中…";
}

async function onRealtimeMessage(msg, config) {
  switch (msg.type) {
    case "status":
      $("#rt-status").textContent = msg.message;
      break;
    case "started": {
      $("#rt-status").textContent = `読み込み: ${Object.entries(msg.load)
        .map(([r, s]) => `${rt.labels[r]} ${fmtS(s)}`)
        .join(" / ")}`;
      rt.duration = msg.seconds;
      rt.t0 = performance.now();
      $("#rt-stop").disabled = false;
      tickClock();
      if (config.source.kind === "clip") {
        rt.audio = new Audio(`/api/clips/${config.source.clip_id}/audio`);
        rt.audio.play().catch(() => {});
      } else {
        try {
          rt.mic = await startMic((c) => {
            if (rt.ws?.readyState === WebSocket.OPEN) rt.ws.send(c.buffer);
            rt.level = levelDb(c);
          }, $("#rt-mic-processing").checked);
        } catch (err) {
          alert(`マイクを開けない: ${err.message}`);
          rt.ws.send(JSON.stringify({ type: "stop" }));
        }
      }
      break;
    }
    case "text": {
      const box = $("#rt-text");
      $(".committed", box).textContent = msg.committed;
      $(".tentative", box).textContent = msg.tentative;
      box.scrollTop = box.scrollHeight;
      break;
    }
    case "call": {
      rt.calls.push(msg);
      const card = $(`[data-rc=${msg.role}]`);
      if (card) {
        const n = rt.calls.filter((c) => c.role === msg.role).length;
        $("[data-k=calls]", card).textContent = `${n} 回`;
        $("[data-k=wall]", card).textContent = fmtS(msg.wall_s);
        $("[data-k=lag]", card).textContent = fmtS(msg.lag_s);
      }
      $("#rt-log").insertAdjacentHTML(
        "afterbegin",
        `<tr><td><span class="role-tag ${msg.role}">${esc(rt.labels[msg.role] ?? msg.role)}</span></td><td class="num">${msg.start_s.toFixed(1)}–${msg.end_s.toFixed(1)} s</td>
        <td class="num">${fmtS(msg.wall_s)}</td><td class="num">${fmtS(msg.lag_s)}</td><td class="text">${esc(msg.text)}</td></tr>`,
      );
      renderTimeline(rt.calls, Math.max(elapsed(), rt.duration ?? 0));
      break;
    }
    case "stats": {
      const cores = state.system?.cores_logical ?? 1;
      $("#rt-meters").textContent =
        `CPU ${msg.cpu_pct.toFixed(0)}%(${cores} スレッド中 ${(msg.cpu_pct / 100).toFixed(1)} 本分) · メモリ ${fmtMB(msg.mem)}${
          rt.mic && rt.level != null ? ` · 入力 ${rt.level.toFixed(0)} dB` : ""
        }`;
      for (const [role, r] of Object.entries(msg.roles)) {
        const card = $(`[data-rc=${role}]`);
        if (!card) continue;
        $(".busy", card).classList.toggle("on", r.busy);
        $("[data-k=skipped]", card).textContent = r.skipped_busy;
      }
      break;
    }
    case "error":
      $("#rt-status").innerHTML = `<span class="error">${esc(msg.message)}</span>`;
      if (msg.fatal) {
        stopRealtimeIO();
        rt.ws?.close();
      }
      break;
    case "done":
      stopRealtimeIO();
      $("#rt-status").textContent = "完了(結果の履歴に保存した)";
      renderRealtimeSummary(msg.result, $("#rt-summary"));
      renderTimeline(msg.result.calls, Math.max(msg.result.audio_s + msg.result.finish_delay_s, 1), msg.result);
      rt.ws?.close();
      if (config.source.kind === "mic") refreshClips();
      break;
  }
}

const elapsed = () => (rt.t0 ? (performance.now() - rt.t0) / 1000 : 0);
function tickClock() {
  cancelAnimationFrame(rt.raf);
  const step = () => {
    $("#rt-clock").textContent = `${elapsed().toFixed(1)} s${rt.duration ? ` / ${rt.duration.toFixed(1)} s` : ""}`;
    rt.raf = requestAnimationFrame(step);
  };
  step();
}
function stopRealtimeIO() {
  cancelAnimationFrame(rt.raf);
  rt.mic?.stop();
  rt.mic = null;
  rt.audio?.pause();
  rt.audio = null;
  $("#rt-stop").disabled = true;
}
function finishRealtimeUi() {
  stopRealtimeIO();
  rt.ws = null;
  $("#rt-start").classList.remove("hidden");
  $("#rt-stop").classList.add("hidden");
}

// Each role's calls as bars from submit to result, over the audio's own time axis.
function renderTimeline(calls, total, result) {
  const roles = [...new Set(calls.map((c) => c.role))];
  if (!roles.length) return;
  const W = 1000;
  const lane = 26;
  const left = 90;
  const H = 30 + lane * roles.length;
  const x = (t) => left + ((W - left - 10) * t) / Math.max(total, 0.1);
  let svg = "";
  const step = total > 60 ? 10 : total > 20 ? 5 : 1;
  for (let t = 0; t <= total; t += step) {
    svg += `<line x1="${x(t)}" x2="${x(t)}" y1="18" y2="${H}" stroke="#eef0f3"/><text x="${x(t)}" y="12" font-size="10" text-anchor="middle" fill="#69707d">${t}s</text>`;
  }
  if (result)
    svg += `<line x1="${x(result.audio_s)}" x2="${x(result.audio_s)}" y1="18" y2="${H}" stroke="#c53030" stroke-dasharray="3 3"/>`;
  roles.forEach((role, i) => {
    const y = 22 + i * lane;
    const label = rt.labels[role] ?? role;
    svg += `<text x="4" y="${y + 14}" font-size="11" fill="#1c2026">${esc(label)}</text>`;
    const color = role === "fast" ? "#8b5cf6" : "#2f6fde";
    for (const c of calls.filter((k) => k.role === role)) {
      svg += `<rect x="${x(c.submitted_s)}" y="${y}" width="${Math.max(1.5, x(c.done_s) - x(c.submitted_s))}" height="${lane - 8}" rx="2" fill="${color}" opacity="0.75"><title>${c.start_s.toFixed(1)}–${c.end_s.toFixed(1)} s の音声を ${c.wall_s.toFixed(2)} s で処理(遅れ ${c.lag_s.toFixed(2)} s)
${esc(c.text)}</title></rect>`;
    }
  });
  $("#rt-timeline").innerHTML =
    `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" style="height:${H}px">${svg}</svg><div class="hint">帯 = 認識していた時間(横軸は開始からの時刻${result ? "、赤の点線が音声の終わり" : ""})。帯が途切れず続くなら、そのモデルは手いっぱい。</div>`;
}

function renderRealtimeSummary(r, el) {
  const res = r.resource || {};
  const roleRows = Object.entries(r.roles)
    .map(
      ([
        role,
        s,
      ]) => `<tr><td><span class="role-tag ${role}">${esc(rt.labels[role] ?? role)}</span> ${esc(s.label)}</td><td class="num">${fmtS(s.load_s)}</td><td class="num">${s.calls}</td>
      <td class="num">${fmtS(s.wall_avg_s)} / ${fmtS(s.wall_max_s)}</td><td class="num">${fmtS(s.lag_avg_s)} / ${fmtS(s.lag_max_s)}</td>
      <td class="num">${s.skipped_busy}</td><td class="num">${s.skipped_silent}</td><td class="num">${fmtS(s.cpu_s)}</td><td class="num">${fmtMB(s.peak_mem)}</td></tr>`,
    )
    .join("");
  el.innerHTML = `<div class="card">
    <h3 class="section-title" style="margin-top:0">結果 <small class="meta">${esc(r.strategy_label)} · ${esc(r.source_name)} · ${r.audio_s.toFixed(1)} 秒</small></h3>
    ${
      r.score
        ? `<div>CER <b class="${cerClass(r.score.cer)}">${fmtPct(r.score.cer)}</b> ${DIFF_LEGEND}</div><div class="text diff">${diffHtml(r.score)}</div>`
        : `<div class="text">${esc(r.final_text)}</div>${r.clip_id ? "" : ""}<div class="hint">${r.source === "mic" ? "マイク入力は正解の文がないので CER は出ない。保存した録音に「音声」タブで正解を入れれば、バッチ比較で測れる。" : "正解の文がない(または途中で止めた)ので CER は出ない。"}</div>`
    }
    <table style="margin-top:10px"><thead><tr><th>役・モデル</th><th>読み込み</th><th>認識回数</th><th>処理 平均/最大</th><th>表示の遅れ 平均/最大</th><th>忙しくて飛ばした</th><th>無音で飛ばした</th><th>CPU 時間</th><th>メモリ(ピーク)</th></tr></thead><tbody>${roleRows}</tbody></table>
    <div class="meta" style="margin-top:8px">全体: CPU 平均 ${res.cpu_avg_pct?.toFixed(0)}% / 最大 ${res.cpu_max_pct?.toFixed(0)}%(100% = 1 スレッド分、${res.cores} スレッド)· メモリ最大 ${fmtMB(res.mem_max)} · 音声の終わりから確定まで ${fmtS(r.finish_delay_s)}</div>
    </div>`;
}

// ---------------------------------------------------------------- history
async function renderHistory() {
  const list = await api("/api/results");
  const el = $("#history-list");
  el.innerHTML = list.length
    ? list
        .map(
          (r) =>
            `<div class="hist-item"><div><span class="kind">${r.kind === "batch" ? "バッチ" : "リアルタイム"}</span>${esc(r.title)} <span class="meta">${esc(r.created)}</span></div>
      <div><button data-open="${r.id}">開く</button> <button class="danger" data-rm="${r.id}">削除</button></div></div>`,
        )
        .join("")
    : '<div class="empty">まだ結果がない</div>';
  for (const b of $$("[data-open]", el)) {
    b.addEventListener("click", async () => {
      const r = await api(`/api/results/${b.dataset.open}`);
      if (r.kind === "batch") {
        showTab("batch");
        renderBatch(r, $("#batch-result"));
      } else {
        showTab("realtime");
        const st = state.strategies.find((s) => s.id === r.strategy);
        rt.labels = Object.fromEntries((st?.roles ?? []).map((x) => [x.id, x.label]));
        $("#rt-clock").textContent = `${r.audio_s.toFixed(1)} s(保存した結果)`;
        $("#rt-meters").textContent = "";
        $("#rt-text .committed").textContent = r.final_text;
        $("#rt-text .tentative").textContent = "";
        $("#rt-roles-live").innerHTML = "";
        $("#rt-log").innerHTML = [...r.calls]
          .reverse()
          .map(
            (
              c,
            ) => `<tr><td><span class="role-tag ${c.role}">${esc(rt.labels[c.role] ?? c.role)}</span></td><td class="num">${c.start_s.toFixed(1)}–${c.end_s.toFixed(1)} s</td>
          <td class="num">${fmtS(c.wall_s)}</td><td class="num">${fmtS(c.lag_s)}</td><td class="text">${esc(c.text)}</td></tr>`,
          )
          .join("");
        renderRealtimeSummary(r, $("#rt-summary"));
        renderTimeline(r.calls, Math.max(r.audio_s + r.finish_delay_s, 1), r);
      }
    });
  }
  for (const b of $$("[data-rm]", el)) {
    b.addEventListener("click", async () => {
      if (!confirm("この結果を削除する?")) return;
      await api(`/api/results/${b.dataset.rm}`, { method: "DELETE" });
      renderHistory();
    });
  }
}

// ---------------------------------------------------------------- start
async function init() {
  const cores = navigator.hardwareConcurrency || 4;
  [state.strategies] = await Promise.all([api("/api/strategies"), loadSystem().catch(() => {})]);
  optionsForm($("#batch-options"), "batch-options", {
    threads: Math.min(cores, 8),
    use_gpu: true,
    worker_exe: state.system?.default_worker ?? "",
  });
  optionsForm($("#rt-options"), "rt-options", {
    threads: Math.max(1, Math.floor(cores / 2)),
    use_gpu: true,
    worker_exe: state.system?.default_worker ?? "",
  });
  await refreshModels();
  await refreshClips();
  renderRealtimeConfig();
  const tab = new URLSearchParams(location.search).get("tab");
  if (tab) showTab(tab);
}
init();
