# プレイ仕様の調査

調査対象は 8.3.0 クライアントと同版マスター。公式ヘルプと有志 Wiki を Obscura で確認し、クライアントの enum・API 型、ローカルマスターと突き合わせる。

- [AP / BP の公式ヘルプ](https://www.ayarabu.com/html/help/bouken/apbp/apbp.html)：AP と BP は 3 分ごとに 1 回復し、AP の最大値はプレイヤーレベルに応じて上がる。
- [物語の公式ヘルプ](https://www.ayarabu.com/html/help/bouken/monogatari/monogatari.html)：クエスト開始時に AP を消費し、敗北・撤退では返却。初級クリアで同話の中級・上級と次話の初級が解放される。
- [編成の公式ヘルプ](https://www.ayarabu.com/html/help/shikigami/formation/formation.html)：1 編成の式神は最大 6 体。各式神に武器と防具を各 1 個装備でき、武器種は式神と一致する必要がある。
- [物語の有志 Wiki](https://ayarabu.wikiru.jp/?%E7%89%A9%E8%AA%9E)：章やボス、任務報酬、攻略情報を掲載。個別コメントや攻略体験はゲーム内部の確定式として扱わない。

マスターの主な対応は `MasterDataType.Unit=1 → unm`、`MainQuestEpisode=21 → maqem`、`MainQuest=22 → maqm`、`Wave=11 → wam`。8.3.0 の `MasterDataType` 宣言・各型のフィールド順とマスターのヘッダー、バージョンを照合し、`server/contracts/master-map.json` に保存した。377 種を対応付け、376 種でバージョンも一致。更新後のマスターが個別取得できた種類はそちらを優先する。

`battle` モジュールは開始時の AP、アクティブ戦闘、失敗時返却、成功時の進行を SQLite 取引として扱う。MainQuestStart、BattleSessionFetch、MainQuestFail に試験的に接続し、SQLite での AP 消費・失敗時返却・重複終了拒否を合成データで検証した。報酬が失われないよう MainQuestSucceed は報酬生成の実装まで拒否する。BattleSessionFetch の一部フィールドと Common ルールは暫定であり、実クライアントの戦闘は未検証。
