# リモコンを足す、Unit を足す

Harbour は、見たものの名前を [`assets/data/`](../assets/data/) の小さな表から出しています。1行に1つのただのテキストで、誰でも足せます。Rust は要りません。Cardputer Zero と、手元のリモコンか Unit があれば十分です。([English](CONTRIBUTING-DATA.md))

| 表 | 名前を出すもの | 出どころ |
| --- | --- | --- |
| `irdb.tsv`、`irdb-raw.tsv` | テレビ、照明、扇風機などのボタン | [Flipper-IRDB](https://github.com/Lucaslhm/Flipper-IRDB)(CC0)から `tools/build_irdb.py` で作る |
| `ir-ac.tsv` | エアコンの信号の中身(入/切、モード、温度、風量) | Harbour のために書いたもの |
| `i2c.tsv` | I2C のアドレスに、誰がいそうか | データシートから Harbour のために書いたもの |

`main` に入った変更は、Interceptor のメニュー「IR: 表を新しくする(ネット)」で、どの Harbour にも届きます。新しい版を待つ必要はありません。

## Harbour が名前を出せないリモコン

1. Interceptor → 無線 → IR。リモコンを Cardputer Zero に向けて、ボタンを1つずつ、ゆっくり押します。
2. **S** を押します。一覧が書類(Documents)に CSV で保存されます(`code`、`button`、`remotes`、`edges`)。
3. **「A remote to add」** で Issue を作り、CSV を添えてください。メーカー、リモコンに書かれた型番、どの行でどのボタンを押したかを書いてください。

読めている信号(NEC、Samsung、Sony、RC5 / RC6、Panasonic)なら、いちばん良い置き場所は Flipper-IRDB そのものです。そこを使う全員に届き、Harbour も次に表を作るときに取り込みます。こちらから送ってほしければ、Issue にそう書いてください。

## エアコン

エアコンは、状態の全部を1つの長い信号で送るので、ボタンの表では名前を出せません。`ir-ac.tsv` には、メーカーごとに、どの値が信号のどこにあるかを書きます。メーカーを足すには:

1. 上と同じように記録します。ただし、**一度に1つだけ**変えてください。入と切、各モード、18、19、20…度、各風量。どの行で何にしたかを書き留めます。
2. **「An air conditioner to add」** で Issue を作り、CSV とメモを添えてください。バイトを読み解くのはこちらの仕事です。リモコンさえあれば大丈夫です。

## Grove の Unit、I2C のチップ

1. 挿します。機器 → I2C に、応えたアドレスが全部並びます。
2. 名前が出ない、または違うときは、**「An I2C device to add」** で Issue を作ってください。アドレス、Unit かチップの名前、その製品ページかデータシートへのリンクを書きます。

`assets/data/i2c.tsv` を自分で直して、pull request を送ってもかまいません。1つの機器とアドレスに1行で、たとえばこう書きます:

```
# address	name	kind	reads
44	ENV IV Unit (SHT40)	M5	temperature, humidity
```

`address` は `0x` なしの16進、`kind` は Grove に挿す M5Stack の Unit なら `M5`、部品そのものなら `chip` です。メーカー自身のページから書いてください。ほかのプロジェクトの一覧を写さないでください。

## 確かめ方

```sh
cargo test --release -- irproto i2cdb
```

表を読むテストがあり、形の崩れた行があると落ちます。
