# サンドボックスの権限

名前付きターゲットごとに、ゲームやプロキシ全体へ許可する範囲を選びます。
すべてのMODが同じ許可を共有します。MODごとの権限宣言や、用途名を介したフォルダ割り当ては不要です。

## 試す

セットアップ後、次のコマンドで編集します。`survival`は宣言済みのサーバー名の例です。`--target`の省略時は`client`があればそれを、なければ唯一のターゲットを選びます。候補が複数なら名前を指定してください。

```sh
enderpin permissions
enderpin permissions --target survival
```

「Game permissions」で通信・ゲームフォルダの書き込み・クライアントのアカウント認証などを選び、
「External folders」で外部フォルダを追加します。Spaceで選択を切り替え、Enterで決定します。
メイン画面のEsc / Cancelは未保存の変更を破棄します。サブ画面のEscはその選択を取り消して戻ります。
高度なデスクトップ設定には、現在のOSが対応する項目だけを表示します。
別OS向けの非対応設定が残っている場合は「Reset unsupported desktop settings to defaults」で修正できます。
その操作を選ぶまでは、保存済みの禁止設定を自動的に緩めません。

「Save and review」で設定を保存し、権限とパッケージの一覧を確認して承認します。
「Save without approving」では設定だけを保存します。保存後の確認を断った場合も設定は残り、承認は保留になります。

```sh
enderpin permissions show       # 読みやすい一覧と承認状態
enderpin permissions approve    # 一覧を見て確認。ハッシュの入力は不要
enderpin run                   # 未承認なら、起動前に同じ確認を表示
enderpin permissions revoke     # 承認を取り消す
```

初回・設定変更時・MODの追加や更新時に承認が必要です。変更がなければ繰り返し確認しません。
承認は対象、OS、ワークスペースの場所、Minecraft・ローダー・ランタイムの固定情報、
導入パッケージのファイルハッシュ、共有管理下のゲーム側ファイルのパス・内容、設定、`jvm_args`、外部フォルダに結び付いています。
表示後と起動直前に内容を再確認します。起動直前は対象の実行ロックも保持します。
実行中の承認・設定・外部フォルダ変更は、ゲームを停止してから行います。

`init` はファイルの取得と[標準設定の生成](setup.md)を行います。通常のゲームセッションの起動や権限の自動承認は行いません。
バニラの `run --no-sandbox` は明示的にOS制限を無効にします（設定には保存しません）。
`--no-network` との併用はできません。Windowsでは子プロセス回収用のJob Objectを維持します。

### 自動化する場合

非対話では、調べた計画をハッシュで指定して承認する方法を残しています。
`--yes` は `init`・`add`・`search` の省略可能な確認だけを扱い、権限を自動承認しません。`run` と `permissions` には指定できません。

```sh
enderpin permissions show --json
enderpin permissions approve <fingerprint>
```

JSONには完全な実効設定、パッケージのSHA-512、承認状態とfingerprintを含みます。
GUIは `sandbox::permissions::plan` と `Local` を利用できます。

## 設定ファイル

ゲーム設定は共有する `enderpin.toml`、承認と外部フォルダはPCごとの
`.enderpin/<名前>/permissions.toml` に保存します。権限は`targets.<名前>.permissions`に直接指定し、プロファイルからは継承できません。ローカルの権限ファイルはGitで共有しません。
標準値は省略でき、Enderpinも変更された項目だけを書き出します。

```toml
[targets.client.permissions]
account_authentication = false

[targets.client.permissions.files]
read_only = ["mods", "resourcepacks", "shaderpacks"]

[targets.survival.permissions]
network = false

[targets.survival.permissions.files]
game = "read-only"
```

標準では通信・ゲームフォルダへの書き込み・音声・デスクトップ連携・スキンキャッシュ・描画キャッシュを許可し、
ナレーター・クリップボード・外部リンク・フォルダ表示・ファイル取り込みを許可します。
`init` はアカウント認証を有効にします。既存設定の明示的な禁止は変更しません。
`open_links`, `open_folders`, `import_files`, `narrator` はそれぞれ `false` で禁止できます。
ファイル取り込みの許可は、ホスト側の選択・確認画面を使う許可です。ホーム全体の読み取り許可ではありません。
`permissions.files.game` は `"read-write"`（標準）または `"read-only"` です。
`"read-only"` はゲームフォルダ全体を書き込み禁止にします。
`permissions.files.read_only` は `saves`, `screenshots`, `resourcepacks`, `shaderpacks`, `mods`, `config`, `logs`,
`plugins`, `world` から選びます。標準以外のサーバーワールド名は `world` の制限に含まれません。
読み取り専用化はファイル内容の秘密化ではありません。読み取った内容を他の許可先へコピーできます。

