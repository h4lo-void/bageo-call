<p align="center">
  <img src="docs/images/banner.zh-TW.svg" width="900" alt="Bageo（八哥）：你的門號，AI 幫你接。">
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>繁體中文</strong> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.de.md">Deutsch</a> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.6"><img src="https://img.shields.io/badge/release-v2.7.6-brightgreen.svg" alt="Release v2.7.6"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="授權：AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/商業授權-雙重授權-gold.svg" alt="提供商業授權"></a>
</p>

Bageo 用你自己的門號接電話，也可以替你打電話。自架、開源。需要一支已 root、插著你 SIM 卡的 Android 手機，和你自己的 Gemini 金鑰。名字取自八哥：一種會學身邊的人講話的鳥。

## 畫面

<table>
  <tr>
    <td align="center"><img src="docs/images/readme/zh-TW-quick-card.webp" width="200" alt="通話卡片顯示外送員的留言和「我來接」按鈕"><br>從狀態列看一眼</td>
    <td align="center"><img src="docs/images/readme/zh-TW-live-call.webp" width="200" alt="外送員說披薩放門口了，AI 答應轉告小王"><br>即時看通話內容</td>
    <td align="center"><img src="docs/images/readme/zh-TW-incoming-ring.webp" width="200" alt="來電畫面顯示外送員上次打來的通話摘要"><br>拒接、給 AI 接，或自己接</td>
    <td align="center"><img src="docs/images/readme/zh-TW-notifications.webp" width="200" alt="通話、疑似詐騙和通話摘要的通知設定"><br>選怎麼通知你</td>
  </tr>
</table>

<p align="center">
  <img src="docs/images/readme/zh-TW-live-call-landscape.webp" width="800" alt="通話按鈕和披薩外送的即時逐字稿並排顯示"><br>
  橫向看通話內容
</p>

## 能做什麼

