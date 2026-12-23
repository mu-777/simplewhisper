---
name: verify-app
description: simplewhisper の実アプリ(デバッグビルド。本物の Rust 側・マイク・Whisper)を、ユーザーと同じ画面操作で動かして証拠を残す。画面と Rust 側のつながり(src/api.ts、commands.rs、session.rs、history.rs、settings.rs)を変えたとき、「実アプリで確かめて」「動く証拠を」と言われたとき、pstack の検証の工程で使う。Windows の開発機専用。
---

# simplewhisper を実アプリで検証する

単体テストと E2E(AGENTS.md の「完了の定義」)は部品を確かめる。このスキルは、つながった実アプリを画面から操作して確かめる。どちらかで、もう一方の代わりにはしない。

仕組み: `scripts/verify-app.mjs` が次のことを行う。

1. デバッグビルドを作る。
2. Vite を 1420 番で立てる(devUrl)。
3. アプリを起動する。そのとき 2 つの環境変数を渡す。
   - `SIMPLEWHISPER_DIR`: 使い捨てのフォルダ。設定・モデル・履歴はここに置かれる(`src-tauri/src/lib.rs`)。
   - `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333`
4. playwright-core で WebView2 につなぎ、画面を操作する。

ユーザーの設定と履歴(`%APPDATA%\com.simplewhisper.desktop`)には触らない。インストール済みのアプリが常駐していても横で動く。

## Doctor(最初に、おかしいと思ったらまた)

```bash
node scripts/verify-app.mjs doctor
```

`ready` 以外は止まる。次の場合は直してから進む。

- 1420 / 9333 番のポートが使用中(`pnpm tauri dev` や別の検証が動いている)
- `test-assets/ggml-base.bin`、`ja-48k-stereo.wav` がない(置き方は `src-tauri/tests/e2e_transcribe.rs` の冒頭)
- macOS(WKWebView には DevTools のポートがない。人に頼む)

## Launch → Drive → Cleanup(1 コマンド)

```bash
node scripts/verify-app.mjs run record retranscribe settings   # 組み込みの journey を順に
node scripts/verify-app.mjs run retranscribe --no-build         # ビルド済みなら --no-build
node scripts/verify-app.mjs run test/verify/my-journey.mjs --keep   # 自作の journey。--keep で使い捨てフォルダを残す
```

- **Launch**: `cargo build`(初回や Rust を変えた後は数分)→ 使い捨てフォルダに初期データを置く → アプリを起動する。初期データは次の 3 つ。
  - 設定: ホットキー `Ctrl+Alt+Shift+F9`、モデル Base を CPU で、効果音 OFF、自動コピー OFF、単語「会議」
  - Base のモデル
  - 未認識の履歴 1 件(`ja-48k-stereo.wav`)
- **準備完了の判定**: タブの「設定」ボタンが出たら操作してよい。App は設定を読み込むまで何も描かない。
- **Cleanup**: 片付けるのは、この実行が起動したアプリのプロセスツリー(Whisper のワーカーを含む)、Vite、使い捨てフォルダ。プロセス名で kill しない。証拠は消さない。
- 終了コードは、全 journey が通れば 0。

## 組み込みの journey

詳しい手順と落とし穴は [features/README.md](features/README.md) から各ファイルを読む。

| journey | 確かめること | 時間 |
|---|---|---|
| `record` | 実マイクで 3 秒録る → 録音中の画面にマイク名が出る → 停止 → 履歴に音声と entry.json が残る | 約 15 秒 |
| `retranscribe` | 履歴の未認識の音声を Base で認識し直す → 画面と entry.json に「会議」を含む文が入る | 10 秒〜2 分(8 秒の音声を CPU で。9 秒と 95 秒の回があった) |
| `settings` | 設定のチェックを入れる → settings.json に入る → 再読み込みでも残る → 戻す | 数秒 |

機能マップにない画面を変えたら、その機能の journey を書いて通す。書いたら、マップにファイルを足す。

## 自作の journey

`export default async function (ctx) { ... }` を持つ `.mjs` ファイルとして書き、パスを `run` に渡す。置き場は `test/verify/` か使い捨ての場所。残す価値があるなら、`scripts/verify-app.mjs` の `journeys` に足す。

`ctx` の中身:

- `page`: Playwright の Page
- `dir`: 使い捨てフォルダ。`config/settings.json`、`data/history/<id>/` がある
- `historyDir`
- `note(text)`: 報告に残す行
- `shot(label)`: スクショと ARIA スナップショットを撮る

失敗したら throw する。

画面の要素は、ロールと名前(`getByRole("button", { name: "停止して文字起こし" })`)かラベル(`getByLabel(...)`)でつかむ。座標や並び順に頼らない。

## Evidence

`test/verify/<run id>/` に残る(git には入らない)。

- `<journey>-<label>.png` と `.aria.yml`
- 失敗時の `-failure.png`
- `app.log`(アプリの stdout/stderr)
- `build.log`
- `report.json`(journey ごとの合否・所要時間・note)

証拠の基準:

- 画面で見えることと、副作用(履歴のフォルダ、entry.json、settings.json)の両方を見る。
- 操作は、ユーザーが触る経路(ボタン・タブ)で行う。Tauri のコマンドを直接 invoke して近道しない。
- 通らなかった経路を、別の経路で通ったことにしない。

完了報告には、`report.json` の合否と、見せるべきスクショのパスを書く。

## このスキルで確かめられないこと(AGENTS.md の「実機確認待ち」に回す)

- グローバルホットキー、トレイメニュー、効果音、OS のダイアログ(テキスト・音声の保存先選択、削除の確認)
- 録音の聞こえ方と認識精度
  - `record` は「録れて保存された」までを確かめる。開発機の周りが静かなら、警告(音声がほとんど入っていない)付きで終わるのが正しい動き
- GPU(デバッグビルドは CPU だけ)、CUDA、macOS
- 自動コピー
  - 初期データでは OFF にしている。ON で確かめるとユーザーのクリップボードを上書きするので、頼まれたときだけ行う
