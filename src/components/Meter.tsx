import { useEffect, useRef } from "react";

const FLOOR_DB = -60;

function dbToFraction(db: number): number {
  return Math.min(1, Math.max(0, (db - FLOOR_DB) / -FLOOR_DB));
}

/** Horizontal input level bar: RMS fill plus a peak tick, with the silence threshold marked. */
export function LevelMeter(props: { rmsDb: number; peakDb: number; thresholdDb: number }) {
  const { rmsDb, peakDb, thresholdDb } = props;
  const level = dbToFraction(rmsDb);
  const tone = rmsDb < thresholdDb ? "low" : peakDb > -3 ? "hot" : "ok";
  return (
    <div className="meter" title={`入力レベル ${Math.round(rmsDb)} dBFS`} aria-hidden="true">
      <div className={`meter-fill meter-${tone}`} style={{ width: `${level * 100}%` }} />
      <div className="meter-peak" style={{ left: `${dbToFraction(peakDb) * 100}%` }} />
      <div className="meter-threshold" style={{ left: `${dbToFraction(thresholdDb) * 100}%` }} title="これより小さい音は無音とみなします" />
    </div>
  );
}

/** Scrolling waveform of recent peak values (one value per 50 ms level event). */
export function Waveform(props: { values: number[]; thresholdDb: number }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const { values, thresholdDb } = props;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (canvas.width !== width * dpr || canvas.height !== height * dpr) {
      canvas.width = width * dpr;
      canvas.height = height * dpr;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    const styles = getComputedStyle(canvas);
    const mid = height / 2;
    const threshold = 10 ** (thresholdDb / 20);

    ctx.strokeStyle = styles.getPropertyValue("--wave-axis");
    ctx.beginPath();
    ctx.moveTo(0, mid);
    ctx.lineTo(width, mid);
    ctx.stroke();

    const bar = 3;
    const slots = Math.floor(width / bar);
    const visible = values.slice(-slots);
    const offset = slots - visible.length;
    visible.forEach((v, i) => {
      // sqrt scaling keeps quiet speech visible without clipping loud speech.
      const h = Math.max(1, Math.sqrt(Math.min(1, v)) * (height - 4));
      ctx.fillStyle = styles.getPropertyValue(v < threshold ? "--wave-quiet" : "--wave-color");
      ctx.fillRect((offset + i) * bar, mid - h / 2, bar - 1, h);
    });
  }, [values, thresholdDb]);

  return <canvas ref={canvasRef} className="waveform" aria-label="波形" />;
}
