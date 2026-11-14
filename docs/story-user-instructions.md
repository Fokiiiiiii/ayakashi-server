# アドベンチャー EVSC ユーザー命令

対象は `App.AdvEventScriptCtrl` の指定命令だけ。値の解釈は、EVSC 生 opcode を 30（10進）引いて `AdvUserInstructionNo` の配列添字にする規則に従う。生 opcode と内部 enum の値は異なる。

## opcode とハンドラー

| 生 opcode | 正規化後 | `AdvUserInstructionNo` | `App.AdvEventScriptCtrl` ハンドラー |
|---:|---:|---|---|
| `0x2A` (42) | 12 | `CHARA_SLIDE` | `FuncList_procCommand_UserInstructionCharaSlide` |
| `0x42` (66) | 36 | `CHARA_MASK` | `FuncList_procCommand_UserInstructionSetAlphaMask` |
| `0x40` (64) | 34 | `CHARA_EFFECT_ANIMATION` | `FuncList_procCommand_UserInstructionEffectAnimationPlay` |
| `0x3D` (61) | 31 | `COLOR_IN_H` | `FuncList_procCommand_UserInstructionColorInH` |
| `0x3E` (62) | 32 | `COLOR_OUT_H` | `FuncList_procCommand_UserInstructionColorOutH` |
| `0x50` (derived) | 50 | `SET_COLOR_FILTER` | `FuncList_procCommand_UserInstructionSetColorFilter` |
| `0x31` (derived) | 19 | `CAMERA_ZOOM` | `FuncList_procCommand_UserInstructionCameraZoom` |

最後の2つの生 opcode は、同じ `raw - 30` 規則を適用した導出値。指定された2A/42/40/3D/3Eは、正規化後の enum 値と名前が一致する。`procCommandUserInstruction` は正規化済み `userInstNo` を `PROC_COMMAND_USER_INSTRUCTION_FUNC_LIST` の添字に使う。

## 数値アクセサーと時間単位

`EventScriptCtrl` は命令引数を `getInstructionArgumentAtNumberS64`（`long`）または `getInstructionArgumentAtNumberF64`（`double`）で読む。EVSC の値表現には `int` と `float` があり、文字列とスタック変数の表現もある。以下の型欄は、ハンドラーが呼ぶ数値アクセサーと、対応する型付きメソッドのシグネチャを合わせたもの。整数アクセサー値が呼び出し側で `uint` や enum に変換される場合がある。

duration として使われる値の単位はフレーム数。該当 API の引数名は `frame` / `completionFrame`、更新 API は `elapsedFrameCount` を受け、ズーム制御も frame/count を保持して進行する。実時間への換算（fps）はここで調べた静的資料から確定できない。

## 個別ハンドラー

`argN` は 0 始まり。制御用の余分な数値引数は、呼び出し処理の完了待ち分岐に使われる。ハンドラー本文が分岐で使うことは確認できるが、全命令でその引数のスクリプト側の正式な名前までは復元できない。

