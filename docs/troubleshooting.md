# 困ったときは

まず `enderpin --version` と、実行しているディレクトリを確認してください。このサイトはEnderpin v0.2.0の `format = 4` を説明しています。Wrapperを使う場合は`./enderpinw --version`で固定版も確認してください。

## `enderpin` が見つからない

インストールに使ったnpmまたはBunのグローバル実行ファイルの場所をPATHへ追加します。Bunは `bun pm bin -g` で確認できます。[インストール方法](installation.md) を参照してください。

## `init` で既存設定を変えられない

既存manifestがある場合、`init`はその構成で対象を準備し、未作成の標準設定を生成します。`--minecraft`・`--loader`・`--type`などの作成オプションは併用できません。ターゲットの追加やMinecraft版の変更は`enderpin.toml`を編集してから、`init --target <名前>`または`sync --target <名前>`を実行してください。既存のワールドを別のMinecraft版で使う前にバックアップします。

## `unknown target "client"`

`--target`の省略時は`client`を選びます。`survival`など別の名前だけを宣言した構成では、`enderpin run --target survival`のように名前を明示してください。`--target server`も`server`という名前の宣言が必要です。`run`・`search`・`permissions`には`all`を指定できません。

## `configuration differs from the lock`

構成とロックが一致していません。意図して `enderpin.toml` を変更したなら、ゲームを終了し、対象を指定して `sync` を実行してからロックの差分を確認します。

```sh
enderpin sync --target all
```

Gitから受け取った構成なら、共有元でロックもコミットされているかを確認してください。

## `shared file conflict`

共有元とゲーム側の両方が変更されています。ゲーム側の内容を残すなら、対応する `files/` へコピーして再同期します。共有元へ戻すなら、対象のローカル変更を破棄することを確認して `restore` を使います。

```sh
enderpin restore --target client
```

`restore` は対象の管理MODと共有ファイル全体に作用します。ワールドを含む `run/` 全体を削除して解決しないでください。

## `unmanaged filename collision`

Enderpinが管理していない同名ファイルがあります。必要な内容をバックアップし、同名ファイルを別の場所へ退避してから同期します。`restore` でも管理外ファイルを上書きしません。

## `managed file was modified`

固定されたMODなどのファイルが変更されています。共有元のMOD設定を編集したい場合は、JARではなく `files/` 内の設定を変更します。固定済みの配布ファイルへ戻す場合のみ `restore` を使います。

## `required dependency ... is disabled`

`remove`や`disabled`で除外したパッケージを、ほかの有効なパッケージが必要としています。依存元も取り除くか、必須依存の除外を取り消してください。直接宣言だけを外して依存として残す場合は、manifestの`packages`から該当宣言を削除し、`disabled`に入れずに同期します。[パッケージの更新・削除](packages.md#更新・削除する)を参照してください。

## オンラインサーバーに参加できない

初期設定ではアカウント認証が有効です。無効にした場合は、`enderpin permissions` でクライアントのアカウント認証を有効にして保存し、`enderpin login` を実行します。[ログインと起動](launch.md) の順序を確認してください。

## 権限の承認を求められる

初回や、権限・MOD・共有管理下のファイルが変わった場合に承認が必要です。`enderpin permissions show --target <名前>`で対象の内容を確認し、意図した変更なら同じ対象を承認してください。ゲームを実行中の場合は先に終了します。管理ファイルはコメントだけの変更でもハッシュが変わるため、再承認が必要です。

## サンドボックスを開始できない

Linuxではbubblewrapと利用可能なユーザー名前空間が必要です。ほかにもOSごとの制限があります。[対応環境](platforms.md) と [権限の制約](sandbox.md) を確認してください。失敗時に自動で隔離なし起動へ切り替えることはありません。

### Ubuntu 26.04で `bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted` と表示される

Ubuntu標準の `bwrap` と旧Enderpinの `enderpin-bwrap` が同じ `/usr/bin/bwrap` に適用されていると、ネットワークを隔離する際にループバックの設定が失敗します。次のコマンドで読み込み済みのプロファイルを確認できます。

```sh
sudo grep -E '^(bwrap|enderpin-bwrap) ' /sys/kernel/security/apparmor/profiles
```

両方が表示される場合、修正版のAnsibleデプロイで移行できます。手動管理のホストでは、修正版のリポジトリのルートから次を実行します。

```sh
sudo sh deploy/ansible/files/ubuntu-bwrap.sh /usr/bin/bwrap
```

標準の `bwrap (enforce)` が有効な場合、旧テンプレートと完全一致する `/etc/apparmor.d/enderpin-bwrap` だけを解除・削除します。独自の編集やシンボリックリンクがある場合は処理を止めます。最後に一般ユーザー権限でネットワーク隔離を検証します。OS全体のユーザー名前空間制限を変更する必要はありません。

## `unsupported manifest format`

v0.2.0では`expected manifest format 4`と表示される場合もあります。実行ファイルとワークスペースの形式が異なります。v0.1.3は `format = 2`、v0.1.8は`format = 3`、v0.2.0は`format = 4`です。[インストール](installation.md) と [手動移行手順](migration.md) を確認してください。数字だけを書き換えず、既存環境全体をバックアップしてから移行します。
