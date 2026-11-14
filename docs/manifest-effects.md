# 8.3 manifest: effect / mask / slide / filter / animation

## 結果

入力 `C:\Users\yutai\ayakasiranburu re\temp\observed-assets\manifest.bundle` はUnity AssetBundle manifestで、UnityPy 1.25.2で読み取った。サイズは5,010,321 bytes、SHA-256は `bb39ce4f0fe18b4c8e2516469dcf0ae17a652023c5debe5d50b659838c2df90a`。

`AssetBundleNames` は137,831件で全件一意。全件の拡張子は `.assetbundle`。`AssetBundlesWithVariant` は0件、`AssetBundleInfos` は名前リストと同じ137,831件。Hash128は16 bytes。依存関係は347 bundleに計1,007件ある。

| 名前に含む文字列 | 件数 | 注記 |
|---|---:|---|
| `effect` | 113 | 大文字小文字を無視 |
| `mask` | 30 | 大文字小文字を無視 |
| `slide` | 0 | `slide` の部分一致 |
| `filter` | 5 | 大文字小文字を無視 |
| `anim` | 40 | `anim` の部分一致。`anime` を含む名前も一致 |

一致名、manifest index、Hash128、依存先は [manifest-effects-inventory.csv](manifest-effects-inventory.csv) に保存した。抽出条件は名前文字列の部分一致のみで、Unityオブジェクトの中身を開いたり、実際の演出用途を確認したものではない。

## CDNとの対応

`server/tools/local_proxy.py` のルールでは、hostが `game.ayarabu.com` かつpathが `/AssetBundles/` で始まる要求はそのまま外部へ通す。パス上のmanifest名やHash128は照合しない。既存のテスト例は `/AssetBundles/DmmAndroid/example`。

Manifest 自体はホストや platform path を含まない。一方、8.3.0 の実通信ではベース URL `https://game.ayarabu.com/AssetBundles/DmmAndroid/` を確認し、取得した通常 Bundle 22 件のパスが、Manifest 名のファイル名部分に既知の SHA-256 変換を適用した結果と一致した。観測と変換手順は [既存の通信解析](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/spec/runtime-8.3.0.md) と [名前計算](https://github.com/Fokiiiiiii/ayakashi-rumble-re/blob/main/analysis/CDN-NAMING.md) を参照。`AssetBundleHash`の意味も、ここではマニフェスト記録上の16-byte値まで確認し、URL生成規則や取得ファイルの検証用途とは断定しない。

## 再現方法

Python環境に `UnityPy==1.25.2` を用意し、次を実行するとカテゴリ抽出とCDN URL列を再生成できる。入力SHA-256を固定し、既知の `example.assetbundle` 計算例もassertする。ハッシュ対象は元のファイル名本体（ディレクトリと拡張子を除く）に固定文字列を連結したUTF-8。SHA-256を合計14回適用する。1回目は通常の適用、その後13回は直前のdigest各byteを `0x2c` XORしてからSHA-256を適用する。最終digestの小文字hexを元の拡張子にし、元ディレクトリを保持して相対パスを作る。完全URLは固定base URLと相対パスの連結。

```python
import csv, hashlib, os, re
from pathlib import Path
import UnityPy

src = Path(r"C:\Users\yutai\ayakasiranburu re\temp\observed-assets\manifest.bundle")
out = Path("docs/manifest-effects-inventory.csv")
secret = "aesydreoi8714dfgqw3nyanpksdgnu"
base = "https://game.ayarabu.com/AssetBundles/DmmAndroid/"
assert hashlib.sha256(src.read_bytes()).hexdigest() == "bb39ce4f0fe18b4c8e2516469dcf0ae17a652023c5debe5d50b659838c2df90a"

def cdn_relative(name):
    directory, sep, leaf = name.rpartition("/")
    stem, extension = os.path.splitext(leaf)
    digest = hashlib.sha256((stem + secret).encode("utf-8")).digest()
    for _ in range(13):
        digest = hashlib.sha256(bytes(b ^ 0x2c for b in digest)).digest()
    hashed_leaf = digest.hex() + extension
    return f"{directory}/{hashed_leaf}" if sep else hashed_leaf

assert cdn_relative("example.assetbundle") == "242eb514386512c0c6fa41bb13c5fc30b937ccc899152fad372477242fc71014.assetbundle"
manifest = next(o.read_typetree() for o in UnityPy.load(str(src)).objects if str(o.type) == "290")
names = [v for _, v in manifest["AssetBundleNames"]]
infos = [v for _, v in manifest["AssetBundleInfos"]]
patterns = {"effect": r"effect", "mask": r"mask", "slide": r"slide", "filter": r"filter", "animation": r"anim"}
with out.open("w", newline="", encoding="utf-8-sig") as f:
    w = csv.writer(f, lineterminator="\n"); w.writerow(["manifest_index", "categories", "assetbundle_name", "hash128_hex", "dependencies", "cdn_relative_path", "cdn_url"])
    for i, name in enumerate(names):
        cats = [k for k, p in patterns.items() if re.search(p, name, re.I)]
        if cats:
            h = bytes(infos[i]["AssetBundleHash"][f"bytes[{n}]"] for n in range(16)).hex()
            deps = [names[j] for j in infos[i]["AssetBundleDependencies"]]
            rel = cdn_relative(name)
            w.writerow([i, "|".join(cats), name, h, "|".join(deps), rel, base + rel])
```

## 範囲と限界

- 入力は指定されたmanifestのみ。CDNからのasset取得・ダウンロードは行っていない。
- REAの `open_binary` は `unsupported binary format` でmanifestを開けず、形式対応のあるUnityPyで解析した。
- 親調査で22件の実通信名一致が確認済み。今回のCSV生成では通信を再実施していない。
- 一覧の各素材について、実際の個別取得可否やゲーム内用途は未検証。
