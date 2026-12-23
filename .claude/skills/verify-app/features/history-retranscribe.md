# 履歴と再認識

ユーザーは履歴の一覧から過去の録音を開く。開いた録音の文字を直したり、音声を聞き直したり、別のモデルで認識し直したりする。認識し直すと、画面の文字と保存された記録が新しい結果になる。

## Sub-features

- `hist-list`: 履歴タブに、新しい順で一覧が出る(文字がない記録は警告か「(テキストなし)」)
- `hist-open`: 一覧の項目を押すと、結果の画面(テキスト欄・区間・メタ情報)になる
- `hist-retranscribe`: モデルを選んで「このモデルで認識し直す」
- `hist-edit`: テキスト欄を直してフォーカスを外すと保存される
- `hist-back`: 「← 一覧へ」で一覧に戻る

## How to get to it (user POV)

- タブ「履歴」→ 一覧の項目
- 録音が文字起こしで失敗したときの「履歴で開く」リンク

## Driving it with verify-app.mjs

Preconditions:

- 初期データの未認識の履歴(id `20261201-000000-000`)があること。
- `data/models/ggml-base.bin` があること。どちらも `run` が置く。

組み込みの `retranscribe` journey の流れ:

- **開く**: `getByRole("button", { name: "履歴", exact: true }).click()` を押し、続けて `locator(".history-item", { hasText: "(検証用の音声。まだ認識していません)" }).click()` を押す。テキスト欄と「このモデルで認識し直す」が出る。
- **認識し直す**: `getByLabel("再認識に使うモデル").selectOption("base")` でモデルを選び、「このモデルで認識し直す」を押す。「認識し直しています…」が出る。
- **結果**: `textarea.result-text` の値に「会議」が入るまで待つ(最大 5 分。CPU の Base で 10 秒〜2 分)。`shot("retranscribed")`。
- **保存の確認**: `data/history/20261201-000000-000/entry.json` が次の状態になっていること。
  - `model` が `base`
  - `text` に「会議」を含む
  - `transcript.segments` が 1 件以上

journey を自作するときの手順:

- **文字の修正**: テキスト欄を `fill("直した文")` で書き換え、ほかの場所を押してフォーカスを外す。`entry.json` の `text` が変わり、`transcript` は元のままであること。

## Gotchas

- 認識は Whisper のワーカープロセスで動く。終わったときにワーカーが残っていないかは `gpu_footprint` テストの担当で、ここでは見ない。
- 認識し直している間(status が transcribing)は、録音も別の再認識もできない(「録音中または処理中です」)。続けて操作するときは、結果が出るのを待つ。
- 「削除」は `window.confirm` を開く。開いたまま止まるので、自作の journey では `page.once("dialog", d => d.accept())` を先に仕掛ける。
- 「テキストを保存」「音声を保存」は OS のファイルダイアログを開く。playwright からは操作できないので、実機確認に回す。
