# 別のPCと共有する

同じMODと設定を再現するには、構成・ロック・共有ファイルをGitへ保存します。ワールドや個人の認証情報は共有しません。以下は`client`と`survival`を宣言した構成の例です。名前は自身の[ターゲット設定](configuration.md)に合わせてください。

## 共有元で準備する

対象のゲームを終了してから実行します。

```sh
enderpin sync --target all
```

共有したいMOD設定などを `shared/common/files/`、`client/files/`、`survival/files/` に置きます。`shared/common/files/`を使う対象には`file_groups = ["common"]`を指定して反映を確認します。パッケージの`groups = ["common"]`だけではファイルを共有しません。

```sh
enderpin sync --target all --locked
```

Gitへ追加するのはmanifest・lockと各対象の`files/`、選択された`shared/`です。

```sh
git add enderpin.toml enderpin.lock client/files/ survival/files/ shared/common/files/ .gitignore
git commit -m "Pin Minecraft workspace"
```

存在するディレクトリだけを追加します。`<名前>/run/`、`.enderpin/`、`.enderpinignore`はGit管理外です。共有先にはv0.2.0以降を用意するか、[Wrapper](installation.md#repository-wrapper)でv0.2.0以降を固定してください。

## 別のPCで再現する

リポジトリをcloneし、そのディレクトリで必要なターゲットだけ準備します。format 4対応のEnderpinを使用します。

```sh
# クライアントを使うPC
enderpin sync --target client --locked
enderpin run --target client
```

```sh
# サーバーを動かすPC
enderpin sync --target survival --locked
enderpin run --target survival --accept-eula
```

サーバーのコマンドは [Minecraft EULA](https://aka.ms/MinecraftEULA) に同意した場合のみ実行してください。権限の承認・外部フォルダ・アカウントのログインはPCごとに設定します。共有元の承認は引き継ぎません。

## 変更を取り込む

ゲームを終了してGitの変更を取り込み、同じ対象を `sync --locked` で準備します。共有元とローカルの設定が食い違う場合は停止するので、[共有設定の競合](workspace.md#editing-settings) を解消してください。

`--locked` は構成とロックの不一致を拒否します。共有元でロックを更新し忘れた場合は、共有元で同期してロックもコミットします。受け取った側が勝手に最新版を選ぶためのオプションではありません。

## オフラインで準備する

必要なファイルがすべてキャッシュにある場合だけ使えます。

```sh
enderpin sync --target client --locked --offline
```

`--offline` はファイル準備に関する指定です。Wrapper自体も初回取得を済ませておく必要があります。認証付きクライアントのセッション更新や承認済みの認証仲介には、別途ホスト側のネットワークを使います。

## ワールドは別にバックアップする

構成のGit履歴から、ワールドの進行状況は復元できません。ゲームを正常終了してから `client/run/saves/` や `survival/run/world/` をバックアップしてください。サーバーの `level-name` を変えた場合は、そのワールドディレクトリも対象です。
