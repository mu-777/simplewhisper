import { useCallback, useEffect, useState } from "react";
import { api, errorMessage, formatDuration, type HistoryEntry, type Status } from "../api";
import { ResultPanel } from "../components/ResultPanel";

function formatDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleString();
}

export function History(props: {
  status: Status;
  selectedId: string | null;
  onSelect: (id: string | null) => void;
  segmentNewlines: boolean;
  onSegmentNewlinesChange: (on: boolean) => void;
}) {
  const { status, selectedId, onSelect, segmentNewlines, onSegmentNewlinesChange } = props;
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(() => {
    api
      .listHistory()
      .then(setEntries)
      .catch((e) => setError(errorMessage(e)));
  }, []);

  // Reload when a transcription finishes (also covers re-transcription from the detail view).
  useEffect(() => {
    if (status.state !== "transcribing") reload();
  }, [status.state, reload]);

  const selected = entries.find((e) => e.id === selectedId) ?? null;

  if (selected) {
    const busy = status.state === "transcribing" || status.state === "recording";
    return (
      <div>
        <div className="row">
          <button type="button" onClick={() => onSelect(null)}>
            ← 一覧へ
          </button>
          <span className="muted">{formatDate(selected.created_at)}</span>
          <span className="spacer" />
          <button
            type="button"
            className="danger"
            onClick={async () => {
              if (!window.confirm("この録音と文字起こしを削除しますか?")) return;
              await api.deleteHistory(selected.id);
              onSelect(null);
              reload();
            }}
          >
            削除
          </button>
        </div>
        {status.state === "transcribing" && <div className="banner">認識し直しています…</div>}
        <ResultPanel
          key={`${selected.id}-${selected.model}-${selected.processing_ms}`}
          entry={selected}
          segmentNewlines={segmentNewlines}
          onSegmentNewlinesChange={onSegmentNewlinesChange}
          busy={busy}
          onChange={(e) => setEntries((list) => list.map((x) => (x.id === e.id ? e : x)))}
        />
      </div>
    );
  }

  return (
    <div>
      {error && <div className="banner banner-error">{error}</div>}
      {entries.length === 0 && <p className="muted center-box">まだ履歴はありません</p>}
      <ul className="history-list">
        {entries.map((e) => (
          <li key={e.id}>
            <button type="button" className="history-item" onClick={() => onSelect(e.id)}>
              <span className="history-meta">
                {formatDate(e.created_at)} ・ {formatDuration(e.duration_ms)}
                {e.warning && <span className="badge-warn">要確認</span>}
              </span>
              <span className="history-text">{e.text || e.warning || "(テキストなし)"}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
