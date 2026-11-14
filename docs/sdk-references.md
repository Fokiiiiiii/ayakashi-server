# SDK 実装の参考資料

- [LegendServer](https://github.com/FlyGame91/LegendServer) は、別ゲームのオフラインサーバーで、DMM の PC SDK・Recibo 系のレスポンスを再現している。今回の Android SDK と同一仕様だとは限らない。
- [myGameTools の OSAPI 処理](https://github.com/dewrfe53535/myGameTools/blob/e165ae2e6b45bad8cbc475dc098dd14271e8153c/dmm/general/mitm/dmmMitmCommon.py) は gadgets/makeRequest を扱うが、保存した応答を返す方式。本サーバーの実行時には使用しない。
- [AikaSeggs の DMM 認証](https://github.com/raphaeIl/AikaSeggs/blob/b1fbbf5cc5ed091b76633fa1165fb4a5a752353b/AikaSeggs.GameServer/Controllers/SDK/DMMAuthController.cs) は別ゲームのローカル認証の例。今回の Android クライアントとの直接互換性は未確認。

今回の SDK は、この APK と通信で観察した Config.Get、User.Check、issueSessionId、gadgets/makeRequest の形を基に、単一ローカルユーザーの認証状態を生成する。対象外の SDK 機能は未実装。外部実装のコードは組み込んでいない。
