# ローカルサーバー

8.3.0 クライアントを対象に開発中。ゲートウェイ、ゲームサーバー、SDK サービスは Rust で実装し、保存済み通信応答の再生は行いません。同一端末のキャッシュを使い、ローカルプレイヤーでホームを表示できることを確認済みです。

## 構成

| プロセス | アドレス | 役割 |
|---|---|---|
| mitmproxy | 127.0.0.1:18080 | LDPlayer の通信をローカルへ振り分ける |
| gateway | 127.0.0.1:18081 | API と SDK の入口 |
| game-server | 127.0.0.1:18082 | 起動、認証、マスター、プレイヤー関連の処理 |
| sdk-server | 127.0.0.1:18083 | ローカル SDK ユーザーとセッション |

プロキシを経由する通信では、game.ayarabu.com/AssetBundles/ のみ外部へ転送し、ゲーム API・SDK はローカルへ送ります。その他の要求にはローカルで応答します。Android のプロキシ設定を迂回する通信まで遮断できているかは未検証です。

## この端末で起動

LDPlayer の emulator-5554、root、ADB、Rust、mitmdump、Git for Windows の OpenSSL が必要です。リポジトリのルートで実行します。

~~~powershell
python server/tools/run_local.py
~~~

実行中の端末で Enter を押すとアプリとサービスを停止し、一時的な Android プロキシ、ADB reverse、CA マウントを戻します。別の ADB シリアルは引数で指定できます。利用データは data/ に置き、ビルドや一時ログは Codex の work/ayakashi-server に作成します。

## データ

data/ayakashi-private.sqlite はこの端末のローカル DB です。8.3.0 のマスター 382 表・696,735 行、406 種のバージョン、取得済み 5 種のマスター配信データを含みます。377 種の型とファイル名を照合し、うちバージョンが一致する 376 種と、別途取得した更新分を優先して提供します。残る対応は未確定です。

新しいローカルプレイヤー、SDK ユーザー、セッション、式神、編成、ミッションと画面保存状態は SQLite に保存します。チュートリアル進行の初期値には TutorialStep.Completed = 10000 を使用します。保存済みの実アカウント応答は使用しません。

マスターはクライアントのキャッシュから作成するため、DB と暗号処理用ファイルは Git に含めません。既存のローカル DB からマスターのみを新しい DB に移す場合は、別の出力先を指定します。プレイヤーや SDK セッションはコピーしません。

~~~powershell
python server/tools/make_database.py data/ayakashi-private.sqlite C:/Users/yutai/Documents/Codex/2026-11-14/l2ccp-cdn/work/new-private.sqlite
~~~

## 現在の限界

- SDK は単一ローカルユーザー向けで、DMM の全 API・マルチユーザー認証は未実装です。
- ホーム周辺は DB に対応するデータと、新規プレイヤー向けの空状態を生成します。未実装のシステムの動作や報酬を保証するものではありません。
- 物語戦闘の開始・失敗 API は試験実装です。AP 消費・失敗時返却を扱いますが、報酬の損失を防ぐため成功 API は報酬生成の実装まで拒否します。実クライアントでの戦闘は未検証です。
- 起動時には利用者の既存マスター／アセットキャッシュが必要な場合があります。

## テスト・ストーリー解析

~~~powershell
cargo test --manifest-path server/Cargo.toml
python -m unittest discover -s server/tests -p 'test_*.py'
cargo run --manifest-path server/Cargo.toml --bin story-inspect -- <EVSCまたはSTRLファイル>
~~~

story-inspect は EVSC 命令と STRL の列挙までです。表示・音声を含むストーリー再生機は未実装です。
