# MODを追加・更新する

```sh
enderpin init my-world --minecraft 1.21.1 --loader fabric
cd my-world
enderpin add lithium --target client
enderpin add sodium --target client
enderpin search iris
enderpin list --target all
enderpin sync --target all
```

`--target client`が標準です。この例はクライアント一つの構成です。複数ターゲットは[設定例](configuration.md)のように宣言し、`--target survival`などで対象を選びます。検索は一つの対象を指定します。

`add --target all`は宣言された全対象へ直接追加します。FabricのMODをVelocityなどへも追加すると互換性検査で停止するため、対象を指定してください。複数対象で同じ宣言を使う場合は、manifestの`groups.<名前>.packages`に記述し、利用するターゲットやプロファイルの`groups`で選びます。

別のPCではGitから構成・ロックを取得し、必要な対象だけを同期します。

```sh
enderpin sync --target client --locked
```

`--locked` は構成とロックの不一致を拒否します。通常の `sync` は手編集された構成を解決し、既存の固定版を維持します。最新版へ進める場合は `update` を使います。


## Modrinthで複数のMODを選ぶ

Fabricの初期設定と `enderpin search lithium` で同じ選択画面を使えます。検索語やカテゴリを変更しても選択は残ります。例えばLithiumをSpaceで選び、`/` からSodiumを検索してSpaceで追加し、Tabで2件を確認してEnterで進みます。

| キー | 操作 |
| --- | --- |
| ↑ ↓ / ← → | 候補を移動 / 前後のページへ |
| Space / Tab | 選択を切り替える / 選択済み一覧と検索結果を切り替える |
| `/` | 新しい検索語を入力 |
| S / C | 関連度・ダウンロード数・フォロー数・新着・更新順で並べ替え / カテゴリで絞り込み |
| D | 対応版の依存関係、ファイルサイズ、変更履歴を表示。↑ ↓ でスクロール、Escで戻る |
| V | 対応ビルドを選んで追加。リリース以外の版も選べるので種別を確認してください |
| Enter | 選択した候補をまとめて確認。検索結果で未選択ならカーソル位置の1件を選ぶ |
| Esc | 選択を取り消す。初期設定ではMOD選択前の状態で続行 |

`search` では、Vで版を明示するとそのModrinthバージョンIDを設定に固定します。Autoの場合は通常の更新対象です。`init` は従来どおり採用した版を固定します。既に設定したパッケージは `[added]` と表示し、検索から上書きしません。

`search` は導入前に対象と解決したパッケージを表示し、確認後にまとめて同期します。`--yes` は確認を省略します。`--json`、`--no-interactive`、非端末では検索結果だけを返します。

## 公開HTTPSファイル

```sh
enderpin add https://example.org/releases/example.jar --kind mod --name example
```

URLは実在する公開ファイルに置き換えてください。種類は `mod`、`resourcepack`、`shader`、`plugin` から明示します。必要な依存は別途追加します。取得したファイルのSHA-512とサイズを固定し、次回以降の不一致を拒否します。

更新する場合は、同じ名前で新しいURLを指定します。`update` はURL由来のファイルの内容を取り直しません。認証、非公開アドレス、HTTPへのリダイレクトには対応していません。1ファイルの上限は1 GiBです。


## 任意依存と個人用ignore

対話的な `add` では任意依存をSpaceキーで選べます。選択は構成に保存します。スクリプトでは `--optional project-a,project-b` で明示できます。必須依存を自動追加し、衝突時には停止します。過去版の組み合わせを総当たりする機能はありません。

`.enderpinignore` はGit管理外です。1行に1つの名前・IDを指定します。

```text
# このPCのクライアントだけ除外
client:iris
# survivalだけ除外
survival:example-server-mod
# 全ターゲットで除外
example-mod
```

コロンの前は実行種別ではなくターゲット名です。他の有効なパッケージの必須依存を除外すると停止します。`sync --no-ignore` は個人設定を適用しません。ロックは完全な共有構成を保持します。


## 更新・削除する

```sh
enderpin update --target all
enderpin remove sodium --target client
```

`update` は選んだ対象のランタイムとModrinthパッケージを更新します。構成に明示したローダー版・Modrinth版ID・URLの固定内容は維持します。通常の `sync` は既存の固定版を維持します。更新後は差分を確認し、設定とロックを一緒にコミットしてください。

`remove`にはmanifestのパッケージ名を指定します。対象の直接宣言を削除し、グループやプロファイルからも再導入されないよう、その対象の`disabled`に記録します。共有宣言やほかのターゲットは変更しません。ほかの有効なパッケージの必須依存を除外する操作は、保存せず停止します。直接宣言だけを外して依存として残す場合は、manifestの該当する`packages`から宣言を削除し、`disabled`に入れずに同期してください。
