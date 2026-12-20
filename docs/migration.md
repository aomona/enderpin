# 旧形式からの移行

format 4は名前付きターゲットと`<名前>/files/`・`<名前>/run/`の配置を使用します。format 3以前を読み込むと手順を示して停止し、ワールドや設定を自動で移動しません。v0.1.8以前を固定したWrapperもformat 4を解釈できません。v0.2.0以降への更新が必要です。

## format 3 → 4

旧`server`を`survival`へ移す場合の対応は次のとおりです。`server`という名前を維持することもできます。

| format 3 | format 4 |
| --- | --- |
| `[client]` | `[targets.client]`と`type = "client"` |
| `[server]` | `[targets.survival]`と`type = "server"`。Velocityなら`type = "proxy"` |
| `[server.packages.<名前>]` | `[targets.survival.packages.<名前>]` |
| `[server.permissions]` | `[targets.survival.permissions]`。子の`files`テーブルも移す |
| `[common.<名前>]` | `[groups.common.packages.<名前>]`。利用対象に`groups = ["common"]` |
| `files/client/`・`files/server/` | `client/files/`・`survival/files/` |
| `files/common/` | `shared/common/files/`。利用対象に`file_groups = ["common"]` |
| `run/client/`・`run/server/` | `client/run/`・`survival/run/` |
| `.enderpinignore`の`server:<パッケージ名>` | `survival:<パッケージ名>` |

1. ゲームを正常終了し、manifest・lock・`files/`・`run/`・`.enderpin/`を含む環境全体をバックアップします。
2. 新しい作業ディレクトリに`format = 4`のmanifestを作ります。`[client]`は`[targets.client]`と`type = "client"`、`[server]`は`[targets.<名前>]`と`type = "server"`にします。Velocityは`type = "proxy"`です。パッケージの子テーブルも同様に移します。
3. `[common.<MOD名>]`は`[groups.common.packages.<MOD名>]`へ移し、必要なターゲットだけに`groups = ["common"]`を指定します。複数manifestを統合する場合は、各Minecraft版・ローダー・パッケージを確認して共通化します。
4. 旧`files/client/`・`files/server/`を新しい`<名前>/files/`へコピーします。旧`files/common/`は`shared/common/files/`へコピーし、必要な対象に`file_groups = ["common"]`を指定します。パッケージ共有とファイル共有は独立しています。
5. 旧lockのファイルを保管し、旧環境の実際のloader版・直接パッケージ版をmanifestへ固定してから、新ディレクトリで`enderpin sync --target all`します。これは新しいlockを生成するため、推移依存やJavaを含む版・ハッシュの差分を旧lockと比較してください。数字のformatだけを書き換えて同じ解決結果とみなすことはできません。
6. 旧`run/<旧名>/`のワールド、プレイヤーデータ、必要なローカル設定を新`<名前>/run/`へコピーします。新しく同期されたMOD・ランタイムを旧ファイルで丸ごと上書きしないでください。共有管理に入れる既存設定は`files/`へコピーし、未管理ファイルと衝突しないよう退避します。
7. `permissions show --target <名前>`で新しい実行計画を確認し、対象ごとに承認します。旧承認をコピーして再利用しません。EULAの同意、秘密情報、外部フォルダもホストごとに確認します。
8. ワールドとプレイヤーデータが正しいことを確認してから運用を切り替えます。検証が終わるまで旧環境とバックアップを保持します。

新しい`.gitignore`には`/*/run/`・`/.enderpin/`・`/.enderpinignore`を追加します。旧形式の`/run/`だけでは新しい配置を除外できません。ローカルの`.enderpinignore`を使う場合はターゲット名を書き換え、旧`.enderpin/`の台帳や承認を新環境へコピーしないでください。

Wrapperを使う場合は`enderpin wrapper --version 0.2.0 --force`で更新し、`enderpinw`・`enderpinw.ps1`・`enderpin-wrapper.properties`をコミットします。これはCLIの固定版の更新で、manifestやワールドの移行は行いません。

## format 2以前から移行する

format 2のゲームデータは直下の`client/`・`server/`にあります。format 3用の`run/client/`・`run/server/`をコピーする手順を、その実際の保存先に読み替えます。共有したい設定だけを新しい`<名前>/files/`へ取り出し、ワールド・プレイヤーデータ・個人設定は`<名前>/run/`へ移してください。MODやランタイム、古い管理台帳を丸ごとコピーせず、新しいmanifestとlockから準備します。

それ以前の形式も旧版での実際のゲーム保存先を確認してバックアップし、新しいディレクトリへ移します。manifest・権限・承認についても上の手順に従い、旧形式を上書きして再利用しないでください。

## ターゲットの改名・削除

manifestから名前を消しても、そのディレクトリとlockの旧エントリを自動削除しません。改名は新しい名前の対象を作る操作として扱います。停止・バックアップした上で必要なデータを明示的に移し、新しい名前で同期・再承認してください。

## 権限設定の新形式へ移行する

旧`[client.sandbox]`、MOD単位の権限宣言、古い`game_write`等はサポートしません。`[targets.<名前>.permissions]`と`permissions.files`でゲームプロセス全体の設定を指定します。詳細は[設定](configuration.md)と[サンドボックス](sandbox.md)を参照してください。

## CLIの変更 {#cli-changes}

`--target`は固定のclient/serverではなくmanifestの名前を選びます。`init --target survival --type server`で名前付き環境を作り、既存manifestは`init --target all`で初期化します。以前のformat 3 CLIを使う場合は、対応する旧バージョンのドキュメントを参照してください。
