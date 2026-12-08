# API 參考

這一頁給要寫程式來操作 Bageo 的人。版本以根目錄 `Cargo.toml` 為準，這一版是 **2.5.2**。

控制台在 `http://192.168.1.20:8787/calls/`（埠是 `AGENT_PORT`，預設 `8787`）。下面的路徑都掛在同一支程式上。不認得的 JSON 欄位請忽略。

通話怎麼走見 [架構](ARCHITECTURE.md)。讓別的 AI 代理來用，見 [MCP](MCP.md)。

## 怎麼呼叫

控制台有密碼時，`/calls/api/…` 要帶密碼，三種寫法都可以：

- 標頭 `Authorization: Bearer <密碼>`
- 標頭 `X-Calls-Token: <密碼>`
- 查詢參數 `?token=<密碼>`

登入後的 cookie 也算已登入。改密碼、金鑰、通知要送到哪、全部登出，cookie 不夠，請求上要再帶密碼本身。

沒設密碼時，別的裝置進不了控制台（API 回 `403`，`need_password`）。在執行 Bageo 的這台電腦上會要求先設第一組密碼。

會改資料的 `POST`／`PUT`，`Content-Type` 必須是 `application/json`（檔案本體的匯入除外）。這樣同一個網路上的其他網頁不能用表單代你送出。

```bash
curl -s -H "Authorization: Bearer 你的密碼" \
  http://192.168.1.20:8787/calls/api/list
```

每個回應都帶 `X-Bageo-Source: h4lo-void/bageo-call`。

## 錯誤

| 情況 | 狀態 | 內容 |
|---|---|---|
| 沒帶密碼或密碼錯 | 401 | `{"error":"unauthorized","code":"unauthorized","hint":"pass ?token= or Authorization: Bearer"}` |
| 參數不對 | 400 | `{"ok":false,"code":"…","error":"…"}` |
| 控制台還沒設密碼、請求來自別的裝置 | 403 | `need_password` |

`code` 是控制台用來翻譯的代碼。`error` 是程式自己的說明。

## 健康狀態

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/health` | 沒帶密碼、也不是這台電腦時，只回 `ok`、`version`、`build`。帶了密碼，或請求來自這台電腦，才給完整內容。 |
| GET | `/calls/api/health` | 控制台讀的完整內容，一樣要密碼。 |

完整內容欄位很多，含舊路徑留下的欄位。不認得的請忽略，不要當成現在的功能。

## 頁面與登入

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/` | 控制台。 |
| GET | `/calls/mobile`、`/calls/mobile/` | 手機版控制台。 |
| GET | `/calls/i18n/{file}` | 切語言時才抓的文字檔。內建九語以外的，用到才有。 |
| GET | `/calls/manifest.webmanifest`、`/icon-192.png`、`/icon-512.png`、`/apple-touch-icon.png`、`/favicon.ico` | 加到主畫面用的圖示與清單。 |
| GET | `/` | 手機連線的入口，不是控制台。 |
| GET | `/index` | 轉到控制台。 |
| GET | `/favicon.ico` | 圖示。 |
| GET | `/calls/api/auth-status` | 有沒有設密碼、這次請求算不算已登入、要不要顯示第一次設密碼。 |
| POST | `/calls/api/initial-password` | 設第一組密碼。只能從這台電腦。已有密碼時要帶那組密碼。 |
| POST | `/calls/api/login` | 用密碼換登入 cookie。 |
| POST | `/calls/api/logout` | 登出這一次。 |
| POST | `/calls/api/logout-all` | 登出所有登入。要帶密碼本身，cookie 不夠。 |

新密碼至少 8 個字元。

