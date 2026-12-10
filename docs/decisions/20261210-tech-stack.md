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
- Windows の標準の配布物は **Vulkan 版 1 つ**。Vulkan 版には CPU の処理も入っていて、設定画面の「GPU を使う」で起動中に CPU と GPU を切り替えられる。GPU が見つからなければ whisper.cpp が CPU で動かす。CUDA 版は NVIDIA の PC 向けの追加の版として別に配る
- 推論エンジンはインタフェースの裏に置き、whisper.cpp 以外のエンジンを足せる形にする

## 理由

- whisper.cpp だけで CPU・CUDA・Vulkan・Metal を賄える。Windows と macOS の両方で GPU を使うという要件を、1 つのライブラリで満たせる
- 常駐アプリなので、待機中のメモリと CPU を小さくしたい。Tauri は OS の WebView を使うので、Electron より軽い
- 同じ構成(Tauri + whisper.cpp)のオープンソースアプリ Handy(cjpais/Handy)があり、ホットキーやクリップボードの扱い、OS ごとの落とし穴を参照できる

## 不採用案と理由(逆戻りガード)

- **Python + faster-whisper + Qt(PySide6)** — 開発は最も速い。しかし faster-whisper(CTranslate2)は macOS の GPU(Metal)に対応しておらず、Mac では CPU しか使えない。CUDA ライブラリを同梱すると配布物が数 GB になり、常駐時のメモリも大きい
- **Electron + whisper.cpp**(OpenWhispr の構成) — UI は作りやすいが、常駐させるには重い。ネイティブアドオンのビルド管理も Rust と同程度に手間がかかる
- **CPU 版を別に配る** — Vulkan 版が CPU も兼ねるので要らない。Vulkan 版が起動しないのは `vulkan-1.dll`(GPU ドライバに付いてくる)が無い PC だけで、普通の Windows PC には入っている
- **CPU / Vulkan / CUDA を 1 つの配布物にまとめる**(ggml の `GGML_BACKEND_DL` で、使える GPU の DLL を実行時に読み込む。llama.cpp の配布方式) — whisper-rs-sys は静的リンク前提で、whisper.cpp のビルドを自前で組み直す必要がある。CUDA の DLL(cuBLAS など)を同梱すると数百 MB になり、Artifacts の無料枠(500MB)にも収まらない。手間に対して得るものが少ない
- **GPU を CUDA だけ、または Vulkan だけにする** — CUDA だけでは NVIDIA 以外の GPU が使えない。Vulkan だけでは NVIDIA で CUDA より遅くなる可能性がある。ユーザー要件として両対応にした

## 前提と再検討の条件

- 開発機(Windows、Intel UHD 620)に NVIDIA GPU と Mac がない。CUDA と Metal はこの開発機で動作確認できず、他の人の環境で確認する前提
- Vulkan 版の実行ファイルは `vulkan-1.dll` を起動時に読み込む(dumpbin で確認)。CUDA 版は CUDA の DLL を起動時に読み込むので、CUDA Toolkit 12 が無い PC では起動しない
- 開発機の内蔵 GPU(Intel UHD 620)では Vulkan のほうが CPU より遅かった(8 秒の音声で GPU 9.7 秒 / CPU 3.6 秒)。「GPU を使う」の既定は ON のままにし、設定画面に「内蔵 GPU では CPU のほうが速いことがある」と出している。内蔵 GPU の利用者が多いと分かったら既定値を見直す
- CUDA の DLL を同梱できる配布経路(容量の大きい置き場、有料プランなど)ができたら、実行時読み込みで 1 つにまとめる案を見直す
- whisper.cpp や whisper-rs の保守が止まるか、日本語精度で明らかに勝る別エンジンが出たら、エンジン部分を見直す
