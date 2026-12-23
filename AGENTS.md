# AGENTS.md — このリポジトリ固有の作業ルール

<!--
記入ガイド(HTML コメントは Claude のコンテキストに入らない):
- ここには「このリポジトリ固有の事実」だけを書く。全リポジトリ共通ルールはグローバル ~/.claude/AGENTS.md が毎セッション自動ロードされるので複製しない。
- 200 行以下に保つ。コード・README・ディレクトリ構成を見れば分かることは書かない。トークンは「コードからは読み取れない落とし穴・制約・経緯」に使う。
- 肥大しそうな内容は .claude/rules/<topic>.md へ分割する(frontmatter の paths: glob 指定で、該当ファイルを触ったときだけロードされる)。
- 「必ず実行させたいこと」(コミット前 lint 等)は指示ではなく .claude/settings.json の hooks で機械強制する。
-->

## 前提

- 目的: ホットキーで呼び出してその場で喋り、ローカルの Whisper で文字起こしする常駐デスクトップアプリ(Snipping Tool の音声版)。結果はクリップボードとファイルに出す
- 対象 OS: Windows / macOS。Tauri 2 + whisper.cpp(whisper-rs)。GPU は CPU / CUDA / Vulkan / Metal すべてに対応する([決定記録](docs/decisions/20261210-tech-stack.md))
- コスト: ランニングコストゼロ。完全ローカルで動かし、サーバ・クラウド API は使わない。音声もテキストも外部に送らない(モデルのダウンロードだけは例外)
- 開発機: Windows 11、Intel UHD 620(NVIDIA GPU なし)。Mac の実機はない

## pstack との分担

pstack(`/pstack:poteto-mode` など。個人で入れているプラグイン)の手順・原則とこのファイルがぶつかったら、このファイルを優先する。このファイルが優先するのは、完了の定義、完了報告の形、「実機確認待ち」の扱い、STATUS.md。それ以外は pstack に合わせる:

- **ブランチ**: main 以外のブランチでは、聞かずにコミット・push・PR の作成をしてよい。作業は pstack の流れどおり worktree で並列にしてよい。worktree 間では `CARGO_BUILD_BUILD_DIR` を共有して whisper.cpp のビルドを使い回す(手順は README)。main へのマージと main への push はユーザーが確かめてから行う。人の作業が載ったブランチを force-push しない
- **コミットと PR**: pstack の Opening a PR に従う(タイトルは `type(scope): subject`、本文の見出しは `## Why` / `## What changed` / `## Verification` など)。PR の本文は日本語で書く
- **コメント**: pstack の `comment-sicko` の基準で残す(外部のライブラリ・OS の都合、公開 API の契約、ライセンス、制約を説明する issue へのリンク)。自分たちのコードの分かりにくさは、名前・型・構造で直す
- **ドキュメント**: 日本語で書く。文体と構成は pstack の `technical-writing` に従う(1 文書 1 モード、主語と動作をはっきり、手順は命令形)。分け方は下の「ドキュメントの役割分担」
- **作業ログ**: pstack の `show-me-your-work` の判断ログ(`decisions.tsv`)は `docs/audit/<task-slug>.tsv` に置く(git の外)。docs/decisions/ の決定記録とは別物で、置き換えない
- **実アプリでの確認**: pstack が「実アプリを動かして確かめる」工程に来たら、[verify-app](.claude/skills/verify-app/SKILL.md) を使う

## 完了の定義(ユーザーに返す前に必ず通す)