## 通話

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/list` | 通話清單。可篩 `status`、`serial`、`caller`、`q`、`has_voicemail`、`has_transcript`，分頁用 `limit`、`offset`。不帶 `limit` 就是整份。 |
| GET | `/calls/api/stats` | 數量統計。 |
| GET | `/calls/api/live` | 正在進行的通話。 |
| GET | `/calls/api/call/{id}` | 一筆通話。 |
| DELETE | `/calls/api/call/{id}` | 刪除這一筆。 |
| POST | `/calls/api/calls/clear` | 清空通話紀錄。 |
| GET | `/calls/api/export.csv` | 匯出 CSV。 |
| GET | `/calls/api/call/{id}/event.ics` | 這一筆裡的行程，下載 `.ics`。 |
| POST | `/calls/api/call/{id}/scam-feedback` | 標這一筆是不是推銷或詐騙。 |
| GET、POST | `/calls/api/call/{id}/translate` | 讀或產生逐字稿翻譯。 |
| GET | `/calls/api/call/{id}/live` | 這一筆的即時內容。 |
| POST | `/calls/api/call/{id}/live/translate` | 即時翻譯。 |
| GET | `/calls/api/audio/{id}` | 整通錄音。新的是 FLAC，舊的是 WAV。 |
| GET | `/calls/api/audio/{id}/listen` | 聽的那一軌（AI 說話時對方音量會壓低）。 |
| GET | `/calls/api/audio/{id}/tts` | 只有 AI 的聲音。 |
| GET | `/calls/api/audio/{id}/remote` | 只有對方的聲音。 |
| GET | `/calls/api/audio/{id}/vm` | 語音留言那一段。沒有就 404。 |

對方沒聽到的字在 `dialogue_unheard`。只有控制台用灰字顯示，其他地方不當成已說出口的話。

## 設定

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/settings` | 現在生效的設定。金鑰會遮掉。 |
| PUT | `/calls/api/settings` | 送一個 JSON 物件，只改你帶的欄位。改了不用重新啟動。 |
| GET | `/calls/api/packs/regions` | 地區清單，給設定頁用。 |

欄位名稱在 `crates/agent/src/settings_store.rs`。畫面上的說明見 [設定參考](SETTINGS.md)。

通話模型是 `gemini-4-live`。存檔裡的 `gemini-3.8-live` 和 `gemini-3.8-live-extended-thinking` 會自動改成這個；再送舊名字也會改過去。拖延用的模型留空，就跟這通電話用同一個。

## 語音

沒有「下載語音包」。下面三條不提供：`/calls/api/voices/download`、`/calls/api/voices/import`、`/calls/api/voices/delete`。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/preview` | 試聽。查詢可帶 `voice`、`ambience`、`level`（1 低、2 中、3 高）、`lang`、`clip=reject`（拒接語音）。 |

試聽有現成的就直接播。沒有就按按鈕，用你自己的 Gemini 金鑰做一次，之後留著用。`regen=true` 會再做一次，不拿快取。

拒接語音可以自己輸入一句文字。留空就用內建那句，所有 SIM 共用。

聲音選單只列當地推薦的幾個。其他用搜尋框找。選了粵語聲音，或地區選「香港／澳門（粵語）」，通話才優先講粵語。埃及阿拉伯語、爪哇語、瑞士德語的聲音會標在選單上，用法見 [架構](ARCHITECTURE.md#語言)。

背景音試聽走同一條 `preview`。種類見 [背景音](#背景音)。

## 通知與簡訊

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| POST | `/calls/api/notify/test` | 發一則測試通知。 |
| POST | `/calls/api/notify/send` | 發一則你寫的通知。 |
| GET | `/calls/api/notify/recent` | 最近發出的通知。 |
| GET、POST | `/calls/api/quick-action` | 通知裡的一鍵動作。GET 只顯示會做什麼；POST 才執行。通知裡的連結只能用一次；帶密碼可以重複開。 |
| POST | `/calls/api/control/inbound` | 通知服務把一句話送進來，當成聊天室指令。要帶控制台密碼；MCP 開著時，MCP 的 Token 只能做 MCP 允許的事。空的 `text` 回 400 `empty_text`。 |

簡訊路由只在 Bageo 負責簡訊時才掛上（手機 App 自己的簡訊不會有這些）：

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/sms` | 簡訊清單。 |
| POST | `/calls/api/sms/clear` | 清空。 |
| POST | `/calls/api/sms/hook-status` | 簡訊轉發工具回報一支手機現在怎麼轉。 |
| GET | `/calls/api/sms/threads` | 依號碼分組。 |
| GET、DELETE | `/calls/api/sms/thread` | 讀或刪一組對話。 |
| POST | `/calls/api/sms/thread/read` | 標成已讀。 |
| POST | `/calls/api/sms/send` | 經手機發出。 |
| POST | `/calls/api/sms/{id}/retry` | 重送失敗的那則。 |
| DELETE | `/calls/api/sms/{id}` | 刪一則。 |

