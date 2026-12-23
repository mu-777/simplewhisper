# STATUS

## 更新
2026-12-24

## ブランチ
ci-build-release(PR #1。`a80dd5f` の全種類のビルド(run #20)のリンクを PR 本文に貼り済み。マージ待ち)。pstack 導入と実アプリ検証(`scripts/verify-app.mjs`、`.claude/skills/verify-app/`、`SIMPLEWHISPER_DIR`)と、モデル比較ツール `tools/asr-bench/` は、PR #1 に重ねた別の PR(`claude/project-thread-ooyjju`)にある

## ゴール
Windows / macOS で動く、ホットキーで呼び出すローカル文字起こしアプリの最初の版(仕様は README)

## 現在地
初期スコープを一通り実装し、配布物 3 種類(win / win-cuda / mac-arm64)は CI でビルドできる。マイクは既定で OS の音声処理を通して録るようにした(Windows は WASAPI の Speech カテゴリ、macOS は AVAudioEngine の voice processing。[決定記録](docs/decisions/20261211-voice-processing.md))。開発機では Speech で 16 kHz モノラル・ビームフォーミング/ノイズ抑制/自動ゲイン付きで録れることを `capture_mic` テストで確認済み。ほかに、結果欄の「区間ごとに改行する」、単語登録を 1 語ずつの入力に、トレイメニューにホットキー表示、録音の一時停止・再開、Whisper をワーカープロセスで動かして GPU を書き起こしの間だけ使う形([決定記録](docs/decisions/20261211-gpu-release.md))、`pnpm screenshot` でのスクショ、pr-build の CUDA 版をラベル `build-cuda` で選べるようにした。リポジトリは public にした。pstack(個人のプラグイン)を入れ、AGENTS.md に優先順位を書いた。実アプリを画面から動かす検証(record / retranscribe / settings)が開発機で 3/3 通る。モデルとリアルタイム方式を比べる `tools/asr-bench/`(ブラウザで操作、[決定記録](docs/decisions/20261219-asr-bench.md))を作り、Whisper 系 6・sherpa-onnx 系 7・Kanaria の 14 モデルと、リアルタイムの 2 方式(今のライブ方式 / 2 段)が開発機で動く

## 次にやること
1. asr-bench で、実際の話し声(アプリで録った音声を取り込み、正解の文を入れる)を数本用意して比べ、アプリに載せるモデルとリアルタイム方式を決める(ユーザー。`cd tools/asr-bench; uv run python -m asr_bench`)
2. 音声処理 ON/OFF で同じ文を録り、聞こえ方と文字起こしの精度を OneNote の音と比べる(ユーザー。設定の「OS の音声処理を使う」で切り替え)
3. トレイメニューの「録音 / 停止」にホットキーが出るか、「一時停止 / 再開」が効くか、実機で見る(スクショでは撮れない)
4. CUDA 版を RTX 3050 Laptop の PC で試す(ユーザー。先に CUDA Toolkit 13 を入れる)。停止から文字が出るまでの時間(ワーカー起動ごとに CUDA の初期化が入る)と、書き起こし後にタスクマネージャーの「GPU メモリ」が元に戻るかも見る
5. Mac 版を Apple Silicon の Mac を持つ人に試してもらう。特に voice processing で録れるか、マイクの切り替え、ほかのアプリの音が下がらないか

## 課題・ブロッカー
- なし

## 未決事項
- CUDA 版と macOS 版を誰の環境でいつ確認するか。既定(仮): 言語は日本語、モデルは Small、「GPU を使う」「OS の音声処理を使う」は ON
- リリースの CUDA 版に RTX 50 シリーズ(Blackwell、120)を足すか(後で検討)
- ライブ文字起こし: 今の方式は削除する見込みだった。asr-bench で 2 段方式などを比べてから、作り直すか削除するかを決める(それまでアプリのライブには手を入れない)
- CUDA 版は VS 2022 の runner(windows-2022)でビルドしている。runner から VS 2022 が消える前に、新しい MSVC に対応した CUDA へ上げる
- アプリのアイコンは Tauri の初期アイコンのまま
- pstack に合わせる残り: `test-assets/` を `test/assets/` へ移す(asr-bench が直接読むので、その作業と合わせて)。既存のコメントと README はまだ pstack の基準(comment-sicko、Diátaxis の 1 文書 1 モード)に合わせていない
