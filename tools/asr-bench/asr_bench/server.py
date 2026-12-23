"""Local web server: the UI (static/) and its API. Listens on 127.0.0.1 only."""

from __future__ import annotations

import asyncio
import json
import os
import platform
import threading
import uuid
import webbrowser

import numpy as np
import psutil
import uvicorn
from fastapi import FastAPI, File, Form, HTTPException, Request, UploadFile, WebSocket, WebSocketDisconnect
from fastapi.responses import FileResponse
from fastapi.staticfiles import StaticFiles

from . import catalog, clips, paths, realtime, results
from .batch import Job
from .engines import whisper_cpp

app = FastAPI(title="ASR Bench")
JOBS: dict[str, Job] = {}


def _cpu_name() -> str:
    if platform.system() == "Windows":
        try:
            import winreg

            key = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
            return winreg.QueryValueEx(key, "ProcessorNameString")[0].strip()
        except OSError:
            pass
    return platform.processor() or platform.machine()


@app.get("/api/system")
def system() -> dict:
    return {
        "cpu": _cpu_name(),
        "cores_logical": psutil.cpu_count(),
        "cores_physical": psutil.cpu_count(logical=False),
        "memory": psutil.virtual_memory().total,
        "os": f"{platform.system()} {platform.release()}",
        "workers": whisper_cpp.workers(),
        "default_worker": whisper_cpp.default_worker(),
    }


# --- models ---------------------------------------------------------------------------------


@app.get("/api/models")
def models() -> list[dict]:
    measured = results.latest_model_stats()
    out = []
    for m in catalog.CATALOG:
        p = catalog.PROGRESS.get(m.id)
        location = None
        if m.engine == "whisper_cpp" and (f := catalog.whisper_file(m)):
            location = "app" if f.parent == paths.APP_MODELS else "bench"
        out.append(
            {
                "id": m.id,
                "label": m.label,
                "engine": m.engine,
                "size_mb": m.size_mb,
                "note": m.note,
                "languages": m.languages,
                "traits": catalog.TRAITS.get(m.id, ("", None))[0],
                "punctuation": catalog.TRAITS.get(m.id, ("", None))[1],
                "measured": measured.get(m.id),
                "installed": catalog.installed(m),
                "location": location,
                "progress": p.__dict__ if p and p.stage != "done" else None,
            }
        )
    return out


@app.post("/api/models/{model_id}/download")
def download(model_id: str) -> dict:
    m = catalog.BY_ID.get(model_id)
    if not m:
        raise HTTPException(404)
    catalog.start_download(m)
    return {"ok": True}


# --- clips ----------------------------------------------------------------------------------


@app.get("/api/clips")
def list_clips() -> list[dict]:
    return clips.list_all()


@app.post("/api/clips/upload")
async def upload_clip(file: UploadFile = File(...), name: str = Form(""), reference: str = Form("")) -> dict:
    data = await file.read()
    try:
        return await asyncio.to_thread(clips.create_from_file, data, file.filename or "audio", name, reference)
    except Exception as e:
        raise HTTPException(400, str(e)) from e


@app.post("/api/clips/raw")
async def raw_clip(request: Request, name: str = "", reference: str = "") -> dict:
    """Float32 16 kHz mono samples recorded in the browser."""
    samples = np.frombuffer(await request.body(), dtype="<f4").copy()
    return clips.create(samples, name or "録音", reference, source="mic")


@app.put("/api/clips/{clip_id}")
async def update_clip(clip_id: str, request: Request) -> dict:
    body = await request.json()
    return clips.update(clip_id, body.get("name"), body.get("reference"))


@app.delete("/api/clips/{clip_id}")
def delete_clip(clip_id: str) -> dict:
    clips.delete(clip_id)
    return {"ok": True}


@app.get("/api/clips/{clip_id}/audio")
def clip_audio(clip_id: str) -> FileResponse:
    return FileResponse(clips.audio_path(clip_id), media_type="audio/wav")