轉發工具的說明在 [tools/sms_forward](../../tools/sms_forward/README.md)（英文）。你自己的 webhook 會收到的 JSON，見 [通知](NOTIFICATIONS.md)。

## 手機

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/devices` | 連上的手機。`mode` 是 `ai`（AI 接聽）或 `normal`（一般手機）。 |
| DELETE | `/calls/api/devices/{serial}` | 移除離線的舊手機。 |
| POST | `/calls/api/devices/{serial}/mode` | 切換。Body 必須是 `{"mode":"ai"}` 或 `{"mode":"normal"}`。 |
| POST | `/calls/api/devices/{serial}/audio-problem` | 標這支手機聲音有問題。 |
| POST | `/calls/api/devices/{serial}/audio-heard` | 標聲音已恢復。 |
| PUT | `/calls/api/devices/{serial}/sim-number` | 手動填這張 SIM 的門號。 |
| POST | `/calls/api/phone-pairing/renew` | 換一組手機配對金鑰。 |
| POST | `/calls/api/phone-pairing/code` | 產生 6 位數配對碼。 |
| GET | `/calls/api/phone-pairing/code` | 這組碼還有沒有用。 |

手機自己來配對（不用控制台密碼）走這三條，不在 `/calls` 底下：

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| POST | `/api/phone-pairing/v2/start` | 開始配對。 |
| POST | `/api/phone-pairing/v2/finish` | 完成配對，換配對金鑰。 |
| POST | `/api/phone-pairing/claim` | 舊版 App 的配對。 |

一般手機怎麼切，見 [手機](PHONE.md)。

## 待處理事項

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/tasks` | 等你決定的事項。 |
| POST | `/calls/api/tasks/{id}/confirm` | 同意。要 `Content-Type: application/json`。 |
| POST | `/calls/api/tasks/{id}/ignore` | 不同意。 |
| GET | `/calls/api/tasks/{id}/event.ics` | 下載這一筆的行事曆檔。通知裡的連結帶的是這一個檔的金鑰，不是控制台密碼。 |
| POST | `/calls/api/appointments/{id}/retry-sms` | 同意之後的簡訊沒送出，再試一次。 |

同意之前什麼都不算數。只有第一個決定有效。

## AI 代打

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/errands` | 代打清單。 |
| POST | `/calls/api/errands` | 新增一筆。 |
| POST | `/calls/api/errands/preflight` | 撥出前檢查還缺什麼。不撥號。 |
| GET | `/calls/api/errands/lines` | 可以選的手機與 SIM。 |
| DELETE | `/calls/api/errands/{id}` | 刪除紀錄。 |
| POST | `/calls/api/errands/{id}/cancel` | 取消還沒打完的。 |
| POST | `/calls/api/errands/{id}/schedule` | 改撥出時間。 |
| POST | `/calls/api/errands/{id}/retry` | 再打一次。 |
| GET | `/calls/api/errands/{id}/live` | 通話中的即時內容。 |
| POST | `/calls/api/errands/{id}/say` | 通話中交代 AI 一句話，由它用自己的話轉述。 |

緊急電話、短碼、加值付費號碼不撥。選的 SIM 和號碼不同國家時，要先確認才撥。

通話中 AI 可以問主人（`ask_owner`）。問題出現在控制台；你開了可下指令的聊天室時，也會送到那些聊天室。最多等 40 秒，一通最多問 5 次。沒問到，AI 不能自己挑一個答案，改把選項記下來收尾。

指定時間的代打可以「撥到通」：`grab_minutes` 是 1 到 120 的整數。沒帶時間就不能設這個分鐘數。

## 聯絡人

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET、POST | `/calls/api/contacts` | 清單，或新增一筆。 |
| PUT、DELETE | `/calls/api/contacts/{id}` | 修改或刪除。 |
| POST | `/calls/api/contacts/block` | 把這個號碼放進黑名單。 |
| POST | `/calls/api/contacts/batch` | 一次改多筆。 |
| POST | `/calls/api/contacts/import` | 匯入。Body 是檔案，另外帶 `X-Filename`。vCard、CSV、TSV、純文字、`.xlsx`、`.docx` 在你的電腦上讀。PDF 和圖片讀不出人時，才送到 Gemini。 |
| GET | `/calls/api/contacts/export.vcf` | 匯出 vCard。 |

## 備份與還原

十二條路由對應控制台的「備份與還原」。檔案只留在你的電腦。每個會改資料的 `POST` 要 `Content-Type: application/json`，`import` 除外（body 是檔案，帶 `X-Filename`）。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/backup` | 現在的備份狀態。 |
| POST | `/calls/api/backup/run` | 立刻備份一次。 |
| POST | `/calls/api/backup/export` | 匯出勾選的項目。 |
| POST | `/calls/api/backup/file-ticket` | 換一個下載碼。網址裡沒有密碼。 |
| GET | `/calls/api/backup/download/{ticket}` | 用下載碼取檔。 |
| POST | `/calls/api/backup/import` | 上傳一個備份，先看裡面有什麼。 |
| POST | `/calls/api/backup/restore` | 還原已上傳的檔。 |
| POST | `/calls/api/backup/delete` | 刪一份備份。 |
| POST | `/calls/api/backup/apply` | 套用預覽過的還原。 |
| POST | `/calls/api/backup/discard` | 放棄這次預覽。 |
| POST | `/calls/api/backup/unlock` | 用密碼打開加密檔（`.bageo`）。 |
| POST | `/calls/api/backup/open-folder` | 在這台電腦上打開備份資料夾。 |

