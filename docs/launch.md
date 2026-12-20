# ログインと起動

`sync` は選択したターゲットのMinecraft本体・ローダー・Temurin JDKの配布版とハッシュをロックし、現在のOS・CPU用のファイルを取得します。ローダーはFabric・Paper・Velocityにも対応しています。全対象を準備するには`sync --target all`を使い、`enderpin.toml` と `enderpin.lock` をGitへ追加してください。別のPCでは必要なターゲットだけを準備できます。

`run`は一つのターゲットを起動します。以下は[設定例](configuration.md)の`survival`と`proxy`を使います。サーバーは [Minecraft EULA](https://aka.ms/MinecraftEULA) を確認し、同意する場合に明示して起動します。

```sh
enderpin run --target survival --accept-eula
```

同意は`survival/run/eula.txt`に保存します。ログを表示しながら `list`、`stop` 等のコンソール入力を使えます。Ctrl-Cは終了を要求し、2回目で強制停止します。保存完了まで自動的に待ち、時間だけを理由に強制終了しません。

Velocityは`enderpin run --target proxy`で起動します。複数の対象を動かす場合は、対象ごとに別のターミナルやサービスから実行します。待ち受けポートと接続先は各対象の`files/server.properties`や`files/velocity.toml`で設定し、同じホストでポートが重ならないようにしてください。

## Microsoftアカウントで参加する

`init` で作ったクライアントはアカウント認証が既定で有効です。以前に無効にした場合は `enderpin permissions` の「Game permissions」で有効にして保存してください。

クライアントはMicrosoftの公開クライアントアプリケーションIDを使ってデバイスログインします。既定のIDは `f8d68570-e721-4aba-9c3e-1052d41e431a` です。別の登録済みIDを使う場合は `enderpin login --client-id YOUR_REGISTERED_CLIENT_ID` で上書きできます。

```sh
enderpin login
enderpin run --target client --connect localhost:25565
```

表示されたURLとコードを使ってブラウザでログインします。`--connect` はQuick Play対応版で利用でき、省略すると通常起動します。Microsoftの更新用資格情報はEnderpin専用のOS資格情報ストアへ保存し、構成・ロックには保存しません。`enderpin logout` で削除し、起動中の認証仲介も失効させます。既に確立したサーバー接続を切断する操作ではありません。

Minecraftのアクセストークンとチャット署名用秘密鍵はホスト側に保持し、ゲームにはプレースホルダーと用途を限定した認証ブリッジを渡します。対応するMinecraft・Java・authlibの組み合わせを検査し、未対応版では停止します。[認証とナレーターの対応範囲](sandbox.md#認証とナレーター) を参照してください。

起動は常に固定済みの構成を検証します。実行環境を更新する場合は `update`、Gitで戻したロックを再現する場合は `sync --locked` を使います。Fabricの版を構成で指定するには各対象に `loader_version = "0.19.5"` のように記入します。
