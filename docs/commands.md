# コマンド

普段は `init` → `add` → `run` を使います。構成を編集したり別のPCへコピーした場合は `sync`、固定済みの版を更新する場合は `update` です。

```sh
enderpin init my-world --loader fabric
cd my-world
enderpin add sodium
enderpin login
enderpin run
```

## 初期設定と日常操作

| コマンド | 動作 |
| --- | --- |
| `init [DIRECTORY]` | 対話式にワークスペースを作り、Minecraft・Java・パッケージを取得。標準設定を生成。通常のゲームセッションは起動しない |
| `status` | ワークスペースの各ターゲットの版・ロック状態・権限承認状態・次の手順を読み取り専用で表示 |
| `diff` | ロック同士（`--from`）または `files/` と `run/` の差分を表示（`--format markdown` 対応） |
| `target list` | 宣言されたターゲット・プロファイル・ローダー・メモリ設定を一覧表示 |
| `target add NAME` | 既存ワークスペースに新しいターゲットを追加してレイアウトを準備（`--profile`継承や`--no-sync`に対応） |
| `add ID_OR_URL` | パッケージを追加して同期（`--group NAME` で共有グループへ追加可能） |
| `remove NAME` | 選択対象のパッケージ宣言を削除・除外して同期。ほかの有効なパッケージの必須依存なら停止 |
| `search [QUERY]` | Modrinthを検索。端末では選択して追加、非対話環境では一覧を表示 |
| `list` | 固定されたパッケージと、パッケージ構成に対するロックの更新要否を表示 |
| `sync` | Minecraft・ローダー・Java・パッケージ・共有ファイルを準備。変更のない構成では固定済みの版を維持 |
| `run` | 固定された一つのターゲットを起動。不足ファイルはロックに従って取得し、版は更新しない |
| `update` | ランタイムとModrinthパッケージの版を更新。明示的なローダー版・パッケージ版・URLの固定は維持 |

`init` のMinecraft版は `--minecraft VERSION`、ローダーは `--loader vanilla|fabric|paper|velocity`、ローダーの固定版は `--loader-version VERSION` で指定します。名前付き環境は`--target survival --type server`などで作成します。Velocityは`--type proxy`です。詳しくは [初期セットアップ](setup.md) を参照してください。

