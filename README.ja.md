# Harbour Shell

**M5Stack Cardputer Zero を、小さくても一通りそろったコンピュータに。** 机(デスクトップ)、ファイル、設定、道具箱のアプリを、320 × 170 の画面に合わせた1ビットの点描で描き、キーボードで動かします。

[English](README.md)

- **作る:** ペイント、テキストエディタ、表計算(Sheet)、カレンダー、電卓、グラフ、ボイスメモ、カメラ。日本語入力つき。
- **身の回りを見る:** Wi-Fi、LAN の機器、Bluetooth、手元のハードウェア。リモコンを向けるとボタンの中身を読み(`Mitsubishi AC  入  除湿  24°C`)、Grove に Unit を挿すと、どのチップが応えたかを出します。Interceptor は聞いて見るだけの道具で、自分のネットワークと自分の機器のためのものです。
- **音と MIDI:** 発振器、スペクトルつきのレベルメーター、ストロボの帯で合わせるチューナー。MIDI アプリは、キーボードで音を送り、SysEx を送ったり記録したりします。
- **使いながら覚える:** 手を止めると、押せるキーが下からスッと出ます。
- **遊ぶ:** 手持ちの `.love` や `.nes` を「ファイル」から開くと、ウィンドウで動きます。必要なものは、最初の1回に Harbour が案内して入れます。

**[ブラウザで試す](https://kurogedelic.github.io/HarbourShell/)**: ペイント、カレンダー、表計算、テキストエディタ、ファイルなどがそろった机です。[`?size=320x170`](https://kurogedelic.github.io/HarbourShell/?size=320x170) を付けると、Cardputer Zero と同じ大きさの画面になります。ネットワーク、端末、カメラを使うアプリは実機だけです。

<p><img src="docs/screenshots/gif/tuner.gif" width="640" alt="チューナー: 音名と、合うところへすべり込む針、ストロボの帯"></p>

<p><img src="docs/screenshots/gif/midi.gif" width="320" alt="MIDI の演奏: 文字のキーで短い曲"> <img src="docs/screenshots/gif/capture.gif" width="320" alt="キャプチャ: この端末の通信と、開いているポート"></p>

<p><img src="docs/screenshots/home.png" width="320" alt="ホーム"> <img src="docs/screenshots/audio.png" width="320" alt="デバイス: オーディオ"></p>
<p><img src="docs/screenshots/interceptor.png" width="320" alt="Interceptor"> <img src="docs/screenshots/settings.png" width="320" alt="設定"></p>

## 入れ方

Cardputer Zero で:

```sh
curl -fsSL https://raw.githubusercontent.com/kurogedelic/HarbourShell/main/install.sh | sh
```

公式ランチャーへは、いつでも `harbourctl official` で戻れます。公式ランチャーは消しません。電源を入れたときにどちらを開くかは、設定 → システム →「起動時に Harbour を開く」で選べます。

## もっと

- [写真つきの案内](docs/GUIDE.ja.md): キー、設定、日本語入力、表計算、Interceptor、機器、MIDI
- [Wiki](https://github.com/kurogedelic/HarbourShell/wiki)(英語)
- [ソースから作る](docs/HARBOUR-SHELL.md)(英語)
- [リモコンや Unit を足す](docs/CONTRIBUTING-DATA.ja.md): 誰でも足せる IR と I2C の表

## ライセンス

コード: MPL-2.0。フォントなど外部の部品は、それぞれのライセンスに従います。[NOTICE](NOTICE) と [THIRD_PARTY.md](THIRD_PARTY.md) を見てください。