@app.get("/api/app-history")
def app_history() -> list[dict]:
    return clips.app_history()


@app.post("/api/app-history/{entry_id}/import")
def import_history(entry_id: str) -> dict:
    return clips.import_app(entry_id)


# --- batch ----------------------------------------------------------------------------------


@app.post("/api/batch")
async def start_batch(request: Request) -> dict:
    body = await request.json()
    if not body.get("clips") or not body.get("models"):
        raise HTTPException(400, "音声とモデルを 1 つ以上選んでください")
    job = Job(body["clips"], body["models"], body.get("options", {}))
    job_id = uuid.uuid4().hex[:8]
    JOBS[job_id] = job
    threading.Thread(target=job.run, daemon=True).start()
    return {"job": job_id}


@app.get("/api/batch/{job_id}")
def batch_status(job_id: str) -> dict:
    job = JOBS.get(job_id)
    if not job:
        raise HTTPException(404)
    return job.snapshot()


@app.post("/api/batch/{job_id}/cancel")
def batch_cancel(job_id: str) -> dict:
    if job := JOBS.get(job_id):
        job.cancel()
    return {"ok": True}


# --- results --------------------------------------------------------------------------------


@app.get("/api/results")
def list_results() -> list[dict]:
    return results.list_all()


@app.get("/api/results/{result_id}")
def get_result(result_id: str) -> dict:
    return results.get(result_id)


@app.delete("/api/results/{result_id}")
def delete_result(result_id: str) -> dict:
    results.delete(result_id)
    return {"ok": True}


# --- realtime -------------------------------------------------------------------------------


@app.get("/api/strategies")
def strategies() -> list[dict]:
    return [s.describe() for s in realtime.STRATEGIES.values()]


@app.websocket("/api/realtime")
async def realtime_ws(ws: WebSocket) -> None:
    """Client sends {"type": "start", ...}, then (mic) binary float32 chunks, then {"type": "stop"}."""
    await ws.accept()
    lock = asyncio.Lock()

    async def send(msg: dict) -> None:
        async with lock:
            await ws.send_text(json.dumps(msg, ensure_ascii=False))

    session: realtime.Session | None = None
    task: asyncio.Task | None = None
    try:
        while True:
            msg = await ws.receive()
            if msg["type"] == "websocket.disconnect":
                break
            if msg.get("bytes") is not None:
                if session:
                    session.push_audio(np.frombuffer(msg["bytes"], dtype="<f4").copy())
                continue
            data = json.loads(msg.get("text") or "{}")
            if data.get("type") == "start" and task is None:
                session = realtime.Session(send, data)

                async def run(s: realtime.Session = session) -> None:
                    try:
                        result = await s.run()
                        await send({"type": "done", "result": result})
                    except Exception as e:
                        await send({"type": "error", "message": str(e), "fatal": True})

                task = asyncio.create_task(run())
            elif data.get("type") == "stop" and session:
                session.stop_requested.set()
    except WebSocketDisconnect:
        pass
    finally:
        if session:
            session.stop_requested.set()
        if task:
            try:
                await asyncio.wait_for(task, timeout=120)
            except Exception:
                task.cancel()


# --- UI -------------------------------------------------------------------------------------

app.mount("/", StaticFiles(directory=paths.STATIC, html=True), name="static")


def main() -> None:
    paths.ensure_dirs()
    port = int(os.environ.get("ASR_BENCH_PORT", "8765"))
    url = f"http://127.0.0.1:{port}/"
    print(f"ASR Bench: {url}")
    # Find the app's worker builds now (an old build can take 30 s to rule out).
    threading.Thread(target=whisper_cpp.workers, daemon=True).start()
    if not os.environ.get("ASR_BENCH_NO_BROWSER"):
        threading.Timer(1.0, lambda: webbrowser.open(url)).start()
    uvicorn.run(app, host="127.0.0.1", port=port, log_level="warning")