- **接電話。** 響一下再接，用你選的身分講話。對方說再見才掛。
- **擋推銷和詐騙。** 「陪他聊、拖時間」開著時，AI 會一直問、不給資料、不答應任何事。
- **AI 代打。** 寫清楚要辦的事，能接受的備案也寫上，例如「七點，沒位子的話八點也行」。它只答應你寫的，訂金和加錢都不答應，通話中不會問你。沒辦成，結果會寫原因。
- **照對方的語言回。** 只用語音模型官方支援的語言。有幾種、粵語怎麼選，見[功能總覽](docs/zh-TW/FEATURES.md#九種語言雙卡逐字稿附翻譯)。

每一項怎麼設：[功能總覽](docs/zh-TW/FEATURES.md)。

## 怎麼裝

兩種做法，手機模組只裝一個。裝了其中一個，另一個會在下次重新開機時移除。不要解壓縮 zip，也不要把裡面的 `base.apk` 當一般 App 安裝。

**電腦加上一支手機。** 到 [Releases](https://github.com/h4lo-void/bageo-call/releases) 下載：

| 系統 | 檔案 |
|---|---|
| Windows | `bageo-call-<版本>-windows-x64-setup.exe` |
| macOS（Apple 晶片） | `bageo-call-<版本>-macos-arm64.dmg` |
| macOS（Intel） | `bageo-call-<版本>-macos-x64.dmg` |
| Linux（x64） | `bageo-call-<版本>-linux-x64.tar.gz` |
| Linux（ARM64） | `bageo-call-<版本>-linux-arm64.tar.gz` |

手機用 KernelSU 或 Magisk 安裝 `bageo-phone-module-<版本>.zip`（模組 ID `pixelcallai_uplink`）。也可以用現成映像 `bageo/bageo-call` 或 `ghcr.io/h4lo-void/bageo-call`，手機改用 IP 配對。見[開始使用](docs/zh-TW/GETTING_STARTED.md#用-docker)。

**手機獨立版。** 整個 Bageo 在這支已 root 的 Android 手機上執行，不另外需要一台電腦。同樣用 KernelSU 或 Magisk 安裝 `bageo-phone-standalone-<版本>.zip`（模組 ID `bageo_ai_call_agent`，管理器顯示 Bageo AI Call Agent）。[完整介紹](store/kernelsu/README.md)。

## 快速開始

手機已經 root 的話，從下載到第一通電話，照這五步。卡住了看[開始使用](docs/zh-TW/GETTING_STARTED.md)。

1. 安裝並打開 Bageo。Windows 點「Bageo」捷徑。macOS 把 Bageo 拖進「應用程式」再打開。Linux 解壓縮後執行 `./start.sh`。要在背景執行：`./start.sh --install-service`。控制台在 <http://localhost:8787/>；設好密碼後，同一個 Wi-Fi 也能用 <http://bageo.local/>。
2. 在「設定 → 基本設定」填 Gemini API 金鑰、你的名字和語言。金鑰到 [Google AI Studio](https://aistudio.google.com/apikey) 申請。額度說明見[開始使用](docs/zh-TW/GETTING_STARTED.md#1-需要準備什麼)。
3. 選聲音。選單只列幾個當地推薦的，其他用搜尋框找。有現成的按「試聽」；還沒有的按「製作試聽」。見[功能總覽](docs/zh-TW/FEATURES.md#聲音)。
4. 在手機安裝上面的模組，重新開機，打開 Bageo App，把設定步驟做完，再接上 USB。
5. 用另一支手機撥這支的號碼。

## 文件

| | |
|---|---|
| **上手** | [開始使用](docs/zh-TW/GETTING_STARTED.md) · [手機設定](docs/zh-TW/PHONE.md) · [疑難排解](docs/zh-TW/TROUBLESHOOTING.md) |
| **使用** | [功能總覽](docs/zh-TW/FEATURES.md) · [聊天室指令](docs/zh-TW/CHAT_COMMANDS.md) · [撰寫提示詞](docs/zh-TW/PROMPTS.md) · [設定參考](docs/zh-TW/SETTINGS.md) · [通知](docs/zh-TW/NOTIFICATIONS.md) |
| **深入** | [架構](docs/zh-TW/ARCHITECTURE.md) · [API](docs/zh-TW/API.md) · [MCP](docs/zh-TW/MCP.md) · [發展藍圖](docs/zh-TW/ROADMAP.md) · [更新紀錄](CHANGELOG.md) · [`android/`（英文）](android/README.md) · [`tools/sms_forward/`（英文）](tools/sms_forward/README.md) |
| **法律** | [隱私、安全與法律](docs/zh-TW/PRIVACY_AND_LEGAL.md) · [法律免責聲明](LEGAL.md) · [商業授權](COMMERCIAL_LICENSE.md) · [授權說明](LICENSING.md) |

## 常見問題

**SIM 可以留在主力手機嗎？** 可以。把沒接到的來電轉到備用機的號碼：主力手機先響，沒接的才交給 AI。這時 AI 代打和回電顯示的是備用機的號碼。這是電信的來電轉接，不是控制台裡的開關。

**一定要 root 嗎？iPhone 可以用嗎？** 一定要。Android 只允許有特權的系統 App 把聲音送進通話。iPhone 不行。能用的型號見[支援哪些手機](docs/zh-TW/PHONE.md#支援哪些手機)。

**可以離線、不用 Google 嗎？** 不行。通話走 Gemini Live，需要網路和金鑰。見[發展藍圖](docs/zh-TW/ROADMAP.md)。

**讓 AI 接電話合法嗎？** 要看你和對方在哪裡。「AI 助理」一開口就表明是 AI；「本人」以你的身分講話。先讀[隱私、安全與法律](docs/zh-TW/PRIVACY_AND_LEGAL.md)。

更多問題：[疑難排解](docs/zh-TW/TROUBLESHOOTING.md#常見問題)。

## 請負責任地使用

- 通話錄音、揭露 AI、自動撥出，各地規定不同。開始前先查你和對方所在地。
- AI 不答應付款、合約、密碼或驗證碼。摘要和代打結果請看過。
- AI 代打不會撥緊急電話。
- Root 可能讓保固失效。請用備用手機。

## 授權

本專案採雙重授權（© 2026 h4lo-void，見 [LICENSING.md](LICENSING.md)）：

- 社群使用：[AGPL-3.0-only](LICENSE)。修改版若供他人經網路或電話線路使用，須公開對應的原始碼。
- 不想依 AGPL 開源：見 [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md)。

軟體按現狀提供，不附擔保。作者不代管任何服務，也不會把你的通話傳回作者。使用前請讀 [LEGAL.md](LEGAL.md)。第三方授權見 [NOTICE.md](NOTICE.md)。讀取資料包用的 [cretula](https://github.com/cretula/cretula) 是同一作者的另一個專案，授權分開，不屬於 Bageo。本專案與 Google LLC 無關；Pixel、Android 與 Gemini 為 Google LLC 之商標。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
