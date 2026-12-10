import { listen } from "@tauri-apps/api/event";
import { type KeyboardEvent, useCallback, useEffect, useState } from "react";
import {
  api,
  type BackendInfo,
  type DownloadEvent,
  EVENTS,
  errorMessage,
  hotkeyLabel,
  type InputDevice,
  type ModelStatus,
  type Settings as SettingsT,
} from "../api";

const LANGUAGES: [string, string][] = [
  ["ja", "日本語"],
  ["en", "英語"],
  ["auto", "自動判定"],
  ["zh", "中国語"],
  ["ko", "韓国語"],
];

const isMac = navigator.userAgent.includes("Mac");

/** Builds a tauri-plugin-global-shortcut string from a key event, or null for modifier-only presses. */
function shortcutFromEvent(e: KeyboardEvent): string | null {
  const code = e.code;
  if (/^(Control|Shift|Alt|Meta|OS)/.test(code)) return null;
  let key: string;
  if (/^Key[A-Z]$/.test(code)) key = code.slice(3);
  else if (/^Digit\d$/.test(code)) key = code.slice(5);
  else if (/^F\d{1,2}$/.test(code)) key = code;
  else if (["Space", "Enter", "Tab", "Backspace", "Insert", "Delete", "Home", "End", "PageUp", "PageDown"].includes(code)) key = code;
  else if (code.startsWith("Arrow")) key = code;
  else if (
    ["Period", "Comma", "Slash", "Semicolon", "Quote", "BracketLeft", "BracketRight", "Backslash", "Minus", "Equal", "Backquote"].includes(
      code,
    )
  )
    key = code;
  else return null;
  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.metaKey) mods.push(isMac ? "Cmd" : "Super");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  // A bare key would fire while typing anywhere; require a modifier (except function keys).
  if (mods.length === 0 && !/^F\d/.test(key)) return null;
  return [...mods, key].join("+");
}

function HotkeyField(props: { value: string; onChange: (v: string) => Promise<void> }) {
  const [capturing, setCapturing] = useState(false);
  return (
    <div className="row">
      <input
        className={capturing ? "capturing" : ""}
        readOnly
        value={capturing ? "組み合わせを押してください…(Esc で中止)" : hotkeyLabel(props.value)}
        onKeyDown={async (e) => {
          if (!capturing) return;
          e.preventDefault();
          if (e.code === "Escape") {
            setCapturing(false);
            return;
          }
          const s = shortcutFromEvent(e);
          if (s) {
            setCapturing(false);
            await props.onChange(s);
          }
        }}
        onBlur={() => setCapturing(false)}
        aria-label="ホットキー"
      />
      <button
        type="button"
        onClick={(e) => {
          setCapturing(true);
          (e.currentTarget.previousElementSibling as HTMLInputElement | null)?.focus();
        }}
      >
        変更
      </button>
    </div>
  );
}

function formatMb(bytes: number): string {
  return `${(bytes / 1024 / 1024).toFixed(0)} MB`;
}

