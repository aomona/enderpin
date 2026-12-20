# Enderpinについて

Minecraftのクライアントとサーバーを、同じ設定で準備・共有するCLIです。

Minecraft・Java・Fabric・Paper・Velocity・MODのバージョンを固定して、別のPCでも同じ構成を再現します。format 4では、一つの構成で名前付きのクライアント・複数サーバー・プロキシを管理できます。

## 最初の一歩

1. [インストール](installation.md) — 公開版か、最新のソース版を選ぶ。
2. [初期セットアップ](setup.md) — Minecraftの版・ローダー・MODを選ぶ。
3. [ログインと起動](launch.md) — 権限を確認し、クライアントやサーバーを起動する。

```sh
enderpin init my-world --loader fabric
cd my-world
enderpin add sodium
enderpin login  # 初回のアカウント認証
enderpin run
```

`init` は準備、`run` は起動です。クライアントのアカウント認証は既定で有効です。初回は `enderpin login` でログインしてください。アカウントなしで試す場合は `enderpin run --demo` を使います。

## 複数のターゲットを管理する

[設定例](configuration.md)のように`targets.client`・`targets.survival`・`targets.creative`・`targets.proxy`を一つの`enderpin.toml`に宣言します。

```sh
enderpin init --target all --no-interactive
enderpin run --target survival --accept-eula
```

`--target`は宣言した名前を選びます。サーバーの`--accept-eula`は[Minecraft EULA](https://aka.ms/MinecraftEULA)に同意した場合だけ指定してください。共通の起動設定には`profiles`、パッケージ共有には`groups`、設定ファイル共有には`file_groups`を使います。詳しくは[初期セットアップ](setup.md)と[ファイル構成](workspace.md)を参照してください。

## やりたいことから探す

| やりたいこと | 読むページ |
| --- | --- |
| MODを追加・更新・除外する | [MODを管理する](packages.md) |
| 複数サーバーの設定をまとめる | [ターゲット・プロファイル・グループ](configuration.md) |
| 共通設定と個人設定を分ける | [ファイル構成と共有設定](workspace.md) |
| 友人や別のPCと同じ構成を使う | [別のPCと共有する](sharing.md) |
| ゲームの通信や書き込みを制限する | [権限とサンドボックス](sandbox.md) |
| 旧バージョンの環境を引き継ぐ | [旧形式から移行する](migration.md) |
| 同期・起動のエラーを調べる | [困ったときは](troubleshooting.md) |

## 3つの役割

**`enderpin.toml` は、使いたい構成。** Minecraftの版、ローダー、MOD、ゲームの権限設定を記述します。

**`enderpin.lock` は、実際に決まった配布版。** ダウンロードするファイルの版とハッシュを固定します。通常の同期ではその版を保ち、`update` で明示的に更新します。

**`<名前>/files/`は共有する入力、`<名前>/run/`はプレイする場所。** MOD設定などは各対象の`files/`へ。ワールドや個人設定はその対象の`run/`に残ります。`run/` はバックアップが必要なデータです。

## このドキュメントの対象

Enderpin v0.2.0の構成形式 `format = 4` を説明しています。「v4」はCLIのバージョン番号ではありません。v0.1.8以前の環境は旧形式のため、更新前に[移行手順](migration.md)を確認してください。

Vanilla・Fabricのクライアントとサーバー、Paperサーバー、Velocityプロキシを扱います。対応OSや未検証の動作は [対応環境と制限](platforms.md)、実行済みのテストは [検証記録](verification.md) にまとめています。