`run --memory MIB` はJavaの最大ヒープで、省略時は対象の`memory_mib`（未指定なら2048 MiB）です。`--jvm-arg ARG` はこの起動だけに `-XX:` オプション・`-D` プロパティを追加します（繰り返し指定可）。常に使う場合は [`jvm_args`](configuration.md#jvm-options) に記載します。サーバーのEULA同意は `--accept-eula`、標準入力なしの常駐起動は `--service` です。`--offline` はEnderpinのダウンロードをオフラインにし、`--no-network` はゲームのネットワークを禁止します。[ログインと起動](launch.md) を参照してください。

### 同期前の確認

```sh
enderpin sync --dry-run --target all
enderpin sync --dry-run --offline --target survival --json
```

`sync --dry-run` は管理ファイルの追加（`+`）、更新（`~`）、削除（`-`）と、ロック・インストール状態の変更予定を表示します。ワークスペースと通常のキャッシュには書き込みません。競合や未完了のトランザクションがある場合はエラーで停止します。結果は確認時点のもので、実際の同期時にもう一度判定します。

未固定の版やURLの解決には一時キャッシュを使い、通信することがあります。`--offline` なら通信せず、構成と一致するロックが必要です。プレビューはJavaやゲーム本体を準備せず、実行に必要なキャッシュの有無も検証しません。`--locked`、`--no-ignore`、`--target` は通常の同期と同じ指定方法です。


- `status` の承認状態は、現在の内容と一致する場合は `approved`、未承認なら `pending`、再承認が必要なら `stale` です。承認ファイルが不正なら `invalid`、同期が必要な場合など照合できないときは `unknown` です。起動時にも再検証します。
- `diff --from old.lock` は版が同じでも取得先・ハッシュ・依存関係などの変更を検出します。通常の `diff` は共有元を削除したファイルも表示します。`--json` の `removals` は削除候補のパスごとに、ローカル編集による競合の有無を示します。
- `target add` は取得に失敗した場合、追加した設定を保存しません。保存後の標準設定生成に失敗した場合は、原因を解消して `enderpin init --target NAME` で再開できます。

## 権限と認証

| コマンド | 動作 |
| --- | --- |
| `permissions` | 対話式にゲーム権限を編集 |
| `permissions show` | 権限・承認状態を表示。`--json` では完全なplanとfingerprintを取得 |
| `permissions approve [FINGERPRINT]` | 端末で確認して承認、または指定したfingerprintと一致する場合だけ承認 |
| `permissions revoke` | 保存した承認を取り消す |
| `permissions allow-folder PATH [--write]` | 既存の外部フォルダを許可。既定は読み取り専用。承認は解除 |
| `permissions remove-folder PATH` | 外部フォルダの許可と承認を解除。フォルダ自体は保持 |
| `login [--client-id ID]` / `logout` | Microsoftアカウントでログイン／Enderpinの保存資格情報を削除 |

`--yes` はゲーム権限を承認しません。自動化でも、現在のplanを確認したうえで正確なfingerprintを渡す必要があります。

## 自動化と復旧

| コマンド | 動作 |
| --- | --- |
| `wrapper [--version VERSION] [--force]` | リポジトリ用の起動スクリプトと、Enderpinの固定版・SHA-256を生成。既存ファイルの置き換えは `--force` が必要 |
| `sync --locked` | パッケージとランタイムのロックが現在の構成と一致する場合だけ準備 |
| `sync --locked --offline` | 一致するロックとローカルキャッシュだけを使って準備 |
| `config show --resolved --json` | 読み取り専用の[解決済み JSON](resolved-config.md)。既定は全ターゲット、`--target NAME` で選択 |
| `lock` | パッケージの解決結果を保存。ゲームファイルの配置・ランタイムの準備はしない |
| `restore` | ローカルの管理ファイル変更を破棄し、パッケージはロック、共有ファイルは現在の `files/` の内容へ復元 |

`lock`・`restore` でも `--offline` を使えます。`sync`・`restore` の `--no-ignore` はローカルの `.enderpinignore` による除外を無視します。`update` はネットワークから版を選び直す操作です。

## オプションの置き場所

`-C DIRECTORY` と `--cache-dir DIRECTORY` はコマンドの前後どちらにも書けます。それ以外は対象コマンドの後に指定します。

```sh
enderpin -C my-world sync --target all --locked
enderpin permissions show --target survival --json
enderpin run --target survival --accept-eula --memory 1024
enderpin run --target survival --jvm-arg -XX:+UseZGC
```

- `config show`、`status`、`diff` の `--target` の既定は `all` です。`init` の既定は `client` です。`add --group` は対象をグループから決めるため `--target` を併用できません。ほかの対象選択コマンドは `client` があれば `client`、ターゲットが1つだけならそのターゲットを自動で選びます。複数の非 `client` ターゲットがある場合は、利用可能な名前を表示するので `--target <NAME>` を明示してください。
- `init`・`add`・`remove`・`sync`・`update`・`lock`・`restore`・`list` は `all` で宣言済みの全対象を選べます。新規作成時の`init --target all`だけは`client`と`server`を作成します。`run`・`search`・`permissions`は一つの名前を指定します。
- `config show` は `--resolved --json` が必須です。`--json` は `status`・`diff`・`target list`・`target add`・パッケージ操作・`sync`・`update`・`lock`・`restore`・`list`・`permissions` で利用できます。`init`・`run`・認証操作にはありません。
- `--no-interactive` は `init`・`target add`・`add`・`search`・`run`・`permissions`、`--yes` は `init`・`add`・`search` で利用できます。それ以外は対話操作を行いません。
- `enderpin --version` はEnderpin自体の版の表示です。`enderpin wrapper --version VERSION` はWrapperで固定するEnderpin版の指定です。Minecraft版の指定には使いません。

`enderpin --help` は用途別の一覧、`enderpin <COMMAND> --help` はそのコマンドの引数と使用例を表示します。旧CLIからの変更は [移行手順](migration.md#cli-changes) を参照してください。
