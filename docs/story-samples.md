# 8.3 EVSC／STRD サンプルと system opcode 0–29

## 結果と範囲

初期サンプル 1 組に、manifest から均等に分散して選んだ新規 23 組を加え、計 24 組（EVSC 24 件、対応する STRD 24 件）を検証した。新規 bundle 46 件はすべて CDN の full GET が HTTP 200。全件が 8 MiB 以下で、最大は 24,814 bytes。各ファイルのサイズ照会は 1-byte Range GET で行い、HTTP 206 と Content-Range の全長を確認した。

system opcode 0–29 は 24 件の EVSC raw TextAsset から独立に数え直した。集計は opcode の出現数で、opcode の実行意味は示さない。今回の解析には Pi の解析レポートや結論を用いていない。

対象 Manifest は [LDPlayer 8.3.0 の通信で取得](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/spec/runtime-8.3.0.md) したもの。Bundle の Unity エンジン版文字列は 6000.0.56f1 であり、ゲーム版番号ではない。

## 初期サンプルの入力と同一性

読み取り元は `C:\Users\yutai\ayakasiranburu re\temp\observed-assets`。manifest とサンプルは変更していない。

| 対象 | サイズ | SHA-256 | 照合 |
|---|---:|---|---|
| `manifest.bundle` | 5,010,321 bytes | `bb39ce4f0fe18b4c8e2516469dcf0ae17a652023c5debe5d50b659838c2df90a` | UnityPy で AssetBundleManifest を読み、名前の件数とサンプル掲載を確認 |
| `sample-evsc.bundle` の TextAsset | 1,780 bytes | `efb5f3723275ec9b4980f905c1edc121617369a5239bcff8e26bccbec554646c` | `.bin` と全バイト一致。AssetBundle 内名 `eventdata0000001.evsc` |
| `sample-strd.bundle` の TextAsset | 50 bytes | `0b6d0806a5f19ded9bb582f310fc852c12e137800c0a9d435f76df9c975391c8` | `.bin` と全バイト一致。AssetBundle 内名 `adv_str_0000001.strd` |

manifest の対応名はそれぞれ `adventure/eventdata/eventdata0000001.evsc.assetbundle` と `adventure/adv_str_data/adv_str_0000001.strd.assetbundle`。この初期サンプルに加え、後述の 23 組を Manifest から選んで取得した。全 Bundle の一括取得は行っていない。

## 初期 EVSC の観測

先頭マーカーは ASCII `EVSC4.00`。ファイル先頭 44 bytes をヘッダー候補として読むと、offset `0x08` の little-endian 値は 44。続く 32-bit 値は offset 順に `120, 1004, 776, 1780, 0, 1780, 0, 2048`。このサンプルだけでは各値のフィールド名・意味までは確定しないため、値をヘッダー構造の定義として扱わない。マーカーや数値を本文文字列として数えていない。

`evsc-inspection.txt` の命令一覧は 120 行で、内訳は 29 命令行と 91 operand/value 行。user opcode の出現数は次のとおり。これはこの 1 サンプルに含まれる出現数で、全形式の網羅数ではない。

| 生 opcode（30以上） | 出現数 |
|---:|---:|
| 31 | 5 |
| 32 | 5 |
| 35 | 1 |
| 36 | 5 |
| 38 | 1 |
| 40 | 5 |
| 41 | 1 |
| 57 | 3 |
| 63 | 2 |

命令記録の最後は `instruction 21 (system) args=0`。記録は 21 が末尾に現れることを示すだけで、終了・return などの実行意味は確定しない。

## 初期サンプルの system opcode 0–29

次の表は定義表ではなく、確認範囲を漏れなく示すための観測台帳。サンプルの命令一覧で system と分類されたのは 21 の 1 件だけである。未観測の番号に名前や動作を割り当てていない。

