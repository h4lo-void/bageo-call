<p align="center">
  <img src="docs/images/banner.en.svg" width="900" alt="Bageo：あなたの番号を、AI が受けます。">
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.zh-CN.md">简体中文</a> · <strong>日本語</strong> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.de.md">Deutsch</a> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.6"><img src="https://img.shields.io/badge/release-v2.7.6-brightgreen.svg" alt="リリース v2.7.6"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="ライセンス：AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/commercial-dual%20license-gold.svg" alt="商用ライセンスあり"></a>
</p>

Bageo は、あなた自身の電話番号で電話を受け、代わりにかけることもできます。自分で動かすオープンソースです。root 済みで、あなたの SIM を挿した Android スマホと、自分の Gemini キーが必要です。名前は八哥（ハッカチョウ）から来ています。そばにいる人の話し方を覚える鳥です。

## できること

- **電話を受ける。** 一度鳴らしてから出て、選んだ応答スタイルで話します。相手がさよならと言うまで切りません。
- **勧誘と詐欺を止める。** 「話を引き延ばす」がオンのとき、AI は質問を続け、情報を出さず、何も約束しません。
- **代わりにかける。** 頼みたいことを、代わりの候補（「19時、満席なら20時でも可」など）も含めて書いておくと、AI がかけます。承諾するのは書かれた内容だけです。予約金や追加料金には応じず、通話中に確認を求めることもありません。できなかったときは、結果に理由が出ます。
- **相手の言語で返す。** 音声モデルが公式に対応している言語だけです。何語あるか、広東語の選び方は[機能の説明](docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation)を見てください。

項目ごとの設定：[機能の説明](docs/en/FEATURES.md)。

## インストール

やり方は二つです。スマホのモジュールは一つだけ入れてください。片方を入れると、もう片方は次の再起動で外れます。zip は展開せず、中の `base.apk` を普通のアプリとしてインストールしないでください。

