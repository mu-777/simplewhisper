---
status: accepted
date: 2026-12-10
updated: 2026-12-10
tags: [stack, inference, gpu]
---

# 技術スタック: Tauri 2 + whisper.cpp(2026-12-10 決定)

Windows / macOS 向けの常駐型ローカル文字起こしアプリを何で作るか。アプリ枠組み・推論エンジン・GPU 対応の範囲を決める。

## 決定

- アプリ枠組みは **Tauri 2**(Rust バックエンド + React/TypeScript の Web UI、Vite、lint と整形は Biome)。録音・推論・OS 連携(ホットキー・トレイ・クリップボード)は Rust 側に置き、UI は表示と操作だけにする
- 録音は cpal、リサンプルは rubato(FFT 方式。間引きだけだと折り返し雑音が出る)
- 推論は **whisper.cpp を Rust から whisper-rs で呼ぶ**。モデルは GGML 形式
- GPU は **CPU / CUDA / Vulkan(Windows)/ Metal(macOS)** すべてに対応する。CUDA と Vulkan はどちらか一方ではなく両方ビルドできるようにする
- 推論エンジンはインタフェースの裏に置き、whisper.cpp 以外のエンジンを足せる形にする

## 理由

- whisper.cpp だけで CPU・CUDA・Vulkan・Metal を賄える。Windows と macOS の両方で GPU を使うという要件を、1 つのライブラリで満たせる
- 常駐アプリなので、待機中のメモリと CPU を小さくしたい。Tauri は OS の WebView を使うので、Electron より軽い
- 同じ構成(Tauri + whisper.cpp)のオープンソースアプリ Handy(cjpais/Handy)があり、ホットキーやクリップボードの扱い、OS ごとの落とし穴を参照できる

## 不採用案と理由(逆戻りガード)

- **Python + faster-whisper + Qt(PySide6)** — 開発は最も速い。しかし faster-whisper(CTranslate2)は macOS の GPU(Metal)に対応しておらず、Mac では CPU しか使えない。CUDA ライブラリを同梱すると配布物が数 GB になり、常駐時のメモリも大きい
- **Electron + whisper.cpp**(OpenWhispr の構成) — UI は作りやすいが、常駐させるには重い。ネイティブアドオンのビルド管理も Rust と同程度に手間がかかる
- **GPU を CUDA だけ、または Vulkan だけにする** — CUDA だけでは NVIDIA 以外の GPU が使えない。Vulkan だけでは NVIDIA で CUDA より遅くなる可能性がある。ユーザー要件として両対応にした

## 前提と再検討の条件

- 開発機(Windows、Intel UHD 620)に NVIDIA GPU と Mac がない。CUDA と Metal はこの開発機で動作確認できず、他の人の環境で確認する前提
- CUDA と Vulkan を 1 つの配布物にまとめる(ggml の実行時バックエンド読み込み)か、版を分けて配布するかは未決。whisper-rs でどこまでできるかを確認してから決める。なお、CUDA を静的に組み込んだ実行ファイルは NVIDIA ドライバの DLL に依存するため、NVIDIA GPU のない PC では起動できない見込み。1 つにまとめるなら実行時読み込みが前提になる
- whisper.cpp や whisper-rs の保守が止まるか、日本語精度で明らかに勝る別エンジンが出たら、エンジン部分を見直す