| opcode | 観測結果 |
|---:|---|
| 0 | このサンプルでは未観測。意味未確定 |
| 1 | このサンプルでは未観測。意味未確定 |
| 2 | このサンプルでは未観測。意味未確定 |
| 3 | このサンプルでは未観測。意味未確定 |
| 4 | このサンプルでは未観測。意味未確定 |
| 5 | このサンプルでは未観測。意味未確定 |
| 6 | このサンプルでは未観測。意味未確定 |
| 7 | このサンプルでは未観測。意味未確定 |
| 8 | このサンプルでは未観測。意味未確定 |
| 9 | このサンプルでは未観測。意味未確定 |
| 10 | このサンプルでは未観測。意味未確定 |
| 11 | このサンプルでは未観測。意味未確定 |
| 12 | このサンプルでは未観測。意味未確定 |
| 13 | このサンプルでは未観測。意味未確定 |
| 14 | このサンプルでは未観測。意味未確定 |
| 15 | このサンプルでは未観測。意味未確定 |
| 16 | このサンプルでは未観測。意味未確定 |
| 17 | このサンプルでは未観測。意味未確定 |
| 18 | このサンプルでは未観測。意味未確定 |
| 19 | このサンプルでは未観測。意味未確定 |
| 20 | このサンプルでは未観測。意味未確定 |
| 21 | 1 件観測。末尾、引数 0 件。実行意味未確定 |
| 22 | このサンプルでは未観測。意味未確定 |
| 23 | このサンプルでは未観測。意味未確定 |
| 24 | このサンプルでは未観測。意味未確定 |
| 25 | このサンプルでは未観測。意味未確定 |
| 26 | このサンプルでは未観測。意味未確定 |
| 27 | このサンプルでは未観測。意味未確定 |
| 28 | このサンプルでは未観測。意味未確定 |
| 29 | このサンプルでは未観測。意味未確定 |

初期サンプル単体では opcode 21 の出現のみ確認できた。追加 23 sample を含む合計出現数は「追加サンプル取得と集計」に記載した。opcode の実行意味は今回の頻度集計では特定しておらず、Pi の解析結論から意味を補っていない。

## STRD と EVSC の文字列の違い

24 組の STRD はいずれも STRL 形式で、1 件の UTF-8 文字列を持つ。EVSC 側は命令列と別に文字列領域を持ち、24 ファイル合計 5,036 個の非空 NUL 区切りセグメントを確認した。NFC 正規化後、STRD の 24 文字列はいずれも同一ペアまたは全 EVSC セグメントと完全一致せず、STRD 全文が EVSC セグメントに含まれる例もなかった。空白やマークアップの変換、部分文の意味的な対応は検証していないため、この結果だけで双方の用途の違いを断定しない。

## 初期 STRD の観測と文字列境界

ファイル先頭の magic は ASCII `STRL1.00`。その後の値は little-endian で、offset `0x08` に件数 1、`0x0C` に 0、`0x10` にデータ開始 offset 20 がある。`0x0C` の 0 の意味は未確定。offset 20 から終端までの 30 bytes は、UTF-8 の文字列 `スキップでないからOK`（29 bytes）と NUL 終端 1 byte。ヘッダーの magic と数値を文字列件数に含めていない。

## REA と検証範囲

REA で UnityFS と raw EVSC を開く経路は unsupported binary format となり、.bundle は JSON Evidence bundle ではないため Evidence importer も invalid-json で拒否した。これらの結果を REA Evidence として扱っていない。UnityPy で AssetBundle の TextAsset をメモリ上で読み、内名・magic・長さ・SHA-256 を検証した。

temp/fetch_story_pair.py は既存 observed-assets のサンプル bundle を上書きする出力先を持つため、そのまま一括実行していない。ファイル名ハッシュ式は同スクリプトと analysis/CDN-NAMING.md に照合し、検証済みの bounded GET を逐次実行した。取得 bundle と検証 report は repo 外の C:\Users\yutai\Documents\Codex\2026-11-14\l2ccp-cdn\work\story-opcodes-20261115 に保存した。

## 追加サンプル取得と集計（2026-11-15）

### 選定・取得・検証

manifest の 2,542 件の EVSC 名から、event ID 順の均等分散候補を使い、取得済み ID 1 を除く 23 件を追加した。各 ID の adventure/eventdata/eventdataNNNNNNN.evsc.assetbundle と adventure/adv_str_data/adv_str_NNNNNNN.strd.assetbundle が同じ manifest にあることを確認した。新規 ID の範囲は 3,402–2,500,105。

CDN base は前段の実通信で観測した https://game.ayarabu.com/AssetBundles/DmmAndroid/。各 logical path の hashed basename は fetch_story_pair.py／CDN-NAMING.md の式（SHA-256 を計 14 回、後続回は各 byte と 0x2c の XOR 後に hash）で計算した。既知 example.assetbundle の計算例と一致し、既知 EVSC の Range GET も 206、全長 2,032 bytes となった。