**パソコンとスマホ。** [Releases](https://github.com/h4lo-void/bageo-call/releases) からダウンロードします。

| システム | ファイル |
|---|---|
| Windows | `bageo-call-<version>-windows-x64-setup.exe` |
| macOS（Apple シリコン） | `bageo-call-<version>-macos-arm64.dmg` |
| macOS（Intel） | `bageo-call-<version>-macos-x64.dmg` |
| Linux（x64） | `bageo-call-<version>-linux-x64.tar.gz` |
| Linux（ARM64） | `bageo-call-<version>-linux-arm64.tar.gz` |

スマホには KernelSU または Magisk で `bageo-phone-module-<version>.zip` を入れます（モジュール ID `pixelcallai_uplink`）。既製イメージ `bageo/bageo-call` または `ghcr.io/h4lo-void/bageo-call` も使え、その場合スマホは IP でペアリングします。[はじめに](docs/en/GETTING_STARTED.md#with-docker)を見てください。

**スマホだけで動かす。** Bageo 全体がその root 済み Android スマホで動き、別のパソコンは要りません。同じように KernelSU または Magisk で `bageo-phone-standalone-<version>.zip` を入れます（モジュール ID `bageo_ai_call_agent`。マネージャーには Bageo AI Call Agent と出ます）。[詳しい紹介](store/kernelsu/README.md)。

## すぐに始める

スマホがすでに root 済みなら、ダウンロードから最初の電話までこの 5 ステップです。詰まったら[はじめに](docs/en/GETTING_STARTED.md)を見てください。

1. Bageo を入れて開きます。Windows は「Bageo」のショートカットをクリックします。macOS は Bageo を「アプリケーション」にドラッグしてから開きます。Linux は展開して `./start.sh` を実行します。バックグラウンドで動かすには `./start.sh --install-service` です。コンソールは <http://localhost:8787/> です。パスワードを設定すると、同じ Wi-Fi から <http://bageo.local/> でも開けます。
2. 「設定 → 基本設定」に「Gemini API キー」、「あなたの名前」、「言語」を入れます。キーは [Google AI Studio](https://aistudio.google.com/apikey) で申請します。利用枠は[はじめに](docs/en/GETTING_STARTED.md#1-what-you-need)を見てください。
3. 声を選びます。メニューにはその土地で勧められるものが少しだけ出ます。ほかは検索欄で探します。試聴がすでにあるときは「試聴」、まだないときは「試聴を作成」を押します。[機能の説明](docs/en/FEATURES.md#voices)を見てください。
4. 上のモジュールをスマホに入れ、再起動し、Bageo アプリを開いて設定を済ませ、USB でつなぎます。
5. 別のスマホからこの番号にかけます。

## ドキュメント

| | |
|---|---|
| **はじめに** | [はじめに](docs/en/GETTING_STARTED.md) · [スマホの設定](docs/en/PHONE.md) · [困ったとき](docs/en/TROUBLESHOOTING.md) |
| **使う** | [機能の説明](docs/en/FEATURES.md) · [チャットのコマンド](docs/en/CHAT_COMMANDS.md) · [プロンプトの書き方](docs/en/PROMPTS.md) · [設定の参照](docs/en/SETTINGS.md) · [通知](docs/en/NOTIFICATIONS.md) |
| **詳しく** | [仕組み](docs/en/ARCHITECTURE.md) · [API](docs/en/API.md) · [MCP](docs/en/MCP.md) · [ロードマップ](docs/en/ROADMAP.md) · [更新履歴](CHANGELOG.md) · [`android/`（英語）](android/README.md) · [`tools/sms_forward/`（英語）](tools/sms_forward/README.md) |
| **法律** | [プライバシー、安全、法律](docs/en/PRIVACY_AND_LEGAL.md) · [法的免責](LEGAL.md) · [商用ライセンス](COMMERCIAL_LICENSE.md) · [ライセンスの説明](LICENSING.md) |

## よくある質問

**SIM は普段使いのスマホに残せる？** できます。出なかった着信を予備のスマホの番号へ転送してください。普段使いのスマホが先に鳴り、出なかった電話だけが AI に回ります。このとき、AI が代わりにかける電話と折り返しは、予備のスマホの番号が表示されます。これは携帯会社の着信転送で、コンソールのスイッチではありません。

**root は必須？ iPhone は使える？** 必須です。Android は、特権を持つシステムアプリだけが通話に音声を送れます。iPhone は使えません。使える機種は[対応するスマホ](docs/en/PHONE.md#which-phones-work)を見てください。

**オフラインで、Google なしでも使える？** 使えません。通話は Gemini Live を通り、ネットとキーが必要です。[ロードマップ](docs/en/ROADMAP.md)を見てください。

**AI に電話を受けさせてよいか？** あなたと相手がどこにいるかによります。「AI アシスタント」は話し始めに AI だと伝えます。「本人」はあなたとして話します。先に[プライバシー、安全、法律](docs/en/PRIVACY_AND_LEGAL.md)を読んでください。

ほかの質問：[困ったとき](docs/en/TROUBLESHOOTING.md#common-questions)。

## 責任を持って使ってください

- 通話の録音、AI だと伝えること、自動発信は、場所によって規則が違います。始める前に、あなたと相手のいる場所を確認してください。
- AI は支払い、契約、パスワード、確認コードを承諾しません。要約と、代わりにかけた結果は自分で見てください。
- AI が代わりにかける電話で、緊急通報はしません。
- root すると保証が無効になることがあります。予備のスマホを使ってください。

## ライセンス

このプロジェクトはデュアルライセンスです（© 2026 h4lo-void。[LICENSING.md](LICENSING.md) を見てください）。

- コミュニティでの利用：[AGPL-3.0-only](LICENSE)。改変版を、ネットワークまたは電話回線ごしに他人が使えるようにする場合は、対応するソースを公開する必要があります。
- AGPL でソースを公開したくない場合：[COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md) を見てください。

ソフトウェアは現状のまま提供され、保証はありません。作者はサービスを代わりに運用せず、あなたの通話を作者へ送りもしません。使う前に [LEGAL.md](LEGAL.md) を読んでください。第三者のライセンスは [NOTICE.md](NOTICE.md) にあります。データパックの読み取りに使う [cretula](https://github.com/cretula/cretula) は、同じ作者の別プロジェクトで、ライセンスも別です。Bageo には含まれません。本プロジェクトは Google LLC とは無関係です。Pixel、Android、Gemini は Google LLC の商標です。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
