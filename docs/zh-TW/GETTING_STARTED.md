# 開始使用

從下載做到 AI 用你的門號接起第一通電話。細節在別的文件，這裡只寫要做的事。

1. [需要準備什麼](#1-需要準備什麼)
2. [安裝並啟動 Bageo](#2-安裝並啟動-bageo)
3. [填好基本設定](#3-填好基本設定)
4. [準備手機](#4-準備手機)
5. [打第一通測試電話](#5-打第一通測試電話)
6. [設定通知](#6-設定通知)
7. [聯絡人、行程預約與 AI 代打](#7-聯絡人行程預約與-ai-代打)
8. [讓它一直開著](#8-讓它一直開著)

## 1. 需要準備什麼

| | |
|---|---|
| **一支備用 Android 手機** | 已用 Magisk 或 KernelSU root，插著能接電話的 SIM 卡。能用的型號見[支援哪些手機](PHONE.md#支援哪些手機)。這裡不教 root。解鎖 bootloader 會清空手機。 |
| **一台電腦，或改用手機獨立版** | Windows、macOS 或 Linux，要接電話的時段開著。不想開電腦：安裝 `bageo-phone-standalone-<版本>.zip`，見下面[手機獨立版](#手機獨立版)。 |
| **一把 Gemini API 金鑰** | 到 <https://aistudio.google.com/apikey> 建立並複製。通話、摘要、聯絡人裡的圖片辨識都用這把。免費額度由 Google 決定，可能會變；超過額度或改用付費方案時，由 Google 計費。Bageo 自己沒有花費上限的設定；想設上限，到 Google 帳戶裡設預算。 |

## 2. 安裝並啟動 Bageo

電腦上只跑一個 Bageo。它跟手機和 Gemini 溝通，也提供控制台。不需要另外裝資料庫。

### 下載發行版

1. 到 [Releases](https://github.com/h4lo-void/bageo-call/releases) 下載：

   | 系統 | 檔案 |
   |---|---|
   | Windows | `bageo-call-<版本>-windows-x64-setup.exe` |
   | macOS（Apple 晶片） | `bageo-call-<版本>-macos-arm64.dmg` |
   | macOS（Intel） | `bageo-call-<版本>-macos-x64.dmg` |
   | Linux（x64） | `bageo-call-<版本>-linux-x64.tar.gz` |
   | Linux（ARM64） | `bageo-call-<版本>-linux-arm64.tar.gz` |

2. 安裝並啟動：
   - **Windows：** 執行安裝檔。不需要系統管理員權限，會裝到 `%LOCALAPPDATA%\Programs\Bageo`。再點「Bageo」。若出現「Windows 已保護您的電腦」，按「其他資訊 → 仍要執行」。
   - **macOS：** 打開 `.dmg`，把 Bageo 拖進「應用程式」，再打開。資料在 `~/Library/Application Support/Bageo`。若說無法驗證開發者：在 Finder 對 Bageo 按右鍵 →「打開」。
   - **Linux：** 解壓縮後執行 `./start.sh`。ARM64 那一包給樹莓派或 ARM NAS。要在背景執行：`./start.sh --install-service`。
3. Windows 和 macOS 的圖示會留在系統匣或選單列。在圖示選單按「結束 Bageo」才會停。見[在系統匣或選單列看狀態](#在系統匣或選單列看狀態)。
4. 第一次要設控制台密碼。從別的裝置打開之前，先在跑 Bageo 的這台電腦上設好。用圖示以外的方式啟動時，還要輸入設定碼，在資料夾的 `console-setup-code.txt`（啟動記錄會寫出資料夾位置）。設好後，這台電腦用 <http://localhost:8787/>，同一個 Wi-Fi 用 <http://bageo.local/>。Windows 若問防火牆，選「私人網路」。從舊版升級、又有用[簡訊轉發](../../tools/sms_forward/README.md)的，要把這組密碼填進 `AGENT_TOKEN`，否則轉發會停。
5. USB 連線需要 `adb`。沒裝的話，點圖示後按「下載」。

想看啟動時的文字：Windows 用 `start.cmd -Console`，Linux 用 `./start.sh --console`。那個視窗要留著，關掉 Bageo 就停了。

### 從原始碼

```text
git clone https://github.com/h4lo-void/bageo-call.git
cd bageo-call
./start.sh
```

Windows 用 `.\start.cmd`。先裝好 [Rust](https://rustup.rs)。拉了新程式碼之後，加 `--build`（PowerShell：`-Build`）再建置一次。

### 用 Docker

```text
cp .env.example .env
docker compose up -d --build
```

`.env` 裡一定要設 `CALLS_UI_TOKEN`（控制台密碼）和 `DEVICE_TOKEN`（手機連線用）。不想自己建置：把 `docker-compose.yml` 的 `build: .` 刪掉，`image` 改成 `bageo/bageo-call:latest`（或 `ghcr.io/h4lo-void/bageo-call:latest`），再執行 `docker compose up -d`。支援 amd64 和 arm64。

控制台在 `http://<主機>:8787/`。手機不插 USB：

1. 控制台打開「系統」，在「用 IP 位址配對手機」按「產生配對碼」。
2. 手機的 Bageo App 點「用 IP 位址連線」，輸入主機 IP（例如 `192.168.1.20`）和配對碼。配對碼 10 分鐘內有效。

手機和主機要在同一個網路。手動填未加密的 `ws://…?token=` 會被拒絕。通知裡的連結要能開，請在 `.env` 設 `PUBLIC_URL`（例如 `http://192.168.1.20:8787`）。容器裡不能用 `bageo.local`。其餘見[設定參考](SETTINGS.md#紀錄網路與密碼)。

### 手機獨立版

整個 Bageo 在已 root 的 Android 手機上執行，不另外需要一台電腦。用 KernelSU 或 Magisk 安裝 `bageo-phone-standalone-<版本>.zip`（模組 ID `bageo_ai_call_agent`），重新開機。不要解壓縮，也不要把 `base.apk` 當一般 App 安裝。和電腦用的 `bageo-phone-module-<版本>.zip` 只裝一個。步驟見 [store/kernelsu/README.md](../../store/kernelsu/README.md)。

### 資料存在哪裡

| 在哪 | 內容 |
|---|---|
| 你啟動程式的資料夾裡的 `data/calls/` | 通話、錄音、逐字稿、聯絡人、待處理事項、AI 代打 |
| Docker 的 `/data/calls` | 同上 |
| macOS App 的 `~/Library/Application Support/Bageo` | 通話、錄音、設定 |

設定（含 API 金鑰）在控制台改，存在這台電腦上。可以用「備份與還原」匯出。見[設定參考](SETTINGS.md)。

## 3. 填好基本設定

打開「設定 → 基本設定」。

1. **語言**：AI 跟來電者講話用的語言。控制台自己的語言是頁首的切換。
2. **你的名字**：來電的人怎麼稱呼你，例如「小安」。
3. **接聽身分**：「AI 助理」會表明自己是你的 AI 助理。「本人」以你的身分講話，不會替你答應任何事。選「本人」前先讀[隱私、安全與法律](PRIVACY_AND_LEGAL.md)。
4. **Gemini API 金鑰**：貼上並儲存。
5. **地區**：AI 照當地的說話方式和生活習慣接電話。留「依門號自動判斷」就依手機門號。語言選繁體中文時，地區清單最後有「香港／澳門（粵語）」。語言有幾種、粵語怎麼選，見[功能總覽](FEATURES.md#九種語言雙卡逐字稿附翻譯)。

「Live 模型」在「設定 → 進階 → 接聽方式」，通常不用改。舊名稱會自動改掉，見[疑難排解](TROUBLESHOOTING.md)。聲音選單只列幾個當地推薦的，其他用搜尋框找。有現成的按「試聽」，還沒有的按「製作試聽」。見[功能總覽](FEATURES.md#聲音)。

「關於你」裡有「其他人怎麼叫你」。「設定 → 進階 → 基本設定」裡有「通知和摘要的語言」。儲存後，「系統」頁的「都準備好了嗎？」會列出還缺什麼。

## 4. 準備手機

完整步驟與還原方式見[手機設定](PHONE.md)。

1. 把 `bageo-phone-module-<版本>.zip` 裝進 Magisk 或 KernelSU，重新開機。這是配電腦用的（模組 ID `pixelcallai_uplink`）。手機獨立版是另一個檔，兩個只裝一個。
2. 打開 Bageo App，做完「設定步驟」：權限、預設電話 App、來電過濾、勿擾、電池最佳化。App 本身不需要 root。
3. 打開 USB 偵錯，接上電腦，在「允許 USB 偵錯嗎？」按允許。
4. 「系統 → 手機」顯示「待命中，可以接電話」就可以了。

之後可以拔線：同一個網路時，手機會改走 Wi-Fi。見[手機設定 → Wi-Fi](PHONE.md#wi-fi)。

從這時起，這支手機是接電話專用機：不會響出聲，通話時麥克風和喇叭都靜音。想暫時自己接，在「系統 → 手機」或 App 裡改成[一般手機](PHONE.md#一般手機模式)，隨時可以改回 AI 接聽。

## 5. 打第一通測試電話

用另一支手機撥這支的號碼。

1. 預設先響 3 秒再接（「響多久再接」，0 是馬上接，最長 8 秒）。這段時間 AI 會先準備好第一句。
2. 接起來之後跟它聊，再說再見。
3. 幾秒後，「通話」裡會有這通的錄音、逐字稿和摘要。

再打一次，假裝推銷。「陪他聊、拖時間」預設是開的。沒人接時看[疑難排解](TROUBLESHOOTING.md)，「系統」頁通常會寫缺了哪一塊。

## 6. 設定通知

到「設定 → 通知」，選一個服務，按「新增管道」，再按「傳送測試」。可以加好幾個，每則訊息會送到全部管道。共 32 種。各服務怎麼填見[通知](NOTIFICATIONS.md)。

通知裡的連結預設用 `http://bageo.local/`。用手機點之前，要先設控制台密碼。只有走 VPN、反向代理或 Docker 時，才要填「通知裡的網址」。

## 7. 聯絡人、行程預約與 AI 代打

接電話用不到這些。完整說明在[功能總覽](FEATURES.md)。

- **聯絡人：** 「聯絡人 → 匯入」。每個人可以是一般聯絡人、白名單、黑名單或拖延名單。
- **行程預約：** 「設定 → 摘要與行事曆」把「來電預約時間」改成「先記下來問我」。對方想約時間時，AI 記下來、不當場答應，你在「待處理事項」按「同意」或「不同意」。想讓 AI 在通話中查空檔，改選「AI 看電腦月曆約時間」。手機獨立版也可以在「設定 → 行程預約與行事曆」選「查手機行事曆」，見[設定參考](SETTINGS.md#摘要與行事曆)。
- **AI 代打：** 打開「AI 代打」，填「打給誰」和「要處理的事」。選身分，按「開始打」。「撥出前確認」會顯示這通要做什麼。代打時，AI 只答應你寫的，寫了的備案也算。訂金、加錢或其他沒寫的事，一律不答應，通話中也不會問你。沒辦成時，結果會寫原因和對方提的條件，改好交辦再打一次。沒有 `+` 的號碼，照這通代打用的那張 SIM 的國家來讀。沒有 SIM 資料時，才用你所在的國家。

## 8. 讓它一直開著

Bageo 在跑，才接得到電話。手機請接著充電器。

- **Windows / macOS：** 點圖示，在「設定」打開「開機時自動啟動」，並避免睡眠。
- **Linux：** `./start.sh --install-service` 會在背景執行，登入時也會自己啟動。沒登入也要開機就跑，再執行一次 `loginctl enable-linger`。要移除：`./start.sh --remove-service`。紀錄：`journalctl --user -u bageo`。新版解壓到別的資料夾時，在新資料夾再執行一次 `./start.sh --install-service`。`adb devices` 出現 `no permissions` 時，見[疑難排解](TROUBLESHOOTING.md)。
- **Docker：** `docker-compose.yml` 的 `restart: unless-stopped` 會在重開機後把它帶起來。

### 在系統匣或選單列看狀態

Windows 和 macOS 的圖示叫 **Bageo Status**。綠色是正常，黃色是有地方要留意，紅色是連不上 Bageo 或沒有手機連線。點圖示可以開控制台。右鍵「結束 Bageo」會停掉程式和圖示。

圖示的「設定」可以填網址、輸入控制台密碼、打開「開機時自動啟動」，以及選擇來電、簡訊、通話摘要要不要跳出通知。通話摘要通知預設開啟。

## 接下來

- 讓它講話像你：[撰寫提示詞](PROMPTS.md)
- 所有可以調的項目：[設定參考](SETTINGS.md)
- 內部怎麼運作：[架構](ARCHITECTURE.md)

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