23 組の各 EVSC／STRD に 1-byte Range GET を 1 回ずつ送り（計 46 件、すべて 206）、サイズを確定してから full GET を逐次実行した（timeout: Range 20 秒、full GET 45 秒、並列数 1）。full GET 46 件はすべて 200。各 Content-Length と受信 bytes が一致し、8 MiB を超える bundle はない。全 TextAsset の内名と magic (EVSC4.00／STRL1.00) を確認し、bundle と TextAsset の SHA-256 を保存した。既存 ID 1 の 2 bundle は再取得せず、前段で確認した HTTP 200 とローカル内容を別枠で照合した。

### EVSC record の読み方と opcode の数え方

EVSC は 44-byte header の後を 8-byte record 単位で読み、header の record count と code end が code_end = 44 + record_count × 8 を満たすことを各 sample で確認した。record type 0 は引数待ちがない場合に opcode／引数数として読み、宣言された引数数ぶん次の record を operand として消費した（operand 自体の type が 0 の場合もある）。引数待ちがない型付き record は opcode とみなしていない。既存 ID 1 は 120 records、29 instruction records、code end 1,004 bytes として境界検証を通過した。

system opcode 0–29 の値は命令 record の opcode 数値だけを集計した。文字列領域、ヘッダー値、standalone value record は opcode として数えていない。これはデータ上の出現数で、実行意味や Pi の結論を補っていない。

### EVSC／STRL string area 比較

EVSC の stringOffset/stringSize は little-endian u32 の offset 0x10/0x14。24 件すべてで stringOffset は code end と一致し、stringOffset + stringSize と offset 0x18 の total size は TextAsset 長と一致した。string area は全件 strict UTF-8 として読めた。NUL 区切り後の空 segment は padding として数えず、非空 segment を比較単位にした。

STRL は count が offset 0x08、reserved field が 0x0C、tableOffset が 0x10。全 24 件で reserved=0、tableOffset=20、header count=1、tableOffset 以降は UTF-8 一件と NUL 終端だった。STRL の文字列長は NUL を除き 29–301 bytes。EVSC の string area は 776–22696 bytes、非空 segment は各 10–405 件。

NFC 正規化だけを適用した完全一致比較では、EVSC に合計 5036 segment、全 sample 横断で 3030 unique strings。sample 内の重複 excess は 1938 件、sample 間の追加重複 excess は 68 件。STRL は 24 件すべて互いに異なり、重複 0 件。対応ペア内の完全一致は 0/24、STRL 一件がいずれかの EVSC string segment に完全一致または全文 substring として現れる例も 0 件だった。空白・markup・case の変換や意味上の類似判定はしていない。

#### 文字列境界と件数

| event ID | EVSC area bytes | EVSC segments / unique / duplicate excess | STRL count / offset / text bytes | pair exact matches |
|---:|---:|---:|---:|---:|
| 1 | 776 | 10 / 6 / 4 | 1 / 20 / 29 | 0 |
| 3402 | 13648 | 157 / 105 / 52 | 1 / 20 / 228 | 0 |
| 10902 | 12412 | 210 / 130 / 80 | 1 / 20 / 285 | 0 |
| 14701 | 11704 | 160 / 110 / 50 | 1 / 20 / 291 | 0 |
| 18401 | 13180 | 216 / 128 / 88 | 1 / 20 / 286 | 0 |
| 29402 | 12812 | 216 / 139 / 77 | 1 / 20 / 286 | 0 |
| 33102 | 16068 | 216 / 139 / 77 | 1 / 20 / 298 | 0 |
| 36801 | 16308 | 282 / 155 / 127 | 1 / 20 / 280 | 0 |
| 40501 | 18660 | 294 / 169 / 125 | 1 / 20 / 243 | 0 |
| 51502 | 14980 | 249 / 142 / 107 | 1 / 20 / 247 | 0 |
| 55202 | 12976 | 166 / 116 / 50 | 1 / 20 / 274 | 0 |
| 58901 | 7736 | 150 / 103 / 47 | 1 / 20 / 271 | 0 |
| 1001203 | 20432 | 390 / 231 / 159 | 1 / 20 / 274 | 0 |
| 1001907 | 18244 | 279 / 158 / 121 | 1 / 20 / 268 | 0 |
| 1100307 | 19956 | 336 / 200 / 136 | 1 / 20 / 262 | 0 |
| 2002302 | 14528 | 260 / 146 / 114 | 1 / 20 / 301 | 0 |
| 2004603 | 22696 | 405 / 237 / 168 | 1 / 20 / 289 | 0 |
| 2007000 | 10344 | 188 / 109 / 79 | 1 / 20 / 286 | 0 |
| 2500105 | 5588 | 91 / 56 / 35 | 1 / 20 / 250 | 0 |
| 22003 | 14448 | 148 / 102 / 46 | 1 / 20 / 301 | 0 |
| 25703 | 14932 | 156 / 109 / 47 | 1 / 20 / 256 | 0 |
| 44103 | 16904 | 169 / 118 / 51 | 1 / 20 / 277 | 0 |
| 47803 | 12556 | 150 / 106 / 44 | 1 / 20 / 271 | 0 |
| 1000110 | 5656 | 138 / 84 / 54 | 1 / 20 / 198 | 0 |

