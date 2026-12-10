---
name: release
description: 新しい版をリリースする(CHANGELOG を書く → 版を上げる → PR を作る → マージ後に Release を確認する)。「リリースして」「v0.2.0 を出して」「新しい版を出したい」等の依頼で使う。
---

# リリース

**書かれた順に、1 フェーズずつ実行する。各フェーズの確認を満たさない限り次へ進まない。**

## 仕組み(先に読む)

- **版の正は `package.json` の `version`**。`src-tauri/tauri.conf.json` の `version` は `../package.json` を
  指していて、アプリの版・インストーラ名・設定画面の表示がこれに従う(`Cargo.toml` の版は使われない)
- **リリースノートの正は `CHANGELOG.md`**(Keep a Changelog)
- **リリースの合図は「main に載った version の変化」**。`.github/workflows/release.yml` が main への push で走り、
  `v<version>` のタグがまだなければ CHANGELOG のその版の節に中身があるかを確かめ、タグを作り、
  `build.yml` を呼んで 4 種類(win-cpu / win-vulkan / win-cuda / mac-arm64)のビルドと GitHub Release の
  公開まで行う。タグがあれば何もしない
- `npm version <level>` は version フック(`scripts/changelog.mjs stamp`)で `## [Unreleased]` を
  `## [x.y.z] - 日付` に置き換えてから版のコミットを作る(pnpm のプロジェクトだが、ここは npm を使う。
  `pnpm version` はフックの扱いが違う)
- **タグは push しない。打つのは CI**。main にも直接 push しない(クラウドセッションではどちらも 403)。
  作業ブランチへの push と PR の作成で完結する
- リリースのビルドは private リポジトリの Actions 時間を多く使う(macOS は 10 倍で数える、CUDA は数十分)。
  1 回のリリースでおよそ数百分ぶん。小さな修正をまとめてから出す
- 経緯と不採用案: [docs/decisions/20261210-release-flow.md](../../../docs/decisions/20261210-release-flow.md)

## Phase 0: 事前チェック

```bash
git branch --show-current                 # → main ではない作業ブランチ
git status --porcelain                    # → 空
git fetch origin main --tags
git log --oneline HEAD..origin/main       # → 空(main の最新を取り込み済み)
git tag --list 'v*' --sort=-v:refname | head -3   # → 前のタグ
pnpm check                                # → 通る
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

1 つでも満たさなければ**停止してユーザーに報告する**(勝手に直さない)。main にいるなら作業ブランチを切ってよいか聞く。

続けて、公開前に人の判断が要る事項がまだ残っているかを見て、残っていればユーザーに示し、進めてよいか確認する。

- STATUS.md の「未決事項」のうち配布に関わるもの(CUDA 版の DLL の扱い、アイコン、署名など)
- 「実機確認待ち」のまま残っている項目(CUDA 版・Mac 版が一度も実機で動いていないなど)

## Phase 1: 前のタグ以降の変更を集める

```bash
LAST=$(git describe --tags --abbrev=0 2>/dev/null || git rev-list --max-parents=0 HEAD)
git log --oneline "$LAST"..HEAD
git diff --stat "$LAST"..HEAD
```

初めてのリリース(タグが無い)なら、最初のコミットからの全体が対象になる。
**コミットメッセージを鵜呑みにせず、diff で実際に何が変わったかを確かめる。**

## Phase 2: CHANGELOG.md の [Unreleased] を書く

`## [Unreleased]` の直下に書く。

- **書く**: 利用者に見える変化。機能の追加・変更、見た目・挙動の変化、バグ修正、既定値の変更、
  設定や履歴の保存形式の変化(旧版の設定が引き継がれないなど)、対応 GPU・OS の変化
- **書かない**: 内部の整理、テスト、CI、docs のみの変更、挙動が変わらない依存の更新。それしかなければ「内部の改善のみ」と 1 行
- 読者は利用者。画面に見える言葉で書き、関数名・ファイルパスは書かない
  - ❌ `session.rs で MIN_VOICED_MS を判定` / ⭕ `ほぼ無音の録音は文字起こしせず、マイクの確認を促すようにした`
