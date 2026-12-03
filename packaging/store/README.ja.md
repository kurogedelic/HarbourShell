# Cardputer Zero App Store の Harbour

ストア版は `harbour` というパッケージで、公式ランチャー(APPLaunch)のアプリの1つとして動きます。GitHub のパッケージ `harbour-shell` は今までどおり、自分の systemd ユーザーサービスで公式ランチャーと入れ替わるものです。2つは同時に入れられます。

| | GitHub(`harbour-shell`) | ストア(`harbour`) |
| --- | --- | --- |
| 起動 | `harbour-shell.service`(systemd ユーザーユニット) | APPLaunch のアイコンから(`Exec=/usr/bin/harbour --app`) |
| ファイル | `/usr/share/harbour-shell/`、`/usr/bin/harbourctl`、ユニット | `/usr/bin/harbour`、`/usr/share/harbour/`、`/usr/share/APPLaunch/`、`/usr/share/doc/harbour/` |
| 起動時の画像、`fb_load` の設定 | あり(一度だけ sudo) | なし |
| 「公式ランチャーに切り替える」 | `APPLaunch.service` を起動する | Harbour を閉じる(APPLaunch が下で待っている) |
| パッケージが要るタブ | インストールの画面(パスワードを聞く) | 打つコマンドを案内する(`sudo apt install i2c-tools`) |

## アプリ モード(`--app`)

ストアの `.desktop` は `harbour --app` で起動します。APPLaunch はアプリを、利用者として、ホームフォルダで、特別な環境変数なしに起動し、画面を渡します。そのためアプリ モードの Harbour は:

- 実行ファイルの場所からデータのフォルダを見つけます(`/usr/bin/harbour` → `/usr/share/harbour`、`rt::find_root`)。
- 指定がなければ `/dev/fb0` に描きます(`HARBOUR_FB`、`HARBOUR_HEADLESS` で変えられます)。
- 公式ランチャーに切り替えるときは、`APPLaunch.service` を起動せずに閉じます(`rt::request_quit`)。
- パスワードを聞きません。インストールが要るときは、コマンドを案内します。

APPLaunch は、Esc を3秒押し続けるとアプリを止めます(SIGTERM、その3秒後に SIGKILL)。Harbour は SIGTERM で、きれいに終わります。

## 起動時に Harbour を開く

設定 → システム →「起動時に Harbour を開く」は、ストア版でも使えます。パッケージにユニットを入れずに、`~/.config/systemd/user/harbour.service`(Harbour が書いた印つき。ランチャーとして `--app` なしで起動)を書いて有効にし、`APPLaunch.service` を無効にします。オフにすると、`APPLaunch.service` を有効に戻し、ユニットを無効にして、そのファイルを消します。Harbour が起動時に落ちたら、公式ランチャーが立ち上がります(`OnFailure=`、起動回数の上限)。GitHub 版が入っているときは、その `harbour-shell.service` を使います。`src/system/bootunit.rs` を見てください。

## 作り方と確かめ方

```sh
packaging/build_arm64.sh && packaging/make_bundle.sh
packaging/store/build_store_deb.sh            # dist/arm64/harbour_<version>_arm64.deb
python3 -I packaging/store/check_store_deb.py dist/arm64/harbour_*_arm64.deb packaging/store/meta.json
```

`HARBOUR_RELEASE=1` で、タグの版(+git の付かない版)になります。`harbour` という名前が取られていたら、`HARBOUR_STORE_PKG` で名前を変えられます。

`check_store_deb.py` は、ストア自身の検査(`CardputerZero/packages` の `.github/scripts/install_path_policy.py`、`store_meta_policy.py`、`validate-package-pr.sh`、2026-12-02 に読んだもの)に合わせています。