### 24 sample の system opcode 0–29 合計

| opcode | 出現数 |
|---:|---:|
| 0 | 0 |
| 1 | 0 |
| 2 | 0 |
| 3 | 0 |
| 4 | 0 |
| 5 | 0 |
| 6 | 0 |
| 7 | 0 |
| 8 | 0 |
| 9 | 0 |
| 10 | 0 |
| 11 | 0 |
| 12 | 0 |
| 13 | 1 |
| 14 | 0 |
| 15 | 0 |
| 16 | 0 |
| 17 | 0 |
| 18 | 0 |
| 19 | 0 |
| 20 | 11 |
| 21 | 24 |
| 22 | 6 |
| 23 | 1 |
| 24 | 3 |
| 25 | 0 |
| 26 | 0 |
| 27 | 0 |
| 28 | 0 |
| 29 | 0 |

合計 46 命令。出現したのは opcode 13、20、21、22、23、24。その他の 0–29 はこの 24 sample では 0 件。

8.1.0 の [クライアント enum とディスパッチ解析](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/spec/story-vm.md) と対応付けると、13=MOV、20=GOTO、21=END、22=IF、23=PUSHSTACK、24=POPSTACK。従って 30 以上だけの再生機には、少なくとも代入・分岐・スタック・終了を扱う処理が必要。IF の条件ゼロ時ジャンプと END の終了フラグは既存の静的解析で確認されているが、全命令の実行状態はこの頻度集計だけでは確定しない。

### 8.1.0 ARM64 逆コンパイルで確認した system 命令

以下は 8.1.0 クライアントの型定義と既存 ARM64 逆コンパイルによる静的確認であり、実行時観測ではない。24 サンプルでの opcode 出現数と、クライアント側の命令意味は別の根拠として扱う。

| opcode／型 | 逆コンパイルで確認できた処理 | 解釈 |
|---|---|---|
| 13 `MOV` | RVA `0x1cf594c`。arg0 を変数参照として取得し、arg1 を F64 で読み、arg0 が変数ならその `EVSCLocalVariable` に `setData` し、同じ変数参照を評価結果に設定する。 | arg0 の変数スロットへ arg1 の数値を代入する。代入値は double として保持される。 |
| 20 `GOTO` | RVA `0x1cf5d10`。arg0 を S64 で読み、`jumpEVSCCommand(uint)` を呼ぶ。ジャンプ関数 RVA は `0x1cf4bc4`。 | arg0 はコマンド領域先頭からの相対 byte offset。8-byte 境界とコマンド末尾までの範囲を検査する。クライアントは不正な位置を次位置 0 にする。 |
| 23 `PUSHSTACK` | RVA `0x1cf5da0`。arg0 を F64 で読み、`EVSCLocalVariableStack.push(double)`（RVA `0x1cf7ca0`）へ渡す。 | 数値をローカル変数スタック末尾へ追加する。スタック値は `EVSCLocalVariable` として保持される。 |
| 24 `POPSTACK` | RVA `0x1cf5dd4`。arg0 を S64 で読み、`EVSCLocalVariableStack.pop(uint)`（RVA `0x1cf7dd8`）へ渡す。 | 指定個数をスタック末尾から除去する。引数から uint への変換と、範囲外個数の実行時経路はこの静的資料だけでは完全に確定しない。 |
| operand type 4 `STACK_VARIABLE` | `EVSCCommandType.STACK_VARIABLE=4`、`EVSCCommandParamStackVariable.variableOffset:int`。命令 RVA `0x1cf4e7c` は offset を `isLocalVariableEnabled` / `getLocalVariable` に渡す（RVA `0x1cf7e50` / `0x1cf7eb4`）。 | offset はスタック要素位置の相対値。範囲確認は要素数に offset を加え、`-1` は末尾要素を指す。数値アクセサーでは変数の `Value` を読み、S64 は double から整数へ変換する。 |