クライアントのスキンは `.enderpin/<名前>/cache/enderpin-assets/skins` に保存します。
検証済みassetsは読み取り専用です。ゲーム全体の書き込みを止めても、許可済みスキンキャッシュは使えます。
Linuxの描画キャッシュは `.enderpin/<名前>/cache/graphics`、macOSはOSユーザーのJava Metalキャッシュです。
macOSの描画キャッシュは同じOSユーザーの他のJavaアプリと共有されます。

`run --no-network` は、その起動だけゲームの通信許可を狭めます。
通信許可はIPの送受信・LAN・待ち受けをまとめて扱います。ポート・ドメイン単位では制御しません。

## 外部フォルダ

編集画面のほか、コマンドでも既存のフォルダを直接指定できます。追加や変更だけでは承認しません。

```sh
enderpin permissions allow-folder /absolute/path/to/schematics          # 読み取り専用
enderpin permissions allow-folder /absolute/path/to/schematics --write  # 読み書き
enderpin permissions approve
enderpin permissions remove-folder /absolute/path/to/schematics         # 許可を削除。実フォルダは残す
```

ワークスペース・ホスト認証情報と重なるパス、ファイルシステムのルート、外部フォルダ同士の重複は拒否します。
起動時にはランタイムとの重複も検査します。正規化した絶対パスを保存し、起動前に再検証します。
MODのパス設定は自動変更しません。必要に応じてMOD側にも同じパスを指定してください。

MOD単位の権限宣言や、旧ローカル設定の`[bindings]`には対応していません。
旧形式からは[移行手順](migration.md)に従い、新環境の編集画面で対象ごとに外部フォルダを指定し直して承認してください。
JAR内の `enderpin.permissions.json` は読みません。

## OSで強制できる範囲

| 項目 | macOS | Linux | Windows |
| --- | --- | --- | --- |
| ゲーム・外部フォルダの読み書き | Seatbelt | bind mount | AppContainer ACL |
| IP通信 | Seatbelt | network namespace + seccomp | AppContainer capabilities |
| 音声出力の禁止 | CoreAudio許可を外す | 音声socket・ALSA deviceを渡さない | 個別指定不可 |
| マイクの個別指定 | 対応。別途OSの同意が必要 | 音声許可時は録音も含まれる | 個別指定不可 |
| クリップボードの個別指定 | 対応 | display protocolから独立した禁止は不可 | 個別指定不可 |
| IME・全画面の追加連携 | 個別指定可能 | 個別の禁止は不可 | 個別の禁止は不可 |
| 描画キャッシュの禁止 | Java Metal cacheの許可を外す | 専用cacheを読み取り専用化 | 個別の禁止は不可 |

`microphone` を省略するとmacOSでは個別許可なしです。
`clipboard` は `"system"`（標準）、`"read-write"`、`"none"` から選びます。
`"system"` は現在のOS・バックエンドの標準動作を使う指定で、macOSでは許可します。
例えばmacOSで個別に拒否する場合は、次のように指定します。

```toml
[targets.client.permissions]
microphone = false
clipboard = "none"
```

読み取りだけ・書き込みだけのクリップボード指定はまだ対応していません。強制できない指定は受け付けません。
Linux/WindowsではどちらもOS・デスクトップ接続の制約に従います。
Linux/Windowsで省略している項目を「拒否できている」とは表示しません。
例えばLinuxで `audio = true` と `microphone = false` を組み合わせると停止します。
Windowsでは `microphone` の明示指定、`clipboard = "system"` 以外、`audio = false` / `desktop_integration = false` /
`graphics_cache = false` を拒否します。ヘッドレスサーバーにはデスクトップ権限を付けません。

LinuxはWaylandが指定された環境ではWaylandを優先し、失敗時にX11へ自動切り替えしません。
X11は他クライアントへのアクセス、Waylandはcompositor protocolへのアクセスを伴います。
音声は利用可能なローカルPulseAudio、PipeWire、ALSAの順に接続します。これらは出力専用の接続ではありません。
NVIDIAの描画用デバイスも許可します。これらの制約を承認画面に表示します。
WindowsにはAppContainer固有のプロファイル保存領域もあります。

Windowsのクライアント起動では、GLFWのマウス閉じ込めに必要なウィンドウステーションの
`WINSTA_WRITEATTRIBUTES` を、起動ごとに生成する専用capability SIDへ付与します。
サーバーには付与せず、プロセスの終了・起動失敗時にそのSIDのACEだけを除去します。
この権限はデスクトップ全体のカーソル制御に関わり、特定ウィンドウだけの権限ではありません。
全AppContainerへの許可、ファイル権限やデスクトップの整合性レベルの緩和は行いません。

