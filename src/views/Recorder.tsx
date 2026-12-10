import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import {
  api,
  EVENTS,
  formatDuration,
  hotkeyLabel,
  type LevelEvent,
  type LiveEvent,
  type ModelStatus,
  processingLabel,
  type Settings,
  type Status,
} from "../api";
import { LevelMeter, Waveform } from "../components/Meter";
import { ResultPanel } from "../components/ResultPanel";

const WAVE_HISTORY = 400; // 20 s of 50 ms level events

function RecordingView(props: { status: Extract<Status, { state: "recording" }>; settings: Settings }) {
  const { status, settings } = props;
  const [level, setLevel] = useState<LevelEvent | null>(null);
  const [wave, setWave] = useState<number[]>([]);
  const [live, setLive] = useState<LiveEvent | null>(null);

  useEffect(() => {
    const unlisteners = [
      listen<LevelEvent>(EVENTS.level, (e) => {
        setLevel(e.payload);
        setWave((w) => [...w.slice(-(WAVE_HISTORY - 1)), e.payload.wave]);
      }),
      listen<LiveEvent>(EVENTS.live, (e) => setLive(e.payload)),
    ];
    return () => {
      for (const u of unlisteners) u.then((f) => f());
    };
  }, []);

  const silentSecs = (level?.silent_ms ?? 0) / 1000;
  const warnSilent = !status.paused && silentSecs >= settings.silence_warning_secs;

  return (
    <div className="recording">
      <div className="rec-header">
        <span className={status.paused ? "rec-dot paused" : "rec-dot"} aria-hidden />
        <span className="rec-time">{formatDuration(level?.elapsed_ms ?? 0)}</span>
        <span className="rec-device" title={status.device_name}>
          🎤 {status.device_name}
        </span>
      </div>
      {processingLabel(status.processing) && <p className="rec-processing">{processingLabel(status.processing)}</p>}
      {status.processing.note && <div className="banner banner-warn">{status.processing.note}</div>}

      <Waveform values={wave} thresholdDb={settings.silence_threshold_db} />
      <LevelMeter
        rmsDb={status.paused ? -100 : (level?.rms_db ?? -100)}
        peakDb={status.paused ? -100 : (level?.peak_db ?? -100)}
        thresholdDb={settings.silence_threshold_db}
      />

      {status.paused && <div className="banner">一時停止中です。再開するまで音声は録音されません。</div>}
      {level?.device_error && <div className="banner banner-error">マイクのエラー: {level.device_error}</div>}
      {level?.no_data && (
        <div className="banner banner-error">
          マイクから音声データが届いていません。デバイスが外れたか、他のアプリが使用中の可能性があります。
        </div>
      )}
      {!level?.no_data && warnSilent && (
        <div className="banner banner-warn">
          {Math.floor(silentSecs)} 秒間、音声が入っていません。マイク「{status.device_name}」の選択や、OS
          の入力音量・ミュートを確認してください。
        </div>
      )}
      {level?.clipping && (
        <div className="banner banner-warn">音が大きすぎて割れています。マイクから少し離れるか、入力音量を下げてください。</div>
      )}

      {status.live && (
        <div className="live-text" aria-live="polite">
          {live ? (
            <>
              <span>{live.committed}</span>
              <span className="tentative">{live.tentative}</span>
            </>
          ) : (
            <span className="muted">ライブ表示を準備中…</span>
          )}
        </div>
      )}

      <div className="row center">
        <button type="button" className="primary stop" onClick={() => api.stopRecording()}>
          停止して文字起こし
        </button>
        <button type="button" onClick={() => api.pauseRecording(!status.paused)}>
          {status.paused ? "再開" : "一時停止"}
        </button>
        <button type="button" onClick={() => api.cancelRecording()}>
          取り消し(Esc)
        </button>
      </div>
      <p className="hint">
        {settings.record_mode === "hold" ? "ホットキーを離すと停止します" : `${hotkeyLabel(settings.hotkey)} でも停止できます`}
      </p>
    </div>
  );
}

function IdleView(props: { settings: Settings; models: ModelStatus[]; onOpenSettings: () => void; message?: string | null }) {
  const { settings, models, onOpenSettings, message } = props;
  const model = models.find((m) => m.id === settings.model);
  const modelMissing = models.length > 0 && !model?.downloaded;
  return (
    <div className="idle">
      {message && <div className="banner">{message}</div>}
      {modelMissing && (
        <div className="banner banner-warn">
          文字起こし用のモデル「{model?.label ?? settings.model}」がまだありません。
          <button type="button" className="link" onClick={onOpenSettings}>
            設定でダウンロード
          </button>
        </div>
      )}
      <button type="button" className="record-button" onClick={() => api.startRecording()} aria-label="録音開始">
        <span className="record-icon" />
      </button>
      <p className="hint">
        <kbd>{hotkeyLabel(settings.hotkey)}</kbd>
        {settings.record_mode === "hold" ? " を押している間だけ録音" : " で録音開始 / 停止"}
      </p>
      <p className="muted small">
        モデル {model?.label ?? settings.model} ・ 言語 {settings.language === "auto" ? "自動" : settings.language}
        {settings.live_enabled && " ・ ライブ表示 ON"}
      </p>
    </div>
  );
}

export function Recorder(props: {
  status: Status;
  settings: Settings;
  onSegmentNewlinesChange: (on: boolean) => void;
  onOpenSettings: () => void;
  onOpenHistory: (id: string) => void;
}) {
  const { status, settings, onSegmentNewlinesChange, onOpenSettings, onOpenHistory } = props;
  const [models, setModels] = useState<ModelStatus[]>([]);

  // Refresh model availability whenever we come back to idle.
  useEffect(() => {
    if (status.state === "idle" || status.state === "cancelled" || status.state === "error") {
      api.listModels().then(setModels);
    }
  }, [status.state]);

  switch (status.state) {
    case "starting":
      return <div className="center-box muted">マイクを準備中…</div>;
    case "recording":
      return <RecordingView status={status} settings={settings} />;
    case "transcribing":
      return (
        <div className="center-box">
          <div className="spinner" aria-hidden />
          <p>
            文字起こし中…({formatDuration(status.duration_ms)} の音声 / モデル {status.model})
          </p>
          <button type="button" onClick={() => api.cancelRecording()}>
            中止
          </button>
        </div>
      );
    case "done":
      return (
        <div>
          <ResultPanel entry={status.entry} segmentNewlines={settings.segment_newlines} onSegmentNewlinesChange={onSegmentNewlinesChange} />
          <div className="row center">
            <button type="button" onClick={() => api.startRecording()}>
              新しく録音
            </button>
          </div>
        </div>
      );
    case "error":
      return (
        <div>
          <div className="banner banner-error">{status.message}</div>
          {status.entry_id && (
            <p>
              音声は保存されています。
              <button type="button" className="link" onClick={() => status.entry_id && onOpenHistory(status.entry_id)}>
                履歴で開く
              </button>
            </p>
          )}
          <IdleView settings={settings} models={models} onOpenSettings={onOpenSettings} />
        </div>
      );
    case "cancelled":
      return <IdleView settings={settings} models={models} onOpenSettings={onOpenSettings} message={status.reason ?? "取り消しました"} />;
    default:
      return <IdleView settings={settings} models={models} onOpenSettings={onOpenSettings} />;
  }
}