型定義と命令本体は [8.1.0 dump.cs](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/il2cpp/dump.cs) および [既存 ARM64 逆コンパイル](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/decompiled/il2cpp-arm64-000100.c) にある。関連する型・アクセサーは `EVSCCommandType`、`EVSCCommandParamStackVariable`、`EventScriptCtrl.getInstructionArgumentAtVariable`、`getInstructionArgumentAtNumberS64/F64`、`EVSCLocalVariableStack`。

#### 現在の VM 実装範囲と差

`server/src/vm.rs` は上記4命令について、整数・浮動小数点・直接の `STACK_VARIABLE` operand を実行する。文字列、命令を含む入れ子 operand、未対応 opcode、対応外の引数形は `Unsupported` とする。入れ子命令は引数境界を読み飛ばせるが、深さは64まで。実行ステップ数には呼び出し側が指定する上限を設ける。

安全側の差として、VM は無効な変数参照、POPSTACK の underflow、不正ジャンプをエラーにする。クライアントの無効ジャンプは次位置 0 に戻り、無効な stack-variable operand の例外・既定値経路もこの再構成では再現しない。また、VM はジャンプ先を解析済みの命令開始位置またはコマンド末尾に限定する一方、クライアントの共通ジャンプ関数で確認できる検査は8-byte境界とコマンド範囲までである。

`requestStackSize` はローカル変数リストの初期容量計算に使われるが、容量超過時も push はリストへ追加する。従って固定スタック上限とは確認できない。現在の VM にも step 上限とは別のスタック要素数上限はない。文字列評価、入れ子演算の実行、全 opcode の完全な再現は未対応。これらの根拠から ch1/2 との対応付けは行わない。

### sample ごとの検証結果（文字列比較を含む）

