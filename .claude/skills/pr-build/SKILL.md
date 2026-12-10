---
name: pr-build
description: 作業ブランチの PR を用意し、ラベル build(CUDA 版も要るときは build-cuda)を付けて CI がビルドした Windows(標準の Vulkan 版と、指定時は CUDA 版)と macOS のインストーラのリンクを PR 本文に貼る。「PR にビルドしたバイナリを付けて」「動作確認用のインストーラが欲しい」「CUDA 版 / Mac 版をビルドして」等の依頼で使う。CUDA 版と Mac 版を出す唯一の経路(開発機では作れない)。
---

# PR にビルド済みインストーラを付ける

レビュワーや確認を頼む人が実機で触れるインストーラを、作業ブランチの PR から辿れるようにする。
**書かれた順に、1 フェーズずつ実行する。**

## なぜこの手順なのか(先に読む)

- **GitHub の PR にバイナリを「添付」することはできない。** コメントへのファイル添付は Web UI 専用で
  公開 API が無く、`.exe` は許可拡張子に入っていない。**だから「Actions run へのリンクを PR 本文に貼る」形になる**
- **CUDA 版と Mac 版は開発機では作れない**(NVIDIA GPU と Mac がない)。Windows の標準版(Vulkan)は開発機でも
  `pnpm tauri build --features vulkan` で作れるが(README の Ninja の手順が要る)、人に渡すものは CI で作る(どのコミットか追える)
- **ビルドは `.github/workflows/build.yml` の `pull_request` の `labeled` トリガで起こす**(base=main の PR に
  ラベル `build` を付けると win / mac-arm64 が、ラベル `build-cuda` を付けると win / win-cuda / mac-arm64 の
  3 種類が並んで走る)。PR の作成・push では check(lint・型チェック・Rust のテスト)だけが走る
- **CUDA 版は既定で作らない。** ユーザーが CUDA 版を求めたとき(「CUDA 版も」「GPU の処理を変えた」など)だけ
  `build-cuda` を使う。迷ったら `build` にして、CUDA 版が要るか聞く
- クラウドセッションのトークンでは `workflow_dispatch` が 403 で落ちる。**dispatch に頼らない**
- **ユーザーに頼まれたときだけラベルを付ける。** private リポジトリの Actions 時間は Windows が 2 倍、
  macOS が 10 倍で数えられ、CUDA のビルドは 1 時間前後かかる。Artifacts もアカウントの容量を食う(7 日で消える)

## Phase 0: 事前チェック

```bash
git status --porcelain     # → 空(未コミットの変更を残さない)
git log --oneline origin/main..HEAD
pnpm check                 # → 通る
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

落ちる / 作業ツリーが汚れている → **停止してユーザーに報告**(勝手に直さない)。
main にいるなら、作業ブランチを切ってよいか聞く。push 済みでなければ `git push -u origin <branch>` する。

## Phase 1: PR を用意する

既に PR があるか確認する。

```bash
gh pr list --head <branch> --state all --json number,title,state,url
```

(クラウドセッションで gh が無ければ GitHub MCP の `list_pull_requests` / `create_pull_request` /
`update_pull_request` を使う。以降も同じ)

- 無ければ `gh pr create --base main --head <branch> --title ... --body-file <file>` で作る
- あれば `gh pr edit <番号> --title ... --body-file <file>` で今回の内容に更新する

本文は通常の PR と同じ(変更の概要・検証・手動確認が必要な項目)。末尾にプレースホルダの節を置く。
**本文はファイルに残しておく**(Phase 4 で全体を書き直すため)。

```markdown
## ビルド(動作確認用)

このブランチの HEAD からビルドしたインストーラのリンクを、CI 完了後にここへ追記します。
```

## Phase 2: ラベルを付けてビルドを起動する

`<label>` は `build`(標準版と Mac 版)か `build-cuda`(CUDA 版も)。

```bash
gh label create build --color 0e8a16 --description "CI で配布物をビルドする(Windows 標準版・Mac 版)" 2>/dev/null || true
gh label create build-cuda --color 0e8a16 --description "CI で配布物をビルドする(CUDA 版も含む。1 時間前後)" 2>/dev/null || true
gh pr edit <番号> --add-label <label>
```

すでに付いているなら、外してから付け直す(付いたままの push ではビルドし直さない):

```bash
gh pr edit <番号> --remove-label <label> && gh pr edit <番号> --add-label <label>
```

## Phase 3: ビルドの完了を待つ

```bash
gh run list --workflow build.yml --branch <branch> --event pull_request \
  --json databaseId,headSha,status,conclusion,url,createdAt --limit 5