読み取り専用のMODディレクトリは書き込み・削除・名前変更を禁止します。
事前に存在するシンボリックリンク、Windows reparse point、ハードリンク、特殊ファイルをデータ領域で拒否します。
Windowsは権限の組み合わせを変えたときに別のAppContainer SIDを使い、以前のSIDのACLを新しいプロセスに引き継ぎません。

Windowsでは許可したディレクトリとその内容だけにACLを付けます。`C:\Users`などの親ディレクトリのACLは変更せず、管理者権限も要求しません。
JDKの通常の`Path.toRealPath()`はパスの各階層を列挙し、`File.createTempFile()`はドライブルートの情報を問い合わせるため、許可範囲外で失敗します。Windowsサンドボックスではこれらの処理に専用のJava/JNIアダプターを追加します。
アダプターは子プロセス自身のAppContainerトークンで対象を開き、ファイルハンドルから実パスを取得します。ホストが渡すのはドライブとNTボリューム名の対応だけで、ファイルの読み取りをホストへ代行させません。
テンポラリファイル名の長さ制限も、許可済みディレクトリのハンドルから取得します。
アダプター本体は内容ハッシュで配置して読み取り専用にし、JDKの対象メソッドに適用できなければ起動を中止します。`NOFOLLOW_LINKS`を明示した呼び出しはJDK本来の実装を維持するため、許可範囲外の親で拒否される場合があります。
古いプロファイルとACLエントリの自動掃除はまだ行いません。

## 認証とナレーター

MonaLauncherの認証brokerとナレーターbridgeを [GPLv3で再利用](third-party.md) しています。
`account_authentication = true` のクライアントはゲームへプレースホルダーだけを渡し、Minecraftのアクセストークンと
チャット署名用の秘密鍵をホスト側に保持します。Microsoftの更新資格情報はOSストアだけに保持します。
Unixは継承したsocket pair、Windowsは接続済みのpipe handleを使います。汎用HTTPプロキシや任意データの署名APIではありません。
ゲームの `network` が無効でも、承認済みの従来のアカウント認証はホスト側で実行できます。
Realms・通報・フレンド・プレゼンスの仲介には、アカウント認証と `network` の両方が必要です。
宛先は公式Realms API、およびMinecraft Servicesの必要なパスに固定し、ゲーム指定の資格情報やリダイレクトは使いません。
`logout` やアカウント変更で仲介を失効させます。既に確立したサーバー接続を切断する操作ではありません。

アダプターは[認証対応表](auth-compatibility.md)に記載したMinecraftとJava、VanillaまたはFabric 0.19.5 / 0.20.1に限定し、
公式authlibとFabric Loaderのハッシュを検査します。未対応版やブリッジ失敗では起動を停止し、生トークンへ戻しません。
バージョン別・OS別の実測範囲は [検証記録](verification.md) を参照してください。
旧方式の `profilekeys` キャッシュは仲介へ切り替える起動で削除し、バックアップしません。
`account_authentication = false` はアカウントを使わない起動で、認証必須サーバーへの自動参加はできません。

`narrator = true` はゲームのナレーター要求だけをホストの音声エンジンへ渡します。
WindowsはSAPI、macOSはAVSpeechSynthesizer、Linuxは `/usr/bin/espeak-ng` を使います。
テキスト長・要求頻度・キューを制限し、ゲーム終了時に停止します。Linuxでは事前にespeak-ngの導入が必要です。
音声エンジンが利用できなければ警告してナレーターだけを無効にし、ゲームの起動は続けます。
この設定は他MOD独自の音声合成を識別して禁止する機能ではありません。

## ホストとの連携

外部リンクはHTTP/HTTPS、フォルダ表示はゲーム内または承認済み外部フォルダ内に限ります。
スクリーンショットはPNG署名を検査したコピーを表示します。任意の実行ファイルやURI schemeは開きません。
ファイル選択とリソースパックのドラッグ＆ドロップはホストの選択・確認画面で許可したデータだけを取り込みます。
Linuxの選択画面には `zenity`、フォルダ表示には `org.freedesktop.FileManager1` 対応のファイルマネージャーが必要です。

コピーはクライアントの `.enderpin/<名前>/imports/` に保存し、ゲームには読み取り専用で渡します。
1回につき32項目、合計2 GiB・10万エントリまでです。リンクや特殊ファイルは取り込みません。
コピーは起動をまたいで残るため、不要になった取り込みキャッシュはゲーム終了後に削除できます。
これらの制限と未検証機能があり、現時点で全OS・全Vanilla操作の完全互換を保証するものではありません。

## 境界と次の段階

権限は同じMinecraftプロセス全体に適用されます。MODごとの強制隔離は行いません。
ファイル検査とハッシュによる承認の対象はロックで管理するパッケージです。手動配置した管理外MODはこの検査に含みません。
ファイル取り込み以外の実行中の追加要求・承認、ゲーム通信の宛先別制御、任意コードを実行するプラグイン機構は含めません。