| event ID | 取得元 | EVSC bundle bytes / SHA-256 | EVSC string area (bytes / segments / unique / dup) | STRD bundle bytes / SHA-256 | STRL count / offset / text bytes | exact matches | system opcode 0–29 |
|---:|---|---|---|---|---|---:|---|
| 1 | 前段で取得（HTTP 200） | 2032 / 2aa4a93564eb0d54958fdbcb6f1087f7fd19e63dc0a5ee8132dcb3829acd7272 | 776 / 10 / 6 / 4 | 1256 / d1db45886666f81fa863536bba051c7e8bfb2f9733df1563a14a5d1769b4e4e8 | 1 / 20 / 29 | 0 | 21:1 |
| 3402 | 今回取得（HTTP 200） | 11184 / 8d30b0027452d83f2c863b3830f19cb689e891a09fdbf9aef0432fb0dcb7085e | 13648 / 157 / 105 / 52 | 1444 / dfa54a0108668e187febbf5ec07441f5cc4445f63f61cde987f1e1411ebca764 | 1 / 20 / 228 | 0 | 21:1 |
| 10902 | 今回取得（HTTP 200） | 11075 / b24a97f86ba8cd4dadc79ada6479ffd5fc3eadb1aa736b42b5d9863139c94143 | 12412 / 210 / 130 / 80 | 1511 / 59d4d0d0b1152cd5896dc8ade2a21c6c7f759445a0ade949e57e1d60dea65a80 | 1 / 20 / 285 | 0 | 21:1 |
| 14701 | 今回取得（HTTP 200） | 10168 / ccf74e4ea27b42fc8fa3a36aed44d4937a7c12ddcba263c318a0d12ec98eea4a | 11704 / 160 / 110 / 50 | 1511 / ab4ccdb7fe1c7200194372c8804b224d863ee4398e9b4f4eb6853e24f901fd76 | 1 / 20 / 291 | 0 | 21:1 |
| 18401 | 今回取得（HTTP 200） | 12484 / 439a7185236518b2c42732da310aeeea52456d6cd458349343fa3be86ecbb8a8 | 13180 / 216 / 128 / 88 | 1483 / 66c983e5125c2076d45438fe762653d442a5cc53209d2bb68fb3e6b3c79a9a6b | 1 / 20 / 286 | 0 | 21:1 |
| 22003 | 今回取得（HTTP 200） | 10767 / 95a404e69e1b899f5c378fe44584cd38ac1affb74326af7d4988e50fc1dac9f8 | 14448 / 148 / 102 / 46 | 1487 / 4e3bbe1d54b8eed5a46620e3896ea81c6079d66fe1ac10b0dfb5006d8810ba25 | 1 / 20 / 301 | 0 | 20:2, 21:1, 22:1 |
| 25703 | 今回取得（HTTP 200） | 11317 / f19777c5e9fa62ba8db2721e5a3dbdefabf90ee74ce43d807d6153e5ac38ba3b | 14932 / 156 / 109 / 47 | 1458 / 263818451bf40d6dbce4c654c3c616cde46a98384b7b2a7d57ba5a7b1710ecc0 | 1 / 20 / 256 | 0 | 20:2, 21:1, 22:1 |
| 29402 | 今回取得（HTTP 200） | 14224 / b396ab7597f3e2ebbcd7822bd7c67b7d4b8c2883c9fe6799d626c9ca24b14c55 | 12812 / 216 / 139 / 77 | 1487 / 495a0c5c50acbb8fbc15e6aee3fd80ca561c767aeae3c449930a8bc63557aae4 | 1 / 20 / 286 | 0 | 21:1 |
| 33102 | 今回取得（HTTP 200） | 14535 / 5321041e1cfc71be33e97a866f35e950965b4130a2c6c5c846d3ad90761e874f | 16068 / 216 / 139 / 77 | 1523 / f766e2b403ea8359d5cb500f4ac9ca0b23e92037a20c1bd8b8458f01623d5b92 | 1 / 20 / 298 | 0 | 21:1 |
| 36801 | 今回取得（HTTP 200） | 14580 / 0209ccdbac7b5c4ba8bd76cf6f10e7e1dcbba7984dd4320464a50cb5fd47b5f4 | 16308 / 282 / 155 / 127 | 1508 / 4f1412d1c09aedaeabce2d2897488be263d51e8b44c75794707f3cb17b14663a | 1 / 20 / 280 | 0 | 21:1 |
| 40501 | 今回取得（HTTP 200） | 15536 / 93813b870fa4acba5914c7c67f4d0fe2ae02b649d36bb75499df12fa5c9ad3fa | 18660 / 294 / 169 / 125 | 1472 / 9fb939ca87196b0f773a7cab3503d10baa942021915491fb78d7b88c5bcb4076 | 1 / 20 / 243 | 0 | 21:1 |
| 44103 | 今回取得（HTTP 200） | 11388 / d8514095f08816325725606bcb3994827cde30a427930072c9e9437d0dcbc18e | 16904 / 169 / 118 / 51 | 1481 / 97715d622f34c408dcc0f0ddde726969eb63ea426aed81022b618f0570b3720c | 1 / 20 / 277 | 0 | 20:2, 21:1, 22:1 |
| 47803 | 今回取得（HTTP 200） | 9958 / b14ff251c34a07a98277ed6d5391deede1370bd00f8c43505f0126a73d3982ed | 12556 / 150 / 106 / 44 | 1472 / 37f7c513b0a29fc8e7713f48635d3e9747d3eb6390517637e3240d3def0d90e8 | 1 / 20 / 271 | 0 | 20:2, 21:1, 22:1 |
| 51502 | 今回取得（HTTP 200） | 13593 / 2abe549f2afc60f65641d4143113c55ff59b436f9403673e4825d379f58e342c | 14980 / 249 / 142 / 107 | 1468 / b00211968bc1ce2f4405f53ba79bc800397ec2f12d15fc186b621e8428cf6a9a | 1 / 20 / 247 | 0 | 21:1 |
| 55202 | 今回取得（HTTP 200） | 13216 / 106fe0169ee421e14dd06efc53dfe331c315886e1994e194299ea01be3f904b2 | 12976 / 166 / 116 / 50 | 1497 / d5812d39a7fd8afa42cf68d56e959fbce19b4b542a0ae39669064314b20f7476 | 1 / 20 / 274 | 0 | 21:1 |
| 58901 | 今回取得（HTTP 200） | 8873 / d2400128a8119f4a32812a871f181619dcf1cf653d6c16f62fe2d8fb8542b118 | 7736 / 150 / 103 / 47 | 1483 / 77a64de1e90089bfc274adf69ab7aac4a4222a94c2cf79ffce8c3a4e84efd0b4 | 1 / 20 / 271 | 0 | 21:1 |
| 1000110 | 今回取得（HTTP 200） | 6828 / 4e04d16ee0e391419a3544e406e6f3799f19f6a34972685f2878c80540372ea0 | 5656 / 138 / 84 / 54 | 1421 / 12424f6da869d117fd2c4aaa9976b970003ed1e5d6ed50f67ef6a3c5f1467a9e | 1 / 20 / 198 | 0 | 13:1, 20:3, 21:1, 22:2, 23:1, 24:3 |
| 1001203 | 今回取得（HTTP 200） | 16576 / cc68f4ba104fe8689f14c617940feaa5a901f1466808cd53fa91301a892d1adc | 20432 / 390 / 231 / 159 | 1498 / 3b882a1d891db7f5836991745c1ab91fa044f85f462ac5e41b4ed165612330fd | 1 / 20 / 274 | 0 | 21:1 |
| 1001907 | 今回取得（HTTP 200） | 16177 / 9519bb7b4961a5952478dc65897fe0e71154b22f23826353f20b0403e0d9410c | 18244 / 279 / 158 / 121 | 1463 / 054c8bef7bfd25d93d00d7e24cda3eb656a4856a840fbd9313e7e96ae673657c | 1 / 20 / 268 | 0 | 21:1 |
| 1100307 | 今回取得（HTTP 200） | 24814 / dd4d6c93f096fc250087a44832b18594504f0977fce77a19a21285b9fe6adea4 | 19956 / 336 / 200 / 136 | 1465 / 196b4bbaae6d7ec8d72b0e61bf8048de9fdc546791563a2775b9e6c3bb7a4713 | 1 / 20 / 262 | 0 | 21:1 |
| 2002302 | 今回取得（HTTP 200） | 12492 / f8d64bc18025221e1e83a39b5ae9decd144c5285358ed126cf981c9776d7ab99 | 14528 / 260 / 146 / 114 | 1504 / 4750543dea6994de267121e1f1967e4ff01c78f94c8911a6f2dc6c9f44a77ebd | 1 / 20 / 301 | 0 | 21:1 |
| 2004603 | 今回取得（HTTP 200） | 24081 / ea4f09e91f6c3c98c01c5ca11f1a2fde2cf1796d390ee0644035b246b5c84fcd | 22696 / 405 / 237 / 168 | 1502 / 5a859781a24d482c8b22675f40717e080e40e7480b3e19220b0646ca3b2a806f | 1 / 20 / 289 | 0 | 21:1 |
| 2007000 | 今回取得（HTTP 200） | 11081 / 3da807fa9bf3f2e4ec6128814d394a11d817bf932f0d5f20ec10b81f6f1dc073 | 10344 / 188 / 109 / 79 | 1506 / 474df679f1eb69fc521f4c9f6c9161d62887b7f5ac28306af151b7a6ecbf21d6 | 1 / 20 / 286 | 0 | 21:1 |
| 2500105 | 今回取得（HTTP 200） | 8481 / 31d31e1cc75ff737dd44e304027add68b33dbcff186311a523ef290871bc8f62 | 5588 / 91 / 56 / 35 | 1472 / e2f9c24fa4863caacc3552d68d7f671c2850c096e95fea9692b91e4e7d7e2f03 | 1 / 20 / 250 | 0 | 21:1 |
新規 23 組の EVSC bundle は 6,828–24,814 bytes、STRD bundle は 1,421–1,523 bytes。文字列比較の機械可読な件数は work/story-opcodes-20261115/string-comparison.json。全件検証値（TextAsset 名・payload SHA-256・HTTP/range status・サイズ・opcode counts）は C:\Users\yutai\Documents\Codex\2026-11-14\l2ccp-cdn\work\story-opcodes-20261115\report-final.json、bundle bytes は同ディレクトリの downloads にある。repo 内の既存 temp evidence は変更していない。

候補外の debug 用 path を 1 回誤記して 404 になったが、manifest sample ではなく body を読まず保存もしていないため、取得・集計件数には含めていない。
