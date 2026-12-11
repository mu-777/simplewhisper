---
status: accepted
date: 2026-12-10
updated: 2026-12-11
tags: [release, ci, build]
---

# ビルドとリリースの流れ(2026-12-10 決定)

配布物(Windows の標準版と CUDA 版、macOS 版)をどこで作り、どう人に渡し、どう公開するか。手順は `.claude/skills/pr-build` と `.claude/skills/release`。

## 決定

- 配布物は GitHub Actions(`.github/workflows/build.yml`)で作る。種類は win(Vulkan 版。CPU と設定で切り替える)/ win-cuda(NVIDIA 向けの追加の版)の NSIS インストーラと、mac-arm64(dmg)の 3 つ。GPU の対応は Cargo feature で切り替える(配布物を分ける理由は決定記録 tech-stack)
- PR の作成・push では check(lint・型チェック・Rust のテスト。Linux)だけを回す。配布物のビルドは PR にラベルを付けたときだけ走り、Artifacts(7 日)に置く。ラベル `build` は Windows の標準版と Mac 版、`build-cuda` は CUDA 版も作る(CUDA 版は 1 時間前後かかり、要るのは GPU まわりを確かめるときだけなので、既定では作らない)
- 版の正は `package.json` の `version`(`tauri.conf.json` が参照する)、リリースノートの正は `CHANGELOG.md`
- リリースの合図は「main に載った version の変化」。`release.yml` がタグを作り、`build.yml` を workflow_call で呼んで Release を公開する。タグは人もエージェントも打たない
- Windows のビルド(Vulkan 版・CUDA 版)は CMake のジェネレーターを Ninja(`CMAKE_GENERATOR=Ninja`)にし、短い target ディレクトリ(CI は `C:/t`)でビルドする。手元で Vulkan 版を作るときも同じ
- CUDA 版は CUDA 13(CI は 13.3.1)でビルドする。動かすには CUDA Toolkit 13 と、それに対応した NVIDIA ドライバが要る
- CUDA の対象 GPU 世代(`CMAKE_CUDA_ARCHITECTURES`)は、リリースでは Turing / Ampere / Ada / Hopper(75;86;89;90)、PR のビルドでは動作確認に使う GPU(RTX 3050 Laptop、8.6)だけにする。全世代のビルドは約 2 時間 20 分かかり、確認のたびに待つには長すぎる
- CI のビルドには `SIMPLEWHISPER_BUILD`(種類とコミット、またはタグ)を埋め込み、設定画面の「実行環境」に出す。版番号そのものは書き換えない

## 理由

- CUDA 版と Mac 版は開発機(NVIDIA GPU なし、Mac なし)では作れない。CI なら 3 種類を同じ手順で作れ、どのコミットのものか追える
- ビルドは時間がかかる(win 約 20 分、CUDA は PR で 1 時間前後、リリースで 2 時間以上)。push のたびに全種類を作ると runner が埋まり、check や次のビルドが待たされるので、ビルドは明示的な合図(ラベル)のときだけにした。CUDA 版は要るときだけ(ラベル `build-cuda`)にした。リポジトリは 2026-12-11 から public で、標準の runner の Actions 時間と Artifacts は無料(private だったときは Windows 2 倍・macOS 10 倍で数えられ、月 2,000 分の無料枠をすぐ使い切るのも理由だった)
- ラベルとリリースの合図を「PR の操作」と「main への版の変化」に置くと、workflow_dispatch や main・タグへの push の権限が無いクラウドセッションのエージェントでも、作業ブランチへの push と PR だけで完結する(mu-777/stepcut・dayglassbar と同じ方式)
- whisper.cpp の Vulkan 版は、シェーダー生成ツールを入れ子の CMake(ExternalProject)で作る。リポジトリの target の下だとパスが Windows の上限(260 文字、CMake のオブジェクトは 250 文字)を超え、Visual Studio ジェネレーターでは入れ子の MSBuild のファイル追跡も失敗した(パスを短くしても直らない)。Ninja + 短いディレクトリで通ることを開発機と CI で確認した
- CUDA 版は、Visual Studio ジェネレーターだと CUDA の Visual Studio 統合(BuildCustomizations の props)に頼る。runner の Visual Studio が 2026 になり、CUDA 12.9 の統合が入らずに落ちた。Ninja なら統合を使わず nvcc を直接呼ぶ。ただし CUDA 13.3 の nvcc も VS 2026 の MSVC(19.52)では異常終了する(`cudafe++` が ACCESS_VIOLATION)ので、CUDA 版だけ VS 2022 の runner(`windows-2022`)でビルドする。runner から VS 2022 が消える前に、新しい MSVC に対応した CUDA へ上げる
- 版番号に SHA を足す方式(stepcut)は、Tauri の Windows インストーラの版の制約(数字以外のプレリリース識別子)に引っかかるおそれがあるため、ビルド識別子を別の値として埋め込む形にした

## 不採用案と理由(逆戻りガード)

- **PR の push のたびに全種類をビルドする**(dayglassbar 方式) — CUDA は 1 時間以上かかり、runner が埋まる。動作確認したいときにだけ作れば足りる(private だった間は Actions の無料枠も理由だった)
- **タグの push でリリースのビルドを起動する** — GITHUB_TOKEN が作ったタグは workflow を起こさない。release.yml から workflow_call で直接呼ぶ
- **release.yml に paths フィルタを付ける** — CHANGELOG の確認で落ちたあと、package.json 以外を直した push でやり直せなくなる
- **非リリースのビルドで版番号に SHA を足す**(stepcut 方式) — 上記の Windows インストーラの版の制約。ビルド識別子は `SIMPLEWHISPER_BUILD` で渡す
- **Vulkan 版を Visual Studio ジェネレーターのままビルドする** — 入れ子の MSBuild が `MSB4184`(パス長)・`MSB6003`(link.exe のファイル追跡)で落ちる
- **CUDA 12.9 + Visual Studio ジェネレーターのままにする** — runner の Visual Studio 2026 に CUDA 12.9 の統合が無く、`No CUDA Toolkit integration found in Visual Studio` で落ちる
- **CUDA 版も windows-latest(VS 2026)でビルドする** — CUDA 13.3.1 + Ninja でも nvcc が MSVC 19.52 で異常終了する
- **CUDA 版に cuBLAS などの DLL を同梱する** — 今は見送り。cuBLAS だけで数百 MB あり、Artifacts の容量(無料プランで 500MB)に収まらない。当面、CUDA 版は CUDA Toolkit 13 が入った PC で動く前提

## 前提と再検討の条件

- リポジトリは public(Actions の時間と Artifacts は無料)。private に戻すなら、Windows 2 倍・macOS 10 倍の数え方と月 2,000 分の無料枠を踏まえ、リリースや CUDA のビルドの頻度を見直す
- CUDA 版の配布方法(DLL 同梱、ggml の実行時バックエンド読み込みで 1 つにまとめる、など)は未決。決まったら build.yml の win-cuda と、この記録を更新する
- コード署名(Windows の SmartScreen、macOS の公証)はしていない。配布先が広がったら検討する