function ModelManager(props: { settings: SettingsT; update: (p: Partial<SettingsT>) => void }) {
  const { settings, update } = props;
  const [models, setModels] = useState<ModelStatus[]>([]);
  const [progress, setProgress] = useState<Record<string, DownloadEvent>>({});
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(() => {
    api.listModels().then(setModels);
  }, []);

  useEffect(() => {
    reload();
    const un = listen<DownloadEvent>(EVENTS.download, (e) => {
      const ev = e.payload;
      setProgress((p) => {
        const next = { ...p };
        if (ev.done) delete next[ev.id];
        else next[ev.id] = ev;
        return next;
      });
      if (ev.done) {
        if (ev.error && ev.error !== "cancelled") setError(`${ev.id}: ${ev.error}`);
        reload();
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [reload]);

  const download = (id: string) => {
    setError(null);
    setProgress((p) => ({ ...p, [id]: { id, downloaded: 0, total: null, done: false, error: null } }));
    api.downloadModel(id).catch(() => {
      /* reported through the download event */
    });
  };

  return (
    <div>
      {error && <div className="banner banner-error">{error}</div>}
      <table className="models">
        <thead>
          <tr>
            <th>モデル</th>
            <th title="停止後の文字起こしに使うモデル">確定用</th>
            <th title="ライブ表示に使うモデル">ライブ用</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {models.map((m) => {
            const p = progress[m.id];
            return (
              <tr key={m.id}>
                <td>
                  <div>
                    {m.label} <span className="muted small">約 {m.size_mb} MB</span>
                  </div>
                  <div className="muted small">{m.note}</div>
                  {p && (
                    <progress
                      value={p.downloaded}
                      max={p.total ?? undefined}
                      title={p.total ? `${formatMb(p.downloaded)} / ${formatMb(p.total)}` : formatMb(p.downloaded)}
                    />
                  )}
                </td>
                <td>
                  <input
                    type="radio"
                    name="model"
                    checked={settings.model === m.id}
                    onChange={() => update({ model: m.id })}
                    aria-label={`${m.label} を確定用に使う`}
                  />
                </td>
                <td>
                  <input
                    type="radio"
                    name="live_model"
                    checked={settings.live_model === m.id}
                    onChange={() => update({ live_model: m.id })}
                    aria-label={`${m.label} をライブ用に使う`}
                  />
                </td>
                <td className="nowrap">
                  {p ? (
                    <button type="button" onClick={() => api.cancelDownload(m.id)}>
                      中止
                    </button>
                  ) : m.downloaded ? (
                    <button
                      type="button"
                      onClick={async () => {
                        if (!window.confirm(`${m.label} を削除しますか?`)) return;
                        await api.deleteModel(m.id);
                        reload();
                      }}
                    >
                      削除
                    </button>
                  ) : (
                    <button type="button" className="primary" onClick={() => download(m.id)}>
                      ダウンロード
                    </button>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** Registered terms, one per line in `settings.vocabulary` (Settings::initial_prompt reads it that way). */
function VocabularyEditor(props: { vocabulary: string; update: (patch: Partial<SettingsT>) => void }) {
  const { vocabulary, update } = props;
  const [draft, setDraft] = useState("");
  const terms = vocabulary
    .split("\n")
    .map((t) => t.trim())
    .filter((t) => t !== "");

  const save = (next: string[]) => update({ vocabulary: next.join("\n") });

  // A pasted list (one per line, or separated by 、 or commas) adds each term.
  const add = () => {
    const added = draft
      .split(/[\n、,，]/)
      .map((t) => t.trim())
      .filter((t) => t !== "" && !terms.includes(t));
    setDraft("");
    if (added.length > 0) save([...terms, ...new Set(added)]);
  };

  return (
    <div className="field">
      <span>単語登録</span>
      <p className="muted small">
        人名・社名・製品名・専門用語など、聞き取りを間違えやすい言葉を 1 つずつ登録すると、その言葉として認識されやすくなります。
        文字起こしで出してほしい表記(漢字・カタカナ・英字)で登録してください。
        <br />
        例: 山田太郎、株式会社サンプル、Kubernetes、議事録、オンプレミス
      </p>
      <div className="row vocab-input">
        <input
          type="text"
          value={draft}
          placeholder="例: 株式会社サンプル"
          aria-label="登録する単語"
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) {
              e.preventDefault();
              add();
            }
          }}
        />
        <button type="button" onClick={add} disabled={!draft.trim()}>
          追加
        </button>
      </div>
      {terms.length === 0 ? (
        <p className="muted small">まだ登録されていません</p>
      ) : (
        <ul className="vocab-list">
          {terms.map((t) => (
            <li key={t}>
              {t}
              <button
                type="button"
                className="vocab-remove"
                aria-label={`${t} を削除`}
                title="削除"
                onClick={() => save(terms.filter((x) => x !== t))}
              >
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function Settings(props: { settings: SettingsT; onSaved: (s: SettingsT) => void }) {
  const { settings, onSaved } = props;
  const [devices, setDevices] = useState<InputDevice[]>([]);
  const [backend, setBackend] = useState<BackendInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  const loadDevices = useCallback(() => {
    api
      .listInputDevices()
      .then(setDevices)
      .catch((e) => setError(errorMessage(e)));
  }, []);

  useEffect(() => {
    loadDevices();
    api.backendInfo().then(setBackend);
  }, [loadDevices]);

  const update = async (patch: Partial<SettingsT>) => {
    setError(null);
    try {
      onSaved(await api.setSettings({ ...settings, ...patch }));
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const selectedMissing = settings.input_device !== null && !devices.some((d) => d.id === settings.input_device);

  return (
    <div className="settings">
      {error && <div className="banner banner-error">{error}</div>}

      <section>
        <h2>録音</h2>
        <div className="field">
          <span>ホットキー</span>
          <HotkeyField value={settings.hotkey} onChange={(hotkey) => update({ hotkey })} />
        </div>
        <fieldset className="field">
          <legend>録音のしかた</legend>
          <label>
            <input type="radio" checked={settings.record_mode === "toggle"} onChange={() => update({ record_mode: "toggle" })} />
            押すたびに開始 / 停止
          </label>
          <label>
            <input type="radio" checked={settings.record_mode === "hold"} onChange={() => update({ record_mode: "hold" })} />
            押している間だけ録音
          </label>
        </fieldset>
        <label className="field">
          <span>マイク</span>
          <div className="row">
            <select value={settings.input_device ?? ""} onChange={(e) => update({ input_device: e.target.value || null })}>
              <option value="">
                OS の既定のマイク{devices.find((d) => d.is_default) ? `(${devices.find((d) => d.is_default)?.name})` : ""}
              </option>
              {devices.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                </option>
              ))}
              {selectedMissing && <option value={settings.input_device ?? ""}>(接続されていないデバイス)</option>}
            </select>
            <button type="button" onClick={loadDevices}>
              再読み込み
            </button>
          </div>
        </label>
        <label className="check">
          <input type="checkbox" checked={settings.voice_processing} onChange={(e) => update({ voice_processing: e.target.checked })} />
          OS の音声処理を使う(おすすめ)
        </label>
        <p className="muted small">
          OS の音声入力と同じ処理(ノイズ抑制・自動音量調整・マイクが複数あるノート PC では声の方向を狙って拾う処理など)をかけて録音します。
          かかる処理はマイクと OS によって変わり、録音中の画面に表示します。音が不自然に聞こえるときは OFF にして比べてください。
        </p>
        <label className="check">
          <input type="checkbox" checked={settings.sounds_enabled} onChange={(e) => update({ sounds_enabled: e.target.checked })} />
          開始・終了の効果音を鳴らす
        </label>
        <label className="check">
          <input type="checkbox" checked={settings.auto_copy} onChange={(e) => update({ auto_copy: e.target.checked })} />
          文字起こしが終わったらクリップボードにコピーする
        </label>
        <div className="field-grid">
          <label className="field">
            <span>無音の警告まで(秒)</span>
            <input
              type="number"
              min={1}
              max={30}
              step={1}
              value={settings.silence_warning_secs}
              onChange={(e) => update({ silence_warning_secs: Number(e.target.value) || 3 })}
            />
          </label>
          <label className="field">
            <span>無音とみなす音量(dBFS)</span>
            <input
              type="number"
              min={-90}
              max={-10}
              step={5}
              value={settings.silence_threshold_db}
              onChange={(e) => update({ silence_threshold_db: Number(e.target.value) || -50 })}
            />
          </label>
        </div>
      </section>

      <section>
        <h2>文字起こし</h2>
        <label className="field">
          <span>言語</span>
          <select value={settings.language} onChange={(e) => update({ language: e.target.value })}>
            {LANGUAGES.map(([code, label]) => (
              <option key={code} value={code}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <label className="check">
          <input type="checkbox" checked={settings.live_enabled} onChange={(e) => update({ live_enabled: e.target.checked })} />
          録音中にライブ表示する(仮のテキスト。録音中も PC の負荷が上がります)
        </label>
        <label className="check">
          <input
            type="checkbox"
            checked={settings.use_gpu && (backend?.gpu_backends.length ?? 0) > 0}
            onChange={(e) => update({ use_gpu: e.target.checked })}
            disabled={backend?.gpu_backends.length === 0}
          />
          GPU を使う
          <span className="muted small">
            {backend && (backend.gpu_backends.length > 0 ? `(このビルド: ${backend.gpu_backends.join(" / ")})` : "(このビルドは CPU のみ)")}
          </span>
        </label>
        {backend && backend.gpu_backends.length > 0 && (
          <p className="muted small">
            {backend.gpu_backends.includes("Vulkan") && backend.gpu_devices.length === 0
              ? "GPU が見つからないため CPU で文字起こしします。"
              : "ノート PC の内蔵 GPU などでは CPU のほうが速いことがあります。遅いと感じたら OFF にして比べてください。"}
          </p>
        )}
        <VocabularyEditor vocabulary={settings.vocabulary} update={update} />
      </section>

      <section>
        <h2>モデル</h2>
        <ModelManager settings={settings} update={update} />
      </section>

      {backend && (
        <section>
          <h2>実行環境</h2>
          <p className="muted small">
            simplewhisper {backend.app_version}
            {backend.build_id && ` (${backend.build_id})`} ・ whisper.cpp {backend.whisper_version}
            {backend.gpu_devices.length > 0 && ` ・ GPU: ${backend.gpu_devices.join(", ")}`}
          </p>
          <details>
            <summary className="small">詳細</summary>
            <code className="sysinfo">{backend.system_info}</code>
          </details>
        </section>
      )}
    </div>
  );
}