```bash
pnpm check      # 型チェック・lint・CHANGELOG スクリプトのテスト
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

文字起こし・音声変換(`src-tauri/src/transcribe/`、`audio/`)を触ったら、実モデルでの E2E も通す。`test-assets/` にモデルと音声が要る(置き方は [e2e_transcribe.rs](src-tauri/tests/e2e_transcribe.rs) の冒頭):

```bash
cd src-tauri && cargo test --test e2e_transcribe -- --ignored --nocapture
```

GPU の資源の扱い(`transcribe/worker.rs`、モデルの読み込み・解放)を触ったら、Vulkan 版で `gpu_footprint` も通す(アプリ本体が GPU のメモリを持たないことを確かめる。Ninja の手順は README):

```bash
cd src-tauri && cargo test --features vulkan --test gpu_footprint -- --ignored --nocapture --test-threads=1
```

録音(`src-tauri/src/audio/capture.rs`、`voice_*.rs`)を触ったら、開発機の実マイクで 2 秒録るテストも通す(音質の良し悪しは人が判断する):

```bash
cd src-tauri && cargo test --test capture_mic -- --ignored --nocapture --test-threads=1
```

画面と Rust 側のつながり(`src/api.ts`、`commands.rs`、`session.rs`、`history.rs`、`settings.rs`)を触ったら、実アプリを画面から動かす検証も通す(手順と機能ごとの対応は [verify-app](.claude/skills/verify-app/SKILL.md)):

```bash
node scripts/verify-app.mjs run record retranscribe settings
```

## 完了報告

大きめの変更(新機能、体験の流れや見た目が変わるもの、ユーザーが詳細を把握していない変更)の完了報告では、最後に「ユーザーに確認してほしいこと」を簡潔に付ける。各項目に、何を見るかと、確認のしかた(コマンド、画面での操作)を書く。自分で確認済みのこと(型チェック、テストなど)は分けて書き、ユーザーには人の判断が要るところだけを頼む。軽微な変更や、ユーザーが具体的に指示した変更には付けない。

画面(`src/` の表示)が変わったら、大小にかかわらず `pnpm screenshot` でスクショを撮り、変わった画面をユーザーに見せる(SendUserFile で送るか、`test/screenshots/` のパスを示す)。自分でも画像を開いて崩れがないか確かめてから見せる。新しい画面や状態を足したら、[scripts/screenshot.mjs](scripts/screenshot.mjs) の scenarios にも足す。トレイメニューなど OS が描く部分は撮れないので、「実機確認待ち」に回す。

## 自動確認できないこと(触ったら「実機確認待ち」として報告する)

- 実マイクでの録音の聞こえ方(OS の音声処理の効き)、入力レベルのメーター・波形・無音警告の見え方、音声の再生
- グローバルホットキー、トレイ常駐、録音中の窓の表示、効果音
- CUDA での推論(開発機に NVIDIA GPU がない)。ビルドが通るかは CI で確かめる(`/pr-build`)。Vulkan は開発機の Intel GPU で確認する
- macOS 全般(Metal、マイク権限のダイアログ、署名・公証)。実機がないので、確認は他の人に頼む

## ドキュメントの役割分担(コード変更と同じ作業内で更新する)

1 文書は Diátaxis の 1 モード(チュートリアル / ハウツー / リファレンス / 解説)に絞る。モードが混ざったら分けてリンクする。

| ドキュメント | モード | 役割 | 形式 |
|---|---|---|---|
| README.md | ハウツー・リファレンス | 確定した仕様・手順・事実のみ。検討中・比較・今後の予定は書かない | md |
| docs/decisions/ | 解説 | 決定記録。書式は [docs/decisions/TEMPLATE.md](docs/decisions/TEMPLATE.md) | md |
| .claude/rules/ | — | 特定領域を触るときだけ効く注意(frontmatter で paths: 指定) | md |
| docs/ の解説資料 | 解説 | ユーザーに説明するための資料。図・レイアウト付きで見やすく | HTML(自己完結) |
| docs/audit/ | — | pstack の作業ごとの判断ログ。git の外 | tsv |

既存の決定を調べるとき(実装方針・技術選定を提案する前に引く):

```bash
grep -h '^# ' docs/decisions/2*.md       # 何が決まっているかのタイトル一覧
grep -rn "<キーワード>" docs/decisions/   # 不採用案は本文にしかない。案を出す前にこちらを引く
```

開いたら frontmatter の `status` を見る。`superseded` / `deprecated` は前提にしない(`superseded-by` の新記録を読む)。

既存の決定に新しい情報が加わったとき(詰めた・不採用案が増えた・前提が変わった)は、末尾に追記せず**該当節を書き換えて記録全体を現在の到達点にする**。読み手に差分を合成させない。書き換えたら frontmatter に `updated:` を入れる(`date:` は初版のまま)。決定そのものが覆るときだけ旧記録の本文を凍結し、新記録 + `status: superseded` / `superseded-by:` にする。

## STATUS.md(作業状況)

新しいセッションを始めたら、コードより先に STATUS.md を読む。人・LLM のどちらが読んでも、これだけで作業がどこまで進んでいるかが分かる状態に保つ。

- 作業の区切り(git commitする、大きな機能が1つ動いた、方針を変えた、詰まった)ごとに書き換える。コミットするなら同じコミットに含める
  - 複数セッションにわたって1つの作業をすることもあるのでセッションには依存させない。
- 追記せず上書きして、常に「今」だけを書く。経緯は git log が持つ
- 30 行以内。見出し(更新 / ブランチ / ゴール / 現在地 / 次にやること / 課題・ブロッカー / 未決事項)は変えない。該当なしの欄は「なし」と書く
- `更新:` は書き換えた日付にする(最終コミットより古ければ内容が古いと分かる)
- ブランチ単位で書く。マージするときはマージ先の状況に合わせて書き直す
- 「次にやること」は次のセッションでそのまま着手できる粒度で書く
- 「未決事項」には、人が決めないと進まないこと(仕様の選択・データの提供・外部への確認)と、仮決めして先に進めた箇所を書く

## 地雷リスト(触る前に知るべきこと)

<!-- 「知らずに触ると事故る」事実を 1 行ずつ。参照頻度の高い決定記録はここからリンクする -->
- Whisper はワーカープロセス(`--transcribe-worker`。[worker.rs](src-tauri/src/transcribe/worker.rs))で動かす。アプリ本体で `WhisperEngine` や `whisper::backend_info` を呼ばない。一度でも GPU を初期化すると、アプリを終了するまで GPU のメモリが残る([決定記録](docs/decisions/20261211-gpu-release.md))
- マイクは既定で OS の音声処理を通して録る(Windows は WASAPI の Speech カテゴリ、macOS は voice processing)。cpal で直接録る経路は OFF のときと失敗したときの受け皿。cpal だけに戻すとビームフォーミングと自動ゲインが消える([決定記録](docs/decisions/20261211-voice-processing.md))
- 録音を自動で止めない。無音検出は警告とライブの区切りにだけ使う([決定記録](docs/decisions/20261210-recording-policy.md))
- 録れていることの表示(マイク名・入力レベル・波形・無音警告)は、ライブ文字起こしの ON/OFF で分岐させない。ライブ OFF でも必ず動かす
- 認識結果はテキストだけにせず、区間(開始・終了・テキスト・話者=空欄可)のリストで持つ。話者分離を後から足すため
- GPU 別・OS 別のコード(CUDA / Vulkan / Metal、`cfg(target_os)`)を触ったら、ほかの構成でもビルドが通るか確認する。開発機で動かせない構成は「実機確認待ち」として報告する
- Windows の Vulkan 版は `CMAKE_GENERATOR=Ninja` + 短い target ディレクトリでないとビルドできない(パス長・入れ子の MSBuild。[決定記録](docs/decisions/20261210-release-flow.md)、手順は README)
- `tauri.conf.json` の macOS の `minimumSystemVersion` を 10.15 未満にしない。Tauri の既定(10.13)だと whisper.cpp の `std::filesystem` がコンパイルできない
- Windows のビルドには libclang が必須。whisper-rs-sys 同梱のバインディングは Linux の型サイズで生成されていて、`WHISPER_DONT_GENERATE_BINDINGS` を使うと Windows ではコンパイルエラーになる
- whisper-rs 0.16 の `set_abort_callback_safe` には、クロージャを `Box<dyn FnMut() -> bool>` に入れて渡す。素のクロージャを渡すと不正なメモリを読み、文字起こしがランダムに失敗する(`whisper_full` が -6 を返す)。理由は [whisper.rs](src-tauri/src/transcribe/whisper.rs) のコメント
- 無音の録音は文字起こしにかけない。Whisper は無音から定型文(「ご視聴ありがとうございました」など)を作り出すため。判定は `session.rs` の `MIN_VOICED_MS`

## 学びの蒸留ルール

指摘・手戻り・ハマりが発生したら、完了報告の前に手を打つ。会話だけで終わらせない。間違いと判明した学びは削除する。

まず、同じ間違いを起こせなくする(pstack の `/pstack:correct` の順)。構造で起きなくする → 型で書けなくする → 直し方をエラーに書いた lint か CI のチェック → テスト、の順に検討する。足したチェックは、実際の過去の間違いで落ちることを確かめる。同じ間違いが 2 回出たら `/pstack:correct` で掘ってよい。

機械で守れないものだけを、文章として次の行き先に書く。

| 学びの性質 | 行き先 |
|---|---|
| 特定ファイル・領域によらず、すべてのファイル・領域で常時効くべき200字以下程度で書ける短い注意 | 上の地雷リストに 1 行 |
| 選択肢を比較して決めたこと | `docs/decisions/YYMMDD-<slug>.md` |
| 長い背景知識・解説資料・トラブルシュート。現時点で正しい情報のみ。過去の情報・変更された情報は残さない。 | `docs/<topic>.md` |
| 特定ファイル・領域を触るときだけ効く | `.claude/rules/<topic>.md`(`paths:` 指定) |
| 繰り返す作業手順 | `.claude/skills/<name>/SKILL.md`。ただし、特定ファイルの決まりと切り離せない手順(小さな修正でも効いてほしいもの)は、その決まりと同じ `.claude/rules/<topic>.md` に書く(スキルは呼ばれないと効かない) |
| 毎回必ず機械的に実行させたいこと | `.claude/settings.json` の hooks(指示ではなく機械強制) |

Auto memory はマシンローカル。git 同期されないので正は常にこのリポジトリ

地雷リストは以下の観点で適宜メンテナンスすること
- 機械が守っている（テスト・型・リント・CI が落ちる）→ 消してよい。理由が外部のライブラリ・OS の都合なら、コード側のコメントに 1 行だけ残す
- 決定記録がある → リンク 1 行に縮める（理由・不採用案・実測は記録側の担当）
- どちらも無い → 本文をここの地雷リストに置く。ただしこれは少数のはずで、多いなら「機械で守れないか」を先に検討する