gh run view <run id> --json jobs --jq '.jobs[] | "\(.name) \(.status) \(.conclusion)"'
```

- 目的の run は `headSha` がブランチ HEAD と一致し、ジョブ一覧に `build (win)` などが走っている
  (skipped でない)もの。push で起きた run は check だけ
- 目安: win は約 20 分、mac-arm64 は数分〜15 分、win-cuda は 1 時間前後(PR では GPU 世代を 8.6 だけに絞っている。全世代を作るリリースは約 2 時間 20 分)
- 待ち方は `gh run watch <run id> --exit-status`(バックグラウンド実行)か、数分おきの確認。sleep の連打はしない
- 一部の種類だけ落ちた場合は、**通った種類のリンクは貼ってよい**。落ちた種類はログ
  (`gh run view <run id> --log-failed`)を読んで、原因を PR 本文とユーザーへの報告に書く
- `Artifact storage quota has been hit` で落ちたら、古い Artifacts を消すようユーザーに頼む:
  `gh api repos/mu-777/simplewhisper/actions/artifacts --paginate -q '.artifacts[].id' | xargs -I{} gh api -X DELETE repos/mu-777/simplewhisper/actions/artifacts/{}`
  (容量の再計算には 6〜12 時間かかる)

## Phase 4: リンクを PR 本文に追記

```bash
gh api repos/mu-777/simplewhisper/actions/runs/<run id>/artifacts --jq '.artifacts[] | "\(.name) \(.size_in_bytes)"'
```

Phase 1 の本文のプレースホルダを差し替えて `gh pr edit <番号> --body-file <file>` する:

```markdown
## ビルド(動作確認用)

このブランチの HEAD(`<short sha>`)を CI でビルドしたもの:

- **[Actions run #<run_number>](<run url>)** → ページ下部の Artifacts から取得
  - `simplewhisper-win` … Windows の標準版。GPU(NVIDIA / AMD / Intel)を Vulkan で使い、設定で CPU に切り替えられる
  - `simplewhisper-win-cuda`(`build-cuda` のときだけ) … NVIDIA GPU を CUDA で使う追加の版。**確認用に Compute Capability 8.6 の GPU(RTX 30 シリーズなど)向けだけをビルドしている**(ほかの世代の NVIDIA GPU では動かないことがある。全世代向けはリリースで作る)。**CUDA Toolkit 13 が入っている PC でだけ起動する**
    (cuBLAS などの DLL を同梱していないため)
  - `simplewhisper-mac-arm64` … Apple Silicon の Mac(Metal を使う)

設定画面の「実行環境」に `<種類>-<コミット>` が出るので、インストール後もどのビルドか分かる。
ダウンロードには GitHub へのログインとリポジトリの閲覧権限が要り、Artifact は 7 日で失効する。
未署名なので、Windows では SmartScreen の警告(「詳細情報」→「実行」)、macOS では「壊れているため開けません」が出る
(`xattr -cr /Applications/simplewhisper.app` で開ける)。
```

落ちた種類があれば、その行を「ビルド失敗: <原因の要約>」にする。

## 注意点

- **Artifact の直リンクは配らない。** API が返すダウンロード URL は数分で失効する。**run の URL を貼る**
- **push してもビルドは走り直さない。** リンクの run は貼った時点の HEAD のもの。後から push して新しい
  インストーラが要るなら、ラベルを付け直して(Phase 2)リンクを更新する
- CUDA 版・Mac 版の動作は開発機で確かめられない。完了報告では「実機確認待ち」として、確認を頼む相手に
  見てほしいこと(起動するか、設定画面の「実行環境」に GPU が出るか、文字起こしが速くなるか)を書く
