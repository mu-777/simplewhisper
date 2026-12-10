# STATUS

## 更新
2026-12-11

## ブランチ
ci-build-release(PR #1。ラベル `build-cuda` で全種類をビルド中。マージ待ち)

## ゴール
Windows / macOS で動く、ホットキーで呼び出すローカル文字起こしアプリの最初の版(仕様は README)

## 現在地
初期スコープを一通り実装し、配布物 3 種類(win / win-cuda / mac-arm64)は CI でビルドできる。マイクは既定で OS の音声処理を通して録るようにした(Windows は WASAPI の Speech カテゴリ、macOS は AVAudioEngine の voice processing。[決定記録](docs/decisions/20261211-voice-processing.md))。開発機では Speech で 16 kHz モノラル・ビームフォーミング/ノイズ抑制/自動ゲイン付きで録れることを `capture_mic` テストで確認済み。ほかに、結果欄の「区間ごとに改行する」、単語登録を 1 語ずつの入力に、トレイメニューにホットキー表示、録音の一時停止・再開、`pnpm screenshot` でのスクショ、pr-build の CUDA 版をラベル `build-cuda` で選べるようにした

## 次にやること
1. PR #1 の CI(ラベル `build-cuda`)が通ったら、run のリンクを PR 本文に貼る(pr-build スキルの Phase 4)
2. 音声処理 ON/OFF で同じ文を録り、聞こえ方と文字起こしの精度を OneNote の音と比べる(ユーザー。設定の「OS の音声処理を使う」で切り替え)
3. トレイメニューの「録音 / 停止」にホットキーが出るか、「一時停止 / 再開」が効くか、実機で見る(スクショでは撮れない)
4. ライブ表示を ON にして、実際の声で仮テキストが出るか、録音中の負荷を確認する
5. CUDA 版を RTX 3050 Laptop の PC で試す(ユーザー。先に CUDA Toolkit 13 を入れる)
6. Mac 版を Apple Silicon の Mac を持つ人に試してもらう。特に voice processing で録れるか、マイクの切り替え、ほかのアプリの音が下がらないか

## 課題・ブロッカー
- なし

## 未決事項
- CUDA 版と macOS 版を誰の環境でいつ確認するか
- 既定の認識言語は仮に日本語、既定のモデルは仮に Small、「GPU を使う」と「OS の音声処理を使う」の既定は仮に ON にした
- リリースの CUDA 版に RTX 50 シリーズ(Blackwell、120)を足すか(後で検討)
- CUDA 版は VS 2022 の runner(windows-2022)でビルドしている。runner から VS 2022 が消える前に、新しい MSVC に対応した CUDA へ上げる
- アプリのアイコンは Tauri の初期アイコンのまま