- 分類はこの順で、要るものだけ見出しを立てる:
  `互換性` / `Added` / `Changed` / `Deprecated` / `Removed` / `Fixed` / `Security`
  - `互換性`: 旧版の設定・履歴が読めなくなるなど、利用者の手直しが要る変更。文で書き、直し方を添える
  - それ以外: 1 変更 1 行、常体の 2 列の表 `| 変わったこと(システム) | ユーザーにとって |`。左は何がどう変わったか、
    右はそれで何ができる・何が楽になるか(Fixed なら何に困らなくなるか)。右を左の言い換えにしない
- `[Unreleased]` の上の案内コメント、過去の版の節、末尾のリンク定義は触らない(リンクはフックが直す)

**草稿の全文をユーザーに見せて承認を得る。承認前にコミットしない**(外部に公開される文章のため)。
承認後: `git add CHANGELOG.md && git commit -m "CHANGELOG: v<次の版> の変更を記入"`

## Phase 3: 版を上げる

レベルは引数で指定がなければ、提案してユーザーに確認する。

- `patch`: バグ修正・文言・見た目の微調整のみ
- `minor`: 機能の追加、利用者に見える挙動の変更
- `major`: 互換性が壊れる変更(1.0 以降。0.x の間は互換性が壊れても `minor`)

```bash
npm version <patch|minor|major> -m "release: v%s"
git tag -d v<新しい版>        # npm が作ったローカルのタグは捨てる(打つのは CI)
```

確認(全部見る):

```bash
git show --stat HEAD                          # package.json と CHANGELOG.md が入っている
git tag --list 'v<新しい版>'                   # → 空(消し忘れがない)
node scripts/changelog.mjs extract <新しい版>   # CI と同じ確認。Phase 2 の内容が出る
```

`changelog: ... の節がすでにある` で止まったら異常。停止して報告する。

## Phase 4: PR を作る

```bash
git push -u origin <作業ブランチ>
gh pr create --base main --title "release: v<新しい版>" --body-file <file>
```

(既に PR があれば `gh pr edit` で本文を差し替える。gh が無い環境では GitHub MCP)

本文: ①**マージすると v<新しい版> のタグと GitHub Release(4 種類のインストーラ付き)が自動で公開される**こと
②CHANGELOG のその版の節 ③リリース以外の変更が含まれていればその一覧

**ここで停止し、マージはユーザーに任せる。** 公開前に実機で確かめたい場合は `/pr-build` の手順でビルドのリンクを貼る。

## Phase 5: マージ後の確認

release(タグ)→ build(確認・4 種類のビルド・publish)の順に走る(CUDA があるので 30 分〜1 時間)。自分で確認まで済ませる。

```bash
gh run list --workflow release.yml --limit 3
gh run list --workflow build.yml --event workflow_call --limit 3   # 見つからなければ --limit を増やして release の run から辿る
gh release view v<新しい版> --json body,assets --jq '.body, (.assets[] | "\(.name) \(.size)")'
```

確認すること:

1. release の run が緑(tag ジョブが赤ならタグは打たれていない)
2. Release の本文が CHANGELOG の節と同じ(案内コメント・リンク定義が混ざっていない)
3. 4 つのインストーラ(`simplewhisper-<版>-win-cpu-setup.exe`、`-win-vulkan-setup.exe`、`-win-cuda-setup.exe`、
   `-mac-arm64.dmg`)が添付されている

## 失敗したとき

| 症状 | 対応 |
|---|---|
| `npm version` が「Git working directory not clean」 | Phase 0 に戻る |
| main やタグへの push が 403 | 仕様。Phase 4 の PR の経路に戻す |
| tag ジョブが CHANGELOG の確認で赤 | その版の節がないか空。CHANGELOG を直して PR で main に入れ直す。タグは打たれていないので、直した push で自動でやり直される |
| タグはできたが build が赤 | ログを見る(`gh run view <id> --log-failed`)。直したら**同じタグを打ち直さず**、`patch` でもう一段上げて出し直す(壊れたタグの扱いはユーザーに聞く) |
| 一部の種類だけビルドが赤で Release が出ない | publish は全種類の成功が条件。落ちた種類を直して `patch` で出し直す。その種類を外して出すかはユーザーに聞く |
| 間違った内容で公開した | タグ・Release を勝手に消さない。状況を報告して指示を待つ |
