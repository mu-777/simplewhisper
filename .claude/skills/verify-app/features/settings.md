# 設定

ユーザーは設定タブで、録音のしかた、マイク、OS の音声処理、効果音、自動コピー、無音の警告、言語、ライブ表示、GPU、単語登録、モデルを変える。変えるとすぐに保存され、アプリを開き直しても残る。

## Sub-features

- `set-toggle`: チェックボックスの変更がすぐ保存される
- `set-persist`: 画面を開き直しても値が残る
- `set-hotkey`: ホットキーの変更(登録に失敗すると、エラーが出て元のまま)
- `set-vocab`: 単語の追加と削除
- `set-models`: モデルのダウンロード・削除と、確定用・ライブ用の選択

## How to get to it (user POV)

- タブ「設定」
- 待機画面で「モデルがまだありません」と出たときの「設定でダウンロード」
- トレイメニューの「設定」(実機確認に回す)

## Driving it with verify-app.mjs

Preconditions:

- 初期データの設定で、効果音が OFF になっていること。

組み込みの `settings` journey の流れ:

- **変更**: `getByRole("button", { name: "設定", exact: true }).click()` を押し、`getByLabel("開始・終了の効果音を鳴らす").check()` でチェックを入れる。`config/settings.json` の `sounds_enabled` が 5 秒以内に `true` になる。
- **保持**: `page.reload()` → 設定タブ → 同じチェックボックスが入ったままであること。`shot("settings")`。
- **戻す**: `uncheck()` で外す。`sounds_enabled` が `false` に戻る。

journey を自作するときの手順:

- **単語登録**: `getByLabel("登録する単語").fill("議事録")` で入力し、ボタン「追加」を押す。`settings.json` の `vocabulary` に行が増える。消すときは `getByLabel("議事録 を削除").click()`。
- **言語**: 「言語」の select を変えると、`language` が変わる。

## Gotchas

- モデルのダウンロードはネットワークに出て、数百 MB を落とす。頼まれない限り journey で押さない(初期データの Base で足りる)。
- 「GPU を使う」は、デバッグビルドに GPU のバックエンドがないので、無効(灰色)で出る。それが正しい。
- ホットキーを変える journey は、ユーザーの常駐アプリと同じキーにしない(登録が衝突する)。
