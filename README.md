# simplewhisper

ホットキーで呼び出して、その場で喋った内容をローカルの Whisper で文字起こしする常駐デスクトップアプリ。Snipping Tool の音声版。

開発初期。最初の版を作っているところ。

## 仕様

- Windows / macOS 対応。完全にローカルで動き、音声もテキストも外部に送らない
- トレイに常駐し、グローバルホットキーで録音窓を呼び出す。トレイメニューの「録音 / 停止」に、設定中のホットキーを表示する
- 録音の開始と停止はユーザーが操作する。「押している間だけ録音」と「押すたびに ON/OFF」の 2 モード。取り消し(録音を捨てる)もできる。無音で自動停止はしない
- 録音は一時停止・再開できる(録音中の画面のボタンか、トレイメニュー)。一時停止中の音は録音に入らず、録音時間にも数えない
- 録音中は、使用中のマイク名・入力レベル・波形を表示する。数秒続く無音や音割れは警告する
- マイクの音は、既定で OS の音声処理(Windows は音声認識向け、macOS は voice processing。ノイズ抑制・自動音量調整・マイク配列のビームフォーミングなど)を通して録る。設定で OFF にできる。かかっている処理は録音中の画面と履歴に表示する
- ライブ文字起こし(既定 OFF): ON にすると、録音中に仮のテキストを表示する。停止後に録音全体を改めて認識し、その結果を確定版にする
- 結果はクリップボードへのコピーとファイル保存ができる。録音した音声はその場で再生できる
- 結果のテキストは、区間(Whisper が区切った単位)ごとに改行するかを結果欄のチェックボックスで切り替えられる。選んだ形は次の文字起こしにも使う。手で編集したテキストを切り替えると、確認のうえ区間から作り直す
- 履歴: 音声つきで残る。あとで聞き直したり、別のモデルで認識し直したりできる
- 単語登録: 人名・社名・専門用語などを 1 語ずつ登録しておくと、認識のヒントとして使う
- 録音の開始と終了を効果音で知らせる
- モデル管理: Whisper モデルの選択とダウンロード。CPU / GPU(CUDA・Vulkan・Metal)のどれで動いているかを表示する
- CPU と GPU は設定画面の「GPU を使う」で切り替える。GPU が見つからなければ CPU で動く
- GPU(とモデルのメモリ)は書き起こしの間だけ使い、終わったら手放す。常駐していても、ほかに GPU を使うアプリの邪魔をしない。ライブ表示を ON にしたときは、録音の間も使う
- 配布物: Windows は標準版(Vulkan で GPU を使う。NVIDIA / AMD / Intel)と、NVIDIA 向けの CUDA 版(CUDA Toolkit 13 が要る)。macOS は Apple Silicon 版(Metal。macOS 11 以降)

## 技術スタック

Tauri 2(Rust + React/TypeScript)、whisper.cpp(whisper-rs 経由)。選定理由は [docs/decisions/20261210-tech-stack.md](docs/decisions/20261210-tech-stack.md)。

## 開発

必要なもの:

- Node.js と pnpm(`corepack enable pnpm`)
- Rust(rustup)
- CMake(whisper.cpp のビルドに使う)
- libclang(whisper.cpp のバインディング生成に使う。LLVM を入れるか、管理者権限なしなら `pip install --user libclang` で入る `libclang.dll` のフォルダを環境変数 `LIBCLANG_PATH` に設定する)
- Windows: Visual Studio 2022 の C++ ビルドツール
- macOS: Xcode Command Line Tools

```bash
pnpm install
pnpm tauri dev                          # CPU 版(macOS は常に Metal 付き)
pnpm tauri dev --features vulkan        # Vulkan 版(Vulkan SDK と VULKAN_SDK 環境変数が必要)
pnpm tauri dev --features cuda          # CUDA 版(CUDA Toolkit と CUDA_PATH 環境変数が必要)
pnpm tauri build --features vulkan      # インストーラを作る
```

Windows で Vulkan 版をビルドするときは、パスの長さの上限を避けるため、CMake のジェネレーターを Ninja にし、target を短いパスに置く(Ninja は Visual Studio に付属している。理由は [決定記録](docs/decisions/20261210-release-flow.md)):

```bash
export PATH="/c/Program Files/Microsoft Visual Studio/2022/Community/Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja:$PATH"
export CMAKE_GENERATOR=Ninja CARGO_TARGET_DIR=C:/swvkn
pnpm tauri dev --features vulkan
```

git worktree を並べて作業するときは、途中のビルド成果物の置き場(`build-dir`、Cargo 1.91 以降)を全 worktree で共有する。共有すると、whisper.cpp のビルド(開発機で約 9 分)は 1 回で済み、worktree ごとにかかるのはアプリ本体のコンパイル(1〜2 分)だけになる。実行ファイルは各 worktree の `target` に出る。別の worktree でビルドした後は、アプリ本体のコンパイルがもう一度入る。

```bash
export CARGO_BUILD_BUILD_DIR=C:/swb    # 開発機の Claude Code は .claude/settings.local.json の env で設定済み
```

文字起こしモデルとリアルタイム表示の方式は、[tools/asr-bench](tools/asr-bench/README.md) で同じ音声を使って比べられる(処理時間・CPU 時間・メモリ・文字誤り率)。

画面のスクショは `pnpm screenshot` で撮れる(Rust 側を偽のデータに置き換えて、Edge か Chrome で開く。画像は `test/screenshots/` に出る)。

実アプリ(デバッグビルド。Rust 側・マイク・Whisper は本物)を画面から操作して確かめるには `node scripts/verify-app.mjs run record retranscribe settings` を使う(Windows のみ。`test-assets/` が要る)。設定・モデル・履歴は使い捨てのフォルダに置くので、普段使いのデータには触らない。証拠(スクショ・ログ・結果)は `test/verify/` に残る。手順と確かめる機能の一覧は [.claude/skills/verify-app](.claude/skills/verify-app/SKILL.md)。環境変数 `SIMPLEWHISPER_DIR` にフォルダを指定すると、アプリは設定・モデル・履歴をそこに置き、二重起動の防止も外れる(検証用)。

人に渡すインストーラ(Windows の標準版・CUDA 版と Mac 版)は GitHub Actions で作る。PR にラベル `build` を付けると Windows の標準版と Mac 版が、ラベル `build-cuda` を付けると CUDA 版も含めてビルドされ、`package.json` の版を上げた PR を main にマージすると GitHub Release として公開される。手順は [.claude/skills/pr-build](.claude/skills/pr-build/SKILL.md) と [.claude/skills/release](.claude/skills/release/SKILL.md)。

CUDA 版は cuBLAS などの DLL を同梱していないため、CUDA Toolkit 13 が入っている PC でだけ起動する。

モデルはアプリの設定画面からダウンロードする。保存先は OS のアプリデータフォルダ(Windows: `%APPDATA%\com.simplewhisper.desktop\models`)。録音と文字起こしの履歴も同じフォルダの `history` に保存される。