- `Architecture` は arm64 か all。パッケージ名は `[a-z0-9][a-z0-9.+-]+`。`Maintainer` はテンプレートの値ではないこと。
- ファイルを置けるのは、`usr/bin/<パッケージ名…>`、`usr/share|usr/lib|opt|var/lib/<パッケージ名…>/…`、`etc/<パッケージ名…>`、`usr/share/APPLaunch/…`、`usr/share/doc/…`、パッケージ名で始まる Debian の標準の場所だけ。`usr/local`、`bin/`、`lib/` などと、`usr/lib/systemd/user/`(フォルダ名が `systemd` になる)は不可。
- システムのユニットは `lib/systemd/system/<パッケージ名…>.service` で、root 以外の `User=` があるものだけ。
- setuid / setgid、デバイスファイルは不可。メンテナースクリプトに `rm -r /…`、`curl … | sh`、`mkfs`、`/etc/passwd|shadow|sudoers`、`dd of=/dev/…` がないこと。
- `usr/share/APPLaunch/applications/*.desktop` があり、`Exec` のプログラムと `Icon` がパッケージに入っていること。`Exec` は512字以内で、`| & ; < > $` とバッククォートを含まないこと。
- ウェブの窓口からは 80MB まで。
- `meta.json`: タイトル、概要(80字以内)、ストアの一覧から1〜2個のカテゴリ、SPDX のライセンス、4文字の共有コード、7つの権限、320×170 の PNG の画面写真1〜6枚、128〜512px の正方形のアイコン。

GitHub のパッケージは、このチェックで落ちます(ユーザーのユニット、`harbourctl`、`.desktop` がない)。それで正しい動きです。

## ストアに出す情報

`meta.json`、`harbour_icon.png`(256px)、`screenshots/` をストアに出します。

- **権限:** カメラ(カメラのアプリ)、マイク(録音のアプリ)、ネットワーク(LAN、Ping、Wi-Fi、更新の確認、IR の表)、追加のハードウェア(IR、I2C、GPIO、1-Wire、Grove)。申告しないもの: IMU(機器の一覧に名前が出るだけ)、常駐サービス(ストア版にはない)、外部ディスプレイ。
- **画面写真:** Mock の画面から作るので、本物のネットワーク名やアドレスは写りません。`cargo build --release --bin harbour-shell` のあと `packaging/store/shots.sh` で作り直せます。
- **アイコン:** 今は状態表示の錨の絵から作った仮のものです。本番の絵に差し替えてください(ストア用の `harbour_icon.png` 256px と、APPLaunch 用の `harbour-launcher-icon.png` 約96px)。

## 提出のしかた

1. 作って、チェックして、実機で APPLaunch から起動する。開く、使う、ランチャーに戻る、まで確かめる。
2. `czdev publish` か dev.cardputer.cc から出す。`CardputerZero/packages` に、`pool/main/harbour/meta.json` とアイコン、画面写真の pull request ができる。
3. 初回だけ、pull request に動画が要ります。**実機をカメラで撮ったもの**で、ランチャーから起動し、使い、終わるところまで。画面やフレームバッファの録画は断られます(2026-11-29〜12-01 に、それで何件も閉じられています)。

## 初回の提出の前に確かめること

- タイトル「Harbour」、パッケージ名 `harbour`、共有コード `HRBR` は、2026-12-02 の時点で空いていました(290件)。出す直前にもう一度見る。
- ランチャーのように動くアプリ(ほかのアプリを並べて起動する)についての決まりは書かれていませんが、ストアにはすでに Octet Desktop(`octet`、「windows, desktop, apps」、2026-11-13 公開)があります。先にメンテナーに聞くのは礼儀としてで、必須ではありません。
- 「IR: 表を新しくする(ネット)」は、利用者が選んだときに、このリポジトリからデータのファイル(コードではない)を取ってきます。これも決まりは書かれていません。問題になるなら、ストア版から外します。
- 出す前に一度、ストア自身のスクリプト(`CardputerZero/packages/.github/scripts/`)をこのパッケージに流す。上の規則は 2026-12-02 に読んだものです。