沒設控制台密碼時，只能在執行 Bageo 的這台電腦上下載。

## 當地資料

提示詞和通話資料在內建的 `bageo-core.vpk`。設定裡的「檢查更新」頁不會自己連網；按「檢查資料更新」才下載 `bageo-update.vpk`。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/packs/update` | 現在用的資料比 GitHub 上的新還是舊。沒網路回 `offline`。 |
| POST | `/calls/api/packs/update` | 下載並安裝較新的 `bageo-update.vpk`。下一通電話才用；正在打的那通保持原樣。 |
| POST | `/calls/api/packs/restore` | 「還原成內建版本」。 |
| POST | `/calls/api/packs/bageo-check` | 查有沒有新版 Bageo。只查，不安裝。 |
| GET | `/calls/api/extras` | 可下載的額外語言。 |
| POST | `/calls/api/extras/download` | 下載一種語言（`lang-<code>.json.gz`）。用到才需要。 |
| POST | `/calls/api/extras/delete` | 刪掉已下載的語言包。 |
| GET | `/calls/extras/art/{file}` | 地區插圖。全部已內建，這條給頁面讀。 |
| GET | `/calls/i18n/desktop/{file}` | 桌面小程式的文字。 |

索引必須有簽章。位址寫死在程式裡，設定改不了。舊版下載的 `bageo-pack.json`、`bageo-locales.json.gz`、`bageo-scams.json.gz`、`bageo-prompts.json.gz` 不再讀取；「還原成內建版本」會一併刪掉。

## 背景音

內建 12 種：`office`、`home`、`street`、`hospital`、`ambulance`、`typhoon`、`storm`、`construction`、`mrt`、`nightmarket`、`firecrackers`、`car`。也可以上傳自己的。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/ambience` | 清單，含你上傳的。 |
| POST | `/calls/api/ambience/upload` | 上傳一段背景音。 |
| POST | `/calls/api/ambience/delete` | 刪除你上傳的。 |

試聽用 [語音](#語音) 的 `preview`，`ambience` 填種類或 `user-<id>`，`voice=none` 只聽背景。

## 手機這一端

手機用 WebSocket 跟 Bageo 說話，不做決定。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/ws` | 升級成 WebSocket。USB 時手機連 `ws://127.0.0.1:8765/`，由 `adb reverse` 轉過來。Wi-Fi 配對後走 `PHONE_WIFI_PORT`（預設比 `AGENT_PORT` 大 1，也就是 `8788`）。 |

一條是控制連線（來電、`answer_plan`、`place_call`、發簡訊）。通話中再開一條媒體連線，送 16 kHz PCM。不認得的欄位雙方都忽略。

逐則訊息見 [android/README.md](../../android/README.md)（英文）。任何會講這個協定的程式都能代替手機。

## 舊路徑

`POST /v1/turn`、`GET /v1/transfer`、`POST /v1/transfer` 還掛著。那是以前的選單式路徑，不是現在 AI 接電話用的。不要對新的整合用它們。

## MCP

`POST /mcp` 是另一個入口，預設關閉，Token 跟控制台密碼分開。見 [MCP](MCP.md)。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
