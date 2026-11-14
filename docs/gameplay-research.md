# プレイ仕様の調査

調査対象は 8.3.0 クライアントと同版マスター。公式ヘルプと有志 Wiki を Obscura で確認し、クライアントの enum・API 型、ローカルマスターと突き合わせる。

- [AP / BP の公式ヘルプ](https://www.ayarabu.com/html/help/bouken/apbp/apbp.html)：AP と BP は 3 分ごとに 1 回復し、AP の最大値はプレイヤーレベルに応じて上がる。
- [物語の公式ヘルプ](https://www.ayarabu.com/html/help/bouken/monogatari/monogatari.html)：クエスト開始時に AP を消費し、敗北・撤退では返却。初級クリアで同話の中級・上級と次話の初級が解放される。
- [編成の公式ヘルプ](https://www.ayarabu.com/html/help/shikigami/formation/formation.html)：1 編成の式神は最大 6 体。各式神に武器と防具を各 1 個装備でき、武器種は式神と一致する必要がある。
- [物語の有志 Wiki](https://ayarabu.wikiru.jp/?%E7%89%A9%E8%AA%9E)：章やボス、任務報酬、攻略情報を掲載。個別コメントや攻略体験はゲーム内部の確定式として扱わない。

マスターの主な対応は `MasterDataType.Unit=1 → unm`、`MainQuestEpisode=21 → maqem`、`MainQuest=22 → maqm`、`Wave=11 → wam`。8.3.0 の `MasterDataType` 宣言・各型のフィールド順とマスターのヘッダー、バージョンを照合し、`server/contracts/master-map.json` に保存した。377 種を対応付け、376 種でバージョンも一致。更新後のマスターが個別取得できた種類はそちらを優先する。

`battle` モジュールは開始時の AP、アクティブ戦闘、失敗時返却、成功時の進行を SQLite 取引として扱う。MainQuestStart、BattleSessionFetch、MainQuestFail に試験的に接続し、SQLite での AP 消費・失敗時返却・重複終了拒否を合成データで検証した。報酬が失われないよう MainQuestSucceed は報酬生成の実装まで拒否する。BattleSessionFetch の一部フィールドと Common ルールは暫定であり、実クライアントの戦闘は未検証。
## 8.1.0 静的解析と 8.3.0 実機のストーリー関連 API

### 根拠と読み方

対象は 8.1.0 クライアントの API endpoint 表、`dump.cs`、既存 ARM64 逆コンパイル。endpoint 表は enum/path と client request method の直接 wrapper 対応を示す。呼び出し順は `MainStep` の状態列とタスク呼び出し元から整理した。これらは静的解析で、実行時通信の記録ではない。client method の型は wire 上の MessagePack 型を必ずしも保証せず、`onCompleted` / `onProgressing` はローカル callback 引数である。

ストーリー本文は EVSC／STRD asset data として扱われる。以下の game API は、主にクエスト状態・既読状態・交流状態の取得や更新を行う。全 API の順番を一律に決める根拠にはしていない。

### クライアントのタスク順

| タスク | 静的に確認した段階順 | 留意点 |
|---|---|---|
| `MainQuestStartTask` | `MainQuestStart` → `UsedPartyUpdate` → `PlayedMainQuestUpdate` → `UserInfoRefreshTask` | `UsedPartyUpdate` / `PlayedMainQuestUpdate` は現在値確認により省略され得る。 |
| `MainQuestReadTask` | `MainQuestRead` → `PlayedMainQuestUpdate` → `UserInfoRefreshTask` | 既読登録後に最終プレイ episode を更新する段階が置かれている。 |
| `ScenarioReadTask` | `ScenarioRead` → `UserInfoRefreshTask` | シナリオ既読報告後にユーザー情報を更新する。 |
| `BondsBloomEntryTask` | `EntryCheck` → 必要時 `BondsBloomEntry` → `UserInfoRefreshTask` | Entry はチェックを通った場合に呼ぶタスク。 |
| `BondsBloomGiftDonateTask` | `BondsBloomGiftDonate` → `UserInfoRefreshTask` | gift donate の独立タスク。 |
| `BondsBloomPerformTask` | `DoneCheck` → `BondsBloomPerform` → `RewardBuyRefreshTask` | perform 後は通常の user-info refresh ではなく reward-buy refresh の段階へ進む。 |

`BondsBloomMainScene` の状態列は gift donate の後に gift deepen の画面遷移・確認段階を置き、その後に perform task の待機段階を置く。ただし、ユーザー操作・条件分岐を含むため「Entry → GiftDonate → Perform」が毎回連続して呼ばれるという意味ではない。

`UserInfoRefreshTask` は `VariousInfoFetchLoop/VariousInfoFetchProc` のループを持つ。この task には `MainQuestProgressFetch`、`BattleSessionFetch`、`ScenarioReadRecordFetch`、`BondsBloomProgressFetch` の各 request handler があるが、実行対象と内側の順序は refresh targets / fetch policy に依存する。ここを固定の全 endpoint 列としては扱わない。

### 実機で確認された交流ストーリー skip 経路

8.3.0 クライアントの今回の実機検証では、交流ストーリーを skip した後、この順に API が呼ばれた。

`ScenarioRead` → `ScenarioReadRecordFetch` → `HaremBrowse` → `HaremBrowseListFetch` → `LimitedTimeHaremPlayProgressFetch`

これは確認された一回の操作経路として記録し、すべての scenario や通常再生に共通する固定順序とは扱わない。先の静的 task 列で `ScenarioRead` 後に `UserInfoRefreshTask` があることと整合する。client 側の `ScenarioRead.skipped` に実際に渡った値は、この報告だけからは特定しない。

### Client request signatures

次表は client wrapper の業務引数。callback 引数は省略し、型名を wire 型へ読み替えない。

| API path | Client の業務引数 |
|---|---|
| `/MainQuestProgressFetch` | `DatabaseFetchPolicy databaseFetchPolicy` |
| `/MainQuestStart` | `MainQuestEpisodeId mainQuestEpisodeId`, `MainQuestDifficulty mainQuestDifficulty`, `PartyUniqueId partyUniqueId` |
| `/UsedPartyUpdate` | `PartyUniqueId partyUniqueId` |
| `/PlayedMainQuestUpdate`, `/MainQuestRead` | `MainQuestEpisodeId mainQuestEpisodeId` |
| `/BattleSessionFetch` | `Nullable<bool> extraFetching`, `DatabaseFetchPolicy databaseFetchPolicy` |
| `/MainQuestSucceed` | `string battleSessionToken`, `byte[] dropBonusBinary` |
| `/MainQuestFail` | `string battleSessionToken` |
| `/ScenarioRead` | `AdventureId adventureId`, `bool skipped`, `int playNumber` |
| `/ScenarioReadRecordFetch` | `DatabaseFetchPolicy databaseFetchPolicy` |
| `/HaremBrowse` | `HaremId haremId`, `int browseNumber` |
| `/HaremBrowseListFetch` | `DatabaseFetchPolicy databaseFetchPolicy` |
| `/LimitedTimeHaremPlayProgressFetch` | `DatabaseFetchPolicy databaseFetchPolicy` |
| `/BondsBloomProgressFetch` | `DatabaseFetchPolicy databaseFetchPolicy` |
| `/BondsBloomEntry`, `/BondsBloomPerform` | `UnitUniqueId unitUniqueId` |
| `/BondsBloomGiftDonate` | `UnitUniqueId unitUniqueId`, `RebornGiftId[] giftIds`, `int[] useAmounts` |

endpoint table の response extractor signatures は `HaremBrowseListFetch` が `HaremBrowseUserData[]`、`LimitedTimeHaremPlayProgressFetch` が `LimitedTimeHaremPlayQuestProgressUserData[]`。これも client 側の型であり wire representation の断定ではない。

### 現行 server との対応

| API | 現行 server の対応 | 差・暫定点 |
|---|---|---|
| `MainQuestProgressFetch` | `home::build` が `quest_progress` から episode/status 行を作る。 | client の fetch policy と完全な response semantics は未検証。 |
| `MainQuestStart` | `Game::dispatch_guest` が episode / difficulty / party を読み、AP を消費して active battle session を作る。 | response は provisional empty map。client の start response との一致未確認。 |
| `UsedPartyUpdate` | client の開始 task では条件付き段階。 | 現行 server に専用 route / update handler が見つからず、最近使用した party の更新は未実装。 |
| `PlayedMainQuestUpdate` | route が `players.last_played_episode` を更新する。 | success response は provisional。 |
| `MainQuestRead` | route は `mainQuestPartKind == 2` を確認し、quest progress status に bitmask 63 を加える。 | bit それぞれの意味と client における進行条件は未確定。 |
| `BattleSessionFetch` | active session の有無と session 情報を返す。 | `extraFetching=true` は extra drops 未実装として拒否。response の一部 field / battle rule は provisional。 |
| `MainQuestFail` | active session を失敗で閉じ、消費 AP を返す。 | response は provisional empty map。 |
| `MainQuestSucceed` | endpoint 名と token / drop-bonus 引数は client table にある。 | 現行 server は報酬生成が未実装のため成功を拒否し、session を成功完了にしない。 |
| `ScenarioRead` | player ごとに `adventureId`, `skipped`, `playNumber`, read time を保存する。 | server は `playNumber` が adventure ごとに単調増加すると仮定する。client static evidence では保証を確認していない。 |
| `ScenarioReadRecordFetch` | player ごとの既読行を contract header / datas 形式で返す。 | response field order は server contract と照合する。 |
| `BondsBloomProgressFetch` | route がある。 | 現状は保存済み contract-shaped rows を返す経路で、progress の domain logic を再現した実装ではない。 |
| `HaremBrowse` | route は `haremId` と `browseNumber` を `record_harem_browse` に渡して記録する。 | `browseNumber` が harem ごとの累積値であることは server 側の仮定で、client static evidence では未確認。 |
| `HaremBrowseListFetch` | player ごとの既読／閲覧行を header / datas 形式で返す。 | header は `haremBrowseUniqueId, ownerUniqueId, haremId, browseCount`。 |
| `LimitedTimeHaremPlayProgressFetch` | client signature は確認済み。 | 現行 `Game::dispatch_guest` に専用 handler を確認できず、未実装。 |
| `BondsBloomEntry`, `BondsBloomGiftDonate`, `BondsBloomPerform` | client task と request signatures は確認できる。 | 現行 server に専用 route / mutation handler が見つからず、交流更新は未実装。 |

### 根拠と限界

API 名・endpoint path・client parameter signature は [8.1.0 API endpoint table](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/spec/api-endpoints.csv) と [endpoint evidence JSON](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/spec/api-endpoints.json) による。task state order は [8.1.0 dump.cs](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/il2cpp/dump.cs) の `MainQuestStartTask.MainStep`、`MainQuestReadTask.MainStep`、`ScenarioReadTask.MainStep`、`BondsBloom*Task.MainStep` および `UserInfoRefreshTask.MainStep` を根拠にした。関連 call sites は [ARM64 decomp 050100](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/decompiled/il2cpp-arm64-050100.c) と [ARM64 decomp 045100](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/decompiled/il2cpp-arm64-045100.c) にある。

API endpoint JSON 自体の制限として、静的 endpoint table は runtime host / HTTP method / headers / serialization を確定せず、parameter signatures は wire fields を保証しない。task state enum はコード上の順序を示すが、各枝が毎回実行されることや実際の network completion 順を保証しない。上記の実機観測は対象の操作一回に限る。
