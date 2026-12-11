import { save } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import {
  api,
  errorMessage,
  formatDuration,
  type HistoryEntry,
  type ModelStatus,
  processingLabel,
  type Segment,
  transcriptText,
} from "../api";

function fileStem(entry: HistoryEntry): string {
  return `simplewhisper-${entry.id}`;
}

function AudioPlayer({ id }: { id: string }) {
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let objectUrl: string | null = null;
    let alive = true;
    api
      .getAudio(id)
      .then((buf) => {
        if (!alive) return;
        objectUrl = URL.createObjectURL(new Blob([buf], { type: "audio/wav" }));
        setUrl(objectUrl);
      })
      .catch((e) => alive && setError(errorMessage(e)));
    return () => {
      alive = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [id]);

  if (error) return <p className="muted">音声を読み込めません: {error}</p>;
  if (!url) return <p className="muted">音声を読み込み中…</p>;
  // biome-ignore lint/a11y/useMediaCaption: user's own recording; the transcript is shown alongside
  return <audio className="player" controls src={url} />;
}

/** True if `text` is the transcript as generated (in either line-break mode), i.e. not edited by hand. */
function isGenerated(text: string, segments: Segment[]): boolean {
  return text === transcriptText(segments, false) || text === transcriptText(segments, true);
}

/** What the text box shows for a stored text: an unedited transcript follows the line-break setting. */
function displayText(stored: string, segments: Segment[], newlines: boolean): string {
  return isGenerated(stored, segments) ? transcriptText(segments, newlines) : stored;
}

/** Editable transcription result with copy / save / replay / re-transcribe. */
export function ResultPanel(props: {
  entry: HistoryEntry;
  segmentNewlines: boolean;
  onSegmentNewlinesChange: (on: boolean) => void;
  busy?: boolean;
  onChange?: (e: HistoryEntry) => void;
}) {
  const { entry, segmentNewlines, onSegmentNewlinesChange, busy, onChange } = props;
  const segments = entry.transcript.segments;
  const [text, setText] = useState(() => displayText(entry.text, segments, segmentNewlines));
  const [notice, setNotice] = useState<string | null>(null);
  const [models, setModels] = useState<ModelStatus[]>([]);
  const [model, setModel] = useState(entry.model);
  const [showSegments, setShowSegments] = useState(false);

  useEffect(() => setText(displayText(entry.text, segments, segmentNewlines)), [entry.text, segments, segmentNewlines]);
  useEffect(() => {
    Promise.all([api.listModels(), api.getSettings()]).then(([m, s]) => {
      const downloaded = m.filter((x) => x.downloaded);
      setModels(downloaded);
      const preferred = downloaded.some((x) => x.id === s.model) ? s.model : downloaded[0]?.id;
      setModel((cur) => (downloaded.some((x) => x.id === cur) ? cur : (preferred ?? "")));
    });
  }, []);

  const flash = (msg: string) => {
    setNotice(msg);
    window.setTimeout(() => setNotice(null), 2000);
  };

  const persist = async () => {
    if (text === entry.text) return;
    try {
      onChange?.(await api.updateHistoryText(entry.id, text));
    } catch (e) {
      flash(`保存できません: ${errorMessage(e)}`);
    }
  };

  // Rebuilds the text from the segments in the chosen mode; the choice also applies to later results.
  const toggleNewlines = async (on: boolean) => {
    if (!isGenerated(text, segments) && !window.confirm("編集した内容を破棄して、区間から作り直しますか?")) return;
    const next = transcriptText(segments, on);
    setText(next);
    onSegmentNewlinesChange(on);
    if (next === entry.text) return;
    try {
      onChange?.(await api.updateHistoryText(entry.id, next));
    } catch (e) {
      flash(`保存できません: ${errorMessage(e)}`);
    }
  };

  const copy = async () => {
    await api.copyText(text);
    flash("クリップボードにコピーしました");
  };

  const saveText = async () => {
    const path = await save({ defaultPath: `${fileStem(entry)}.txt`, filters: [{ name: "テキスト", extensions: ["txt"] }] });
    if (!path) return;
    try {
      await api.saveText(path, text);
      flash("テキストを保存しました");
    } catch (e) {
      flash(`保存できません: ${errorMessage(e)}`);
    }
  };

  const saveAudio = async () => {
    const path = await save({ defaultPath: `${fileStem(entry)}.wav`, filters: [{ name: "WAV", extensions: ["wav"] }] });
    if (!path) return;
    try {
      await api.exportAudio(entry.id, path);
      flash("音声を保存しました");
    } catch (e) {
      flash(`保存できません: ${errorMessage(e)}`);
    }
  };

  const retranscribe = async () => {
    try {
      await api.retranscribe(entry.id, model);
    } catch (e) {
      flash(errorMessage(e));
    }
  };

  return (
    <div className="result">
      {entry.warning && <div className="banner banner-warn">{entry.warning}</div>}
      <textarea
        className="result-text"
        value={text}
        placeholder={entry.warning ? "" : "(認識結果なし)"}
        onChange={(e) => setText(e.target.value)}
        onBlur={persist}
      />
      <label className="check">
        <input type="checkbox" checked={segmentNewlines} onChange={(e) => toggleNewlines(e.target.checked)} />
        区間ごとに改行する
      </label>
      <div className="row">
        <button type="button" className="primary" onClick={copy} disabled={!text}>
          コピー
        </button>
        <button type="button" onClick={saveText} disabled={!text}>
          テキストを保存
        </button>
        <button type="button" onClick={saveAudio}>
          音声を保存
        </button>
        {notice && <span className="notice">{notice}</span>}
      </div>
      <AudioPlayer id={entry.id} />
      <div className="row">
        <select value={model} onChange={(e) => setModel(e.target.value)} aria-label="再認識に使うモデル">
          {models.map((m) => (
            <option key={m.id} value={m.id}>
              {m.label}
            </option>
          ))}
        </select>
        <button type="button" onClick={retranscribe} disabled={busy || !model}>
          このモデルで認識し直す
        </button>
      </div>
      <p className="meta">
        長さ {formatDuration(entry.duration_ms)}
        {entry.model && ` ・ モデル ${entry.model} ・ 処理 ${(entry.processing_ms / 1000).toFixed(1)} 秒`}
        {entry.transcript.language && ` ・ 言語 ${entry.transcript.language}`}
        {` ・ マイク ${entry.device_name}`}
        {processingLabel(entry.audio_processing) && ` ・ ${processingLabel(entry.audio_processing)}`}
      </p>
      {entry.transcript.segments.length > 0 && (
        <details open={showSegments} onToggle={(e) => setShowSegments(e.currentTarget.open)}>
          <summary>区間ごとに見る({entry.transcript.segments.length})</summary>
          <ol className="segments">
            {entry.transcript.segments.map((s) => (
              <li key={`${s.start_ms}-${s.end_ms}`}>
                <span className="ts">
                  {formatDuration(s.start_ms)}–{formatDuration(s.end_ms)}
                </span>
                {s.speaker && <span className="speaker">{s.speaker}</span>}
                {s.text}
              </li>
            ))}
          </ol>
        </details>
      )}
    </div>
  );
}