| 生 opcode / 命令 | 引数読み取りと対応 | 参照先・確認できた処理 |
|---|---|---|
| `0x2A CHARA_SLIDE` | `arg0..4`: S64。0–3 は `characterSlide(uint talkCharaId, uint width, uint frame, uint frequency)` の4値に対応。arg4 は完了待ち分岐で参照される制御値。 | スライド処理を開始し、キャラクターIDを使って終了状態を調べる。width/frequency の表示単位までは不明。 |
| `0x42 CHARA_MASK` | arg0 S64 → `talkCharaId:uint`; arg1 S64 → `maskDirectionType:uint`; arg2 F64 → `fillAmount:float`; arg3 S64 → `frame:uint`; arg4 S64 は完了待ち分岐の制御値。 | `AdvCommandExecution.setAlphaMask(uint,uint,float,uint)`。`AdvStageScreen.SetAlphaMaskParam` も `MaskDirectionType`, `FillAmount`, `Frame`, `Step` を保持。 |
| `0x40 CHARA_EFFECT_ANIMATION` | arg0–2 S64。最初の2値が `setEffectAnimation(uint dispPos, uint cutinEffectId)` に対応し、arg2 は完了判定経路で参照される。 | 指定 display position と cut-in effect ID で効果アニメーションを開始し、`isEndEffectAnimation()` に相当する完了経路を持つ。arg2 のデータ定義名は未確定。 |
| `0x3D COLOR_IN_H` | arg0 S64 → `frame:uint`; arg1 S64 → `colorNo:uint`; arg2 S64 は完了待ち分岐の制御値。 | `startFadeInColorH(frame,colorNo)` を呼び、`isEndColorInH()` に相当する終了確認を行う。 |
| `0x3E COLOR_OUT_H` | arg0 S64 → `frame:uint`; arg1 S64 → `colorNo:uint`; arg2 S64 は完了待ち分岐の制御値。 | `startFadeOutColorH(frame,colorNo)` を呼び、`isEndColorOutH()` に相当する終了確認を行う。 |
| `SET_COLOR_FILTER` (正規化50) | arg0 S64、arg1 S64、arg2 F64、arg3 S64、arg4 S64。arg2 は `/100` して float 値にする。arg1=0 の経路は `setColorFilter`、arg1=1 の経路は `setColorFilterBg` を呼ぶ。arg0 は 0/8/9 などで内部 selector を変える。逆コンパイルでは arg1=1 と arg0=0 の組み合わせが内部 selector 2、arg0=8 が selector 3、arg0=9 が selector 4 に分岐し、8/9 の経路では blend 値を 1.0 にする。arg4 は完了待ち分岐で参照される。`ImageFilterKind` は None=0, ColorMul=1, ColorAdd=2, Monochrome=3, MonochromeOverlayColor=4, OverlayColor=5。arg0 の 8/9 selector は enum 値と直接一致しない。 | 下位 API の型付きシグネチャは `setColorFilter(uint completionFrame, ImageFilterKind, float blendRate, Color)` と `setColorFilterBg(uint completionFrame, uint transitionId, ImageFilterKind, float blendRate, Color)`。現存の逆コンパイルでは raw arg0/3 とこれら全パラメーターの正確な位置対応は確定できない。arg0 の selector 0/8/9 を `ImageFilterKind` と同一視しないこと。 |
| `CAMERA_ZOOM` (正規化19) | arg0–2 F64 → `posX:float`, `posY:float`, `scale:float`; arg3 S64 → `frame:uint`; arg4 S64 は完了待ち分岐の制御値。 | `setZoom(float posX, float posY, float scale, uint frame)` を呼ぶ。ズーム制御には zoom/reset の frame と frame count があり、`progressZoom(elapsedFrameCount)` で進行する。 |

## 根拠の場所とアドレス

アドレスは `dump.cs` の `RVA` / `Offset` 欄と、既存 ARM64 逆コンパイルの RVA コメント。下表の `FuncList` は委譲ラッパー、`procCommand...` は処理本体。

| 命令 | `dump.cs` `FuncList` RVA / Offset | ARM64 処理本体 RVA | 主な型付き参照先 RVA |
|---|---|---|---|
| slide | `0x27B37E8 / 0x27AF7E8` | `0x27AD96C` | `characterSlide 0x27A9258` |
| mask | `0x27B39D4 / 0x27AF9D4` | `0x27B079C` | `setAlphaMask 0x27A9B58` |
| effect animation | `0x27B39A8 / 0x27AF9A8` | `0x27B044C` | `setEffectAnimation 0x27A9A8C` |
| color in | `0x27B3978 / 0x27AF978` | `0x27AFDCC` | `startFadeInColorH 0x27A99FC` |
| color out | `0x27B3988 / 0x27AF988` | `0x27B001C` | `startFadeOutColorH 0x27A9A2C` |
| color filter | `0x27B3AB8 / 0x27AFAB8` | `0x27B22C8` | `setColorFilter 0x27A9D7C`; `setColorFilterBg 0x27A9DC4` |
| camera zoom | `0x27B3858 / 0x27AF858` | `0x27AEAEC` | `setZoom 0x27A9420` |

### ソース一覧

- [8.1.0 dump.cs](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/il2cpp/dump.cs): `AdvUserInstructionNo`, `App.AdvEventScriptCtrl`, `GameFrame.EventScriptCtrl` の数値アクセサー、`EVSCCommandParam` の値表現、`AdvCommandExecution` と `AdvZoomControl` の型付き API。
- [8.1.0 ARM64 逆コンパイル](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/decompiled/il2cpp-arm64-050100.c): dispatch 本体 RVA `0x27AB634`、命令本文 RVA と各数値引数の accessor call、完了待ち分岐、参照先への呼び出し。
- [既存レポート](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/report.md) と [ストーリー解析](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/STORY-ENGINE.md): EVSC の実データ／命令引数の詳細な形式を未解析として扱っている既存調査メモ。

## 確度と限界

- 生 opcode と正規化 enum の対応は `rawOpcode - 30`。enum 名と値は `dump.cs` で確認できる。正規化後の番号を生 opcode と取り違えない。
- 引数の accessor 型、型付き API のシグネチャ、各 handler の処理本体は静的資料で確認した。未確認の raw 引数名・色コードの意味・width/frequency の単位は断定していない。
- 指定 ARM64 ELF `analysis/jadx/resources/lib/arm64-v8a/libil2cpp.so` は REA `open_binary` が Windows Ghidra (PE only)、Windows Hopper 非対応、IDA 未設定のため開けず、REA による新規 decompile Evidence は得られていない。ARM64 の既存 decompile は上記ファイルから引用し、実行時挙動とは区別する。
