import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { api, EVENTS, type Settings as SettingsT, type Status, type View } from "./api";
import { History } from "./views/History";
import { Recorder } from "./views/Recorder";
import { Settings } from "./views/Settings";
import "./App.css";

const TABS: [View, string][] = [
  ["recorder", "録音"],
  ["history", "履歴"],
  ["settings", "設定"],
];

export default function App() {
  const [view, setView] = useState<View>("recorder");
  const [status, setStatus] = useState<Status>({ state: "idle" });
  const [settings, setSettings] = useState<SettingsT | null>(null);
  const [historyId, setHistoryId] = useState<string | null>(null);

  useEffect(() => {
    api.getSettings().then(setSettings);
    api.getStatus().then(setStatus);
    const unlisteners = [
      listen<Status>(EVENTS.status, (e) => {
        setStatus(e.payload);
        // A new recording always brings the recorder to the front.
        if (e.payload.state === "starting") setView("recorder");
      }),
      listen<View>(EVENTS.navigate, (e) => setView(e.payload)),
    ];
    return () => {
      for (const u of unlisteners) u.then((f) => f());
    };
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (status.state === "recording" || status.state === "starting" || status.state === "transcribing") {
        api.cancelRecording();
      } else {
        api.hideWindow();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [status.state]);

  if (!settings) return null;

  const setSegmentNewlines = async (on: boolean) => {
    setSettings(await api.setSettings({ ...settings, segment_newlines: on }));
  };

  return (
    <div className="app">
      <nav className="tabs">
        {TABS.map(([id, label]) => (
          <button key={id} type="button" className={view === id ? "tab active" : "tab"} onClick={() => setView(id)}>
            {label}
            {id === "recorder" && status.state === "recording" && <span className="tab-rec" role="img" aria-label="録音中" />}
          </button>
        ))}
      </nav>
      <main className="content">
        {view === "recorder" && (
          <Recorder
            status={status}
            settings={settings}
            onSegmentNewlinesChange={setSegmentNewlines}
            onOpenSettings={() => setView("settings")}
            onOpenHistory={(id) => {
              setHistoryId(id);
              setView("history");
            }}
          />
        )}
        {view === "history" && (
          <History
            status={status}
            selectedId={historyId}
            onSelect={setHistoryId}
            segmentNewlines={settings.segment_newlines}
            onSegmentNewlinesChange={setSegmentNewlines}
          />
        )}
        {view === "settings" && <Settings settings={settings} onSaved={setSettings} />}
      </main>
    </div>
  );
}
