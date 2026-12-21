# API 參考

這一頁給要寫程式來操作 Bageo 的人。版本看 `GET /health` 的 `version`。

控制台在 `http://192.168.1.20:8787/calls/`。埠是 `AGENT_PORT`，預設 `8787`。沒設 `AGENT_HOST` 時，能開的話也聽 80 埠（`http://bageo.local/`）。下面的路徑都掛在同一支程式上。不認得的 JSON 欄位請忽略。

通話怎麼走見 [架構](ARCHITECTURE.md)。讓別的 AI 代理來用，見 [MCP](MCP.md)。

## 時間

| 哪裡 | 格式 |
|---|---|
| 通話紀錄的 `started_at`、`ended_at` | UTC，RFC 3339，例如 `2026-11-14T07:02:11Z` |
| 行程預約的 `start`、`end` | 當地時間，`YYYY-MM-DDTHH:MM` |
| AI 代打的 `scheduled_at` | 帶時差的當地時間，例如 `2026-11-15T19:00:00+08:00` |

## 怎麼呼叫

控制台有密碼時，`/calls/api/…` 要帶密碼，三種寫法都可以：

- 標頭 `Authorization: Bearer <密碼>`
- 標頭 `X-Calls-Token: <密碼>`
- 查詢參數 `?token=<密碼>`

`POST /calls/api/login` 會設登入 cookie：一般 HTTP 是 `bageo_session`（`Path=/calls`），HTTPS 是 `__Host-bageo_session`（`Secure`，`Path=/`）。有效 30 天。用 cookie 改東西還要帶 `X-Bageo-Console: 1`。改密碼、金鑰、通知要送到哪、`backup_dir`、匯出含金鑰的備份、`POST /calls/api/backup/file-ticket`、`POST /calls/api/logout-all`、刪除資料（`DELETE /calls/api/call/{id}`、`POST /calls/api/calls/clear`、`DELETE /calls/api/sms/{id}`、`DELETE /calls/api/sms/thread`、`POST /calls/api/sms/clear`、`POST /calls/api/backup/delete`），cookie 不夠，請求上要再帶密碼本身，否則 403 `current_password`。

沒設密碼時，別的裝置進不了控制台（API 回 403 `need_password`）。在執行 Bageo 的這台電腦上會要求先設第一組密碼（403 `set_password`）。

會改資料的 `POST`／`PUT`，`Content-Type` 必須是 `application/json`（檔案本體的匯入除外）。這樣同一個網路上的其他網頁不能用表單代你送出。

經過反向代理時，請照原樣送出瀏覽器的 `Host`，或送 `X-Forwarded-Host`，否則登入 cookie 改東西會一直被要求再輸入密碼。代理要送 `X-Forwarded-For`；走 HTTPS 再加 `X-Forwarded-Proto`。

```bash
curl -s -H "Authorization: Bearer 你的密碼" \
  http://192.168.1.20:8787/calls/api/list
```

每個回應都帶 `X-Bageo-Source: h4lo-void/bageo-call`。

## 錯誤

錯誤多半是 `{ok: false, code, error}`。請讀 `code`。兩組例外：切換手機模式回 `{ok, mode, error_code}`；AI 代打的 `error` 和 `code` 放同一個代碼。

| HTTP | 什麼時候 | 常見的 `code` |
|---|---|---|
| 400 | 不是 JSON、沒帶 `Content-Type: application/json`、欄位不對 | `bad_request`、`invalid_id`、`missing_field`、`no_key`、`unknown_voice`、`unknown_background`、代打的代碼 |
| 401 | 沒帶密碼或密碼錯 | `unauthorized`。內容是 `{"error":"unauthorized","code":"unauthorized","hint":"pass ?token= or Authorization: Bearer"}` |
| 403 | 還沒設密碼、只有 cookie、設定碼錯 | `set_password`、`need_password`、`current_password`、`wrong_setup_code` |
| 404 | 找不到這筆 | `not_found`、`task_not_found`、`contact_not_found`、`no_audio`、`no_calendar`、`background_missing` |
| 409 | 跟現況衝突 | `contact_exists`、`call_in_progress`、`sms_not_retryable`、`device_online`、`not_made` |
| 413、415 | 匯入太大或不認得 | `file_too_large`、`too_many_rows`、`unsupported_file` |
| 500 | 寫不進自己的檔 | `save_failed`、`contacts_save_failed`、`import_failed` |
| 502 | 通知或 Gemini 失敗 | `auth_failed`、`network_error`、`ai_failed`、`preview_failed` |

## 健康狀態

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/health` | 沒帶密碼只回 `ok`、`version`、`build`。有設密碼時，一定要帶密碼才給完整內容，這台電腦也一樣。還沒設密碼時，只有手機 App 裡的控制台看得到完整內容。 |
| GET | `/calls/api/health` | 控制台讀的完整內容，一樣要密碼。 |

完整內容欄位很多，含舊路徑留下的欄位。不認得的請忽略，不要當成現在的功能。

## 頁面與登入

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/` | 控制台。 |
| GET | `/calls/mobile`、`/calls/mobile/` | 手機版控制台。 |
| GET | `/calls/i18n/{file}` | 切語言時才抓的文字檔。內建九語以外的，用到才有。 |
| GET | `/calls/manifest.webmanifest`、`/icon-192.png`、`/icon-512.png`、`/apple-touch-icon.png`、`/favicon.ico` | 加到主畫面用的圖示與清單。 |
| GET | `/` | 手機的 WebSocket 入口。瀏覽器開會轉到 `/calls/`。 |
| GET | `/index` | 轉到控制台。 |
| GET | `/favicon.ico` | 圖示。 |
| GET | `/calls/api/auth-status` | `{ok, password_set, authenticated, prompt_initial, language}`。還沒設密碼時 `prompt_initial` 為 true。 |
| POST | `/calls/api/initial-password` | 設第一組密碼。只能從這台電腦。Body：`{"password","setup_code"}`。設定碼在資料資料夾的 `console-setup-code.txt`（Bageo Status 會讀）。錯 5 次換一組，一小時最多換 3 次。已有密碼時要帶那組密碼。少了碼回 `wrong_setup_code`。 |
| POST | `/calls/api/login` | Body `{}`，密碼放在標頭。回登入 cookie。 |
| POST | `/calls/api/logout` | 登出這一次。 |
| POST | `/calls/api/logout-all` | 登出所有登入。要帶密碼本身。 |

新密碼至少 8 個字元，否則 400 `password_too_short`。不能把最後一組密碼清掉，否則 `password_required`。

## 通話

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/list` | 通話清單。可篩 `status`、`serial`、`caller`、`q`、`has_voicemail`、`has_transcript`，分頁用 `limit`、`offset`。不帶 `limit` 就是整份。回 `{ok, calls, total, limit, offset, tasks_by_call, contacts_by_number}`。 |
| GET | `/calls/api/stats` | `{ok, stats: {total, today, voicemails, blocked}}`。 |
| GET | `/calls/api/live` | `{ok, count, calls, contacts_by_number, control_idle_clients, control_idle_serials, normal_mode_serials}`。`contacts_by_number` 是來電者為聯絡人時的名字。 |
| GET | `/calls/api/call/{id}` | `{ok, call, notes, contact, calendar_link, calendar_links, scam_names}`。`notes` 是通話原文，給模型用的遮罩版不回傳。沒有這筆回 `not_found`。 |
| DELETE | `/calls/api/call/{id}` | 刪除已結束的一筆。還在進行回 409 `call_in_progress`。回 `{ok, id, tasks_deleted}`。 |
| POST | `/calls/api/calls/clear` | 清空已結束的紀錄。回 `{ok, deleted, tasks_deleted}`。 |
| GET | `/calls/api/export.csv` | 匯出 CSV。查詢同 `list`。 |
| GET | `/calls/api/call/{id}/event.ics` | 這一筆的行事曆檔。沒有行程回 404 `no_calendar`。 |
| POST | `/calls/api/call/{id}/scam-feedback` | Body `{"verdict":"scam"\|"sales"\|"safe"}`，可再帶 `typology`。錯的回 `invalid_verdict` 或 `invalid_typology`。 |
| POST | `/calls/api/call/{id}/label-dismiss` | 關掉這一通的短標籤。Body `{"tag":"scam"\|"sales"\|"stall_list"}`。較輕的關掉就保持關掉；後來判成詐騙再出現一次。現在沒有標籤回 `not_live`。 |
| GET | `/calls/api/call/{id}/translate` | 讀還沒翻的逐字稿行。不送模型。 |
| POST | `/calls/api/call/{id}/translate` | 產生逐字稿翻譯。空 body 或 `{}` 由摘要服務翻；代打的通話一律不送，回 409 `errand_no_service`（請在手機上翻，或看原文）。`{"lines":[{"i","text"}]}` 存手機自己翻好的，代打也可以，不經過模型。沒有要翻的回 `source: "none"`；摘要服務失敗回 503 `translate_unavailable`。 |
| GET | `/calls/api/call/{id}/live` | 這一筆的即時內容。 |
| POST | `/calls/api/call/{id}/live/translate` | 由摘要服務即時翻譯。Body `{"lines":[{"i","text"}]}`。代打的通話不送，回 409 `errand_no_service`：手機自己翻，不能翻就顯示原文。摘要服務失敗回 503 `translate_unavailable`。 |
| GET | `/calls/api/audio/{id}` | 整通錄音。新的是 FLAC，舊的是 WAV。沒有回 404 `no_audio`。 |
| GET | `/calls/api/audio/{id}/listen` | 聽的那一軌（AI 說話時對方音量會壓低）。 |
| GET | `/calls/api/audio/{id}/tts` | 只有 AI 的聲音。 |
| GET | `/calls/api/audio/{id}/remote` | 只有對方的聲音。 |
| GET | `/calls/api/audio/{id}/vm` | 語音留言那一段。沒有就 404。 |

`call` 裡常用的欄位：`id`、`serial`、`caller_id`、`started_at`、`ended_at`、`duration_ms`、`status`（`ringing`、`active`、`ended`）、`events`、`summary`、`ended_by`（`remote`、`bageo`、`unknown`）、`ended_why`（`wrap_up`、`time_limit`、`rejected`、`ai_fail` 等）、`sim_country`、`sim_sub_id`。判定是推銷或詐騙時有 `scam`：`kind`、`typology`、`source`、`released`。

`notes` 在摘要寫好之後才有：`summary`、`dialogue`、`dialogue_translations`（跟逐字稿一行對一筆）、`dialogue_unheard`（對方沒聽到的字；只有控制台用灰字顯示）、`calendar`、`appointment`。

## 設定

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/settings` | `{ok, settings, storage_path, console_url, console_ip_url, …}`。金鑰會遮掉，並附 `<name>_set`。 |
| PUT | `/calls/api/settings` | 送一個 JSON 物件，只改你帶的欄位。改了不用重新啟動。沒帶或空字串的金鑰保留原值；`"<欄位>_clear": true` 才清空。`notify_channels` 是整組取代：沒列出來的管道會被刪掉。 |
| GET | `/calls/api/packs/regions` | 地區清單，給設定頁用。 |

欄位名稱在 `crates/agent/src/settings_store.rs`。畫面上的說明見 [設定參考](SETTINGS.md)。

通話模型是 `gemini-4-live`。存檔裡的 `gemini-3.8-live` 和 `gemini-3.8-live-extended-thinking` 會自動改成這個；再送舊名字也會改過去。`gemini_stall_model` 留空，拖延時就跟這通電話用同一個模型。

## 語音

聲音選單只列當地推薦的幾個，其他用搜尋框找。沒有整包可下載。以前下載過的，啟動時會清掉。控制台的其他語言仍可下載，跟聲音無關。

試聽有現成的就直接播，不連網。還沒有的，查詢要帶 `make=true`（也收 `make=1`）才會用你的 Gemini 金鑰做一次，之後留著用。沒帶 `make`，或帶 `false`、`0`，就不連 Gemini。

自訂拒接句只用於黑名單和拒接未顯示號碼，所有 SIM 共用。設定欄 `reject_text` 留空表示用內建那句；存檔時會清掉看不見的字，最多 200 個字。留空、做不成或沒有金鑰，用內建那句。AI 接不了時也播內建那句，不用你寫的那句。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/preview` | 試聽，回一段音檔。查詢可帶 `voice`（或 `none` 只聽背景）、`ambience`、`level`（1 低、2 中、3 高）、`lang`、`clip=reject`（拒接語音）、`text`（`clip=reject` 時這次要念的字；沒帶用已存的，空的用內建那句）、`make`（`true` 或 `1` 才製作）。沒帶的其他欄用已存的設定。還沒做過回 409 `not_made`。沒有金鑰回 400 `no_key`。不認得的聲音回 400 `unknown_voice`，不認得的背景回 400 `unknown_background`，背景檔沒載入回 404 `background_missing`，做不出來回 502 `preview_failed`。 |
| GET | `/calls/api/reject-words` | 查已存的自訂拒接句。只看本機，不連網，也不會開始製作。回應的 `status` 是 `empty`（沒寫）、`not_made`（尚未製作）、`making`（製作中）、`ready`（已做好）、`failed`（製作失敗）或 `no_key`（缺少金鑰）。 |
| POST | `/calls/api/reject-words` | 要求製作已存的自訂拒接句。要帶 `Content-Type: application/json`，否則 400 `bad_request`。有文字和金鑰，且目前既沒有成品也沒有在製作，才會排入。回應格式和 GET 相同。 |

選了粵語聲音，或地區選「香港／澳門（粵語）」，通話才優先講粵語。埃及阿拉伯語、爪哇語、瑞士德語的聲音會標在選單上，用法見 [架構](ARCHITECTURE.md#語言)。

背景音試聽走同一條。種類見 [背景音](#背景音)。

## 通知

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| POST | `/calls/api/notify/test` | Body `{"channel":{kind, url, token, target, id?}}`。200 `{ok:true}`。不認得的管道 400 `unknown_channel`。送失敗 502，`code` 如 `missing_field`、`auth_failed`、`network_error`，`field` 指出哪一欄。 |
| POST | `/calls/api/notify/send` | Body `{"title","body"}`。`body` 空白回 `empty_body`。有一個管道接受就 `{ok:true}`。可再帶 `"kind":"sms"` 把簡訊存進控制台。 |
| GET | `/calls/api/notify/recent` | `?after=<id>`。回 `{ok, last_id, events}`。只留記憶體裡最近的幾十筆。 |
| GET、POST | `/calls/api/quick-action` | 通知裡的一鍵動作。查詢有 `act`（`confirm`、`ignore`、`block`、`stall`、`white`）、`target`、`sig`。GET 只顯示會做什麼；POST 才執行。連結只能用一次，約 7 天失效。帶密碼可以重複開。 |
| POST | `/calls/api/control/inbound` | Body `{"text","channel_id","sender_id","reply","token"}`。空的 `text` 回 400 `empty_text`。要帶控制台密碼；MCP 開著時，MCP 的 Token 只能做 MCP 允許的事。回 `{ok, text, buttons, pushed}`。 |

你自己的 webhook 會收到的 JSON，見 [通知](NOTIFICATIONS.md)。

簡訊路由只在 Bageo 負責簡訊時才掛上（手機 App 自己的簡訊不會有這些）：

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/sms` | `{ok, total, retention_days, has_more, messages}`。可帶 `q`、`before`、`limit`（1–200，預設 50）。 |
| POST | `/calls/api/sms/clear` | `{ok, removed}`。 |
| POST | `/calls/api/sms/hook-status` | Body 要有 `serial` 和 `state`（`live`、`unlocked`、`off`）。缺了或 `state` 不認得回 `bad_report`。 |
| GET | `/calls/api/sms/threads` | 依號碼分組。回 `threads` 和可用來傳的 `lines`。 |
| GET、DELETE | `/calls/api/sms/thread` | 查詢 `number` 或 `key`。刪除回 `{ok, removed}`。 |
| POST | `/calls/api/sms/thread/read` | Body `{"up_to":<id>}` 或 `{}`。回 `{ok, marked}`。 |
| POST | `/calls/api/sms/send` | Body 必填 `to`、`text`（1–500 字）、`serial`、`sub_id`。錯的號碼 `bad_number`，錯的卡 `bad_line`，空的字 `bad_text`。 |
| POST | `/calls/api/sms/{id}/retry` | 只重送 `failed` 或 `timeout`。其他回 409 `not_retryable`。 |
| DELETE | `/calls/api/sms/{id}` | `{ok:true}`。找不到 404 `not_found`。 |

轉發工具的說明在 [tools/sms_forward](../../tools/sms_forward/README.md)（英文）。

## 手機

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/devices` | 連上的手機。`mode` 是 `ai`（AI 接聽）或 `normal`（一般手機）。 |
| DELETE | `/calls/api/devices/{serial}` | 移除離線的舊手機。還在線上或通話中會拒絕。 |
| POST | `/calls/api/devices/{serial}/mode` | Body 必須是 `{"mode":"ai"}` 或 `{"mode":"normal"}`。回 `{ok, mode, error_code}`。常見的 `error_code`：`bad_request`、`invalid_mode`、`offline`、`unsupported`、`in_call`、`busy`、`no_root`、`timeout`；手機自己回報的失敗（例如 `save_failed`、`dialer_failed`）也會原樣出現在這裡。 |
| POST | `/calls/api/devices/{serial}/audio-problem` | Body 要是 JSON（可以是 `{}`）。成功 `{ok, audio_fit:"problem"}`。409 `offline` 或 `unsupported`。 |
| POST | `/calls/api/devices/{serial}/audio-heard` | 標聲音已恢復。 |
| PUT | `/calls/api/devices/{serial}/sim-number` | 手動填這張 SIM 的門號。 |
| POST | `/calls/api/phone-pairing/renew` | 換一組手機配對金鑰。 |
| POST | `/calls/api/phone-pairing/code` | 產生 6 位數配對碼。 |
| GET | `/calls/api/phone-pairing/code` | 這組碼還有沒有用。 |

手機自己來配對（不用控制台密碼）走這三條。控制台入口埠和 Wi-Fi 入口埠（`PHONE_WIFI_PORT`，預設 `8788`）都能用：

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| POST | `/api/phone-pairing/v2/start` | Body `{"pA":"<hex>"}`，P-256 的點。成功 `{ok, session, pB}`。要走 TLS。沒開 Wi-Fi 配對回 `phone_wifi_off`。 |
| POST | `/api/phone-pairing/v2/finish` | Body `{"session","cA"}`。成功才回 `token`、`link_key`、`path`（`/ws`）。手機要先核對 `cB`。 |
| POST | `/api/phone-pairing/claim` | 舊版 App 的配對。 |

配對失敗的代碼：`too_many_tries`（429）、`no_code`、`wrong_code`、`no_session`（403）、`unavailable`（503）、`tls_required`、`tls_unavailable`。

一般手機怎麼切，見 [手機](PHONE.md)。

## 行程預約與任務

同意之前什麼都不算數。只有第一個決定有效。

預約物件常見欄位：`start`、`end`（當地時間）、`title`、`caller_name`、`status`（`pending`、`confirmed`、`declined`）、`reply`（`sms`、`call`、`none`）、`sms`、`call`、`call_lang`、`tag`。

`sms`：`sent`，或沒送出的原因（`offline`、`old_app`、`timeout`、`no_number` 等）。`call`：`queued`、`dialing`、`answered`、`no_answer`，或沒撥出的原因（`no_phone`、`not_callable` 等）。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/tasks` | `{ok, tasks}`，最新在前。每筆可有 `calendar_links`、`reply`（這位來電者能不能收簡訊、能不能回電）、`contact_name`。 |
| POST | `/calls/api/tasks/{id}/confirm` | **同意**。Body 空的、`{}`，或 `{"reply":"sms"\|"call"\|"none"}`。回 `{ok, task, message}`。 |
| POST | `/calls/api/tasks/{id}/ignore` | **不同意**。Body 和回應跟同意一樣。 |
| GET | `/calls/api/tasks/{id}/event.ics` | 下載這一筆的行事曆檔。沒有預約回 404 `no_calendar`。通知裡的 `?k=` 只能開這一個檔。 |
| POST | `/calls/api/appointments/{id}/retry-sms` | Body 空的、`{}`，或 `{"serial"}` 換一支手機。已送出或不能送回 409 `sms_not_retryable`。 |

## AI 代打

`POST /calls/api/errands` 的 body：

| 欄位 | 要不要 | 意思 |
|---|---|---|
| `number` 或 `contact_id` | 必填其一 | 要打的號碼，或聯絡人 id。 |
| `task` | 必填 | 交辦，最多 1,000 字。空的回 `no_task`，太長回 `task_too_long`。 |
| `name` | 可空 | 顯示名稱，最多 80 字。 |
| `identity` | 可空 | `assistant` 或 `owner`。其他值用設定裡的。 |
| `serial`、`sub_id` | 可空；指定時間時必填 | 要用的手機和 SIM。指定時間卻沒給回 `need_line`。 |
| `scheduled_at` | 可空 | 稍後撥，最多 60 天。格式不對回 `bad_time`。 |
| `redial` 或 `grab` | 可空 | 立刻打的代打預設不重撥。指定時間的預設打開「撥到通」。 |
| `grab_min` | 可空 | 「撥到通」要打幾分鐘。1 到 120 的整數，預設 30。其他值回 `bad_grab_min`。立刻打的代打帶 `redial:true` 也能設。MCP 和聊天室的名字是 `grab_minutes`，而且只能跟指定時間一起用。 |
| `abroad_ok` | 可空 | 跨國撥號已確認。沒確認回 `sim_other_country`。 |
| `answers` | 可空 | 撥出前補問的答案。原本的代打只收原本的鍵（和 `note`），其他鍵丟掉。走清單時鍵是全部項目代碼。只給這一筆的值（地址、生日、醫療類的證件號）只存在這一筆，不寫進設定，也不進 `note`、摘要、通知、log。走清單時，這類值超過 80 個字（以看到的字算，不切在組合字中間）回 `answer_too_long`，不會截掉尾端。原本的代打照舊把 `address` 截到 80 個字元。 |
| `legacy` | 可空 | `true` 時走原本的代打，在判斷種類之前就決定。交辦寫了訂位、同時帶了 `spec`，也不建清單。沒帶這個欄位的舊客戶端行為不變。 |
| `spec` | 可空 | `place.action`，例如 `restaurant.book`。隱藏設定 `errand_checklist` 沒開任何種類時不讀這個欄位，照原本的代打。`null` 或空字串視同沒帶；前後空白先去掉，再算長度。不是字串、去掉空白後超過 64 字、或不是已知種類回 `bad_spec`。投訴或帳戶類（含關戶、重設密碼）的交辦不建清單，照原本的代打，不回錯。交辦明確寫了別的店家類別或別的動作（例如選 `clinic.book` 卻寫「幫我訂餐廳」，選 `restaurant.book` 卻寫「幫我問營業時間」）回 `spec_mismatch`；交辦沒有動作字眼、或同時有兩種動作時，照這個欄位。取消或改期沒有原單號（`reference_no`、`booking_ref`）或明確標成原本訂的時間（例如「原本訂明晚七點」「was booked for 7pm」「7時に予約していた」）回 `need_reference`；只有新時間、或「原本想訂」不算。答案裡的原時間要讀得出日期或時間、單號要像單號，`unknown` 這類不算。沒帶這個欄位、由交辦自動判斷出的改期或取消沒有原約時不回錯，照原本的代打。 |
| `follow_up_of` | 可空 | 接上一筆再打。找不到回 `not_found`。 |

其他常見錯誤：`no_number`、`bad_number`、`no_phone`、`sim_unknown`、`line_taken`、`line_reserved`、`bad_spec`、`spec_mismatch`、`need_reference`、`model_unreachable`。緊急電話、短碼、加值付費號碼不撥。

判斷種類時連不到模型（連線失敗、逾時、HTTP 錯誤含 429 與 5xx、或回應不是 JSON）回 `model_unreachable`（HTTP 503）：不建立代打、不撥號，請稍後再試。模型有回應但判斷不出（被擋、沒有候選、文字是空的、或文字裡沒有 JSON），或選不到開放清單上的種類，或交辦是帳戶、投訴，仍照原本的代打。清單沒開、或沒有設定 Gemini 金鑰時不呼叫模型。

有 `checklist` 時：

| 欄位 | 意思 |
|---|---|
| `spec` | `place.action`，例如 `restaurant.book`。 |
| `sure` | 取消或改期為 `false`，請主人確認種類。模型選到開放清單上的其他種類為 `true`。 |
| `label` | 主人語言的種類，例如 `餐廳・訂位`。 |
| `choices` | 可改的 `{spec, label}`。 |
| `confirm` | 對方要接受的項目標籤。 |
| `give` | 主人已給的 `{item, label, value}`。只給這一筆的值不在這裡。 |
| `warn` | 最多兩行提醒。 |
| `popup` | 只給這一筆、可填可不填的 `{item, label}`（地址、生日、醫療類證件號）。預設不填。不算進 `missing` 的題數。 |
| `time_choices` | 只有時間沒標上午或下午時才有。陣列，元素是 `{item: string, candidates: string[], date: string, tz: string\|null}`，例如 `[{"item":"time","candidates":["07:00","19:00"],"date":"2026-12-21","tz":"Asia/Taipei"}]`。卡片顯示兩個，請主人選。送出時 `answers.time` 只帶選的時間（例如 `"19:00"`）就留在交辦說的那天；帶完整日期才換日。 |

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/errands` | 代打清單。保留最新 500 筆。還沒結束的（含指定時間）最多 50 筆。 |
| POST | `/calls/api/errands` | 新增一筆。見上表。 |
| POST | `/calls/api/errands/preflight` | 撥出前檢查還缺什麼。不撥號。Body `{task, lang, number}`，可另帶 `spec`（卡片上顯示的種類：主人點過的，或切換語言時沿用的）。沒帶 `spec` 就照交辦判斷。帶了就直接用該規格算卡片，不再猜一次；規則與建立代打的 `spec` 相同（`bad_spec`）。投訴或帳戶類仍不建清單。這個請求不讀 `answers`，不要帶地址、生日、證件號。`task` 必填（`no_task`、`task_too_long`），`lang` 不帶就用通知的語言，`number` 用來判斷當地習慣。回 `{ok, kind, type, missing, optional, note, remind, region, ladder, source, ms, unverified}`，`missing` 與 `optional` 每項是 `{key, question}`。隱藏設定 `errand_checklist` 有開這一種時，同一個回應另外有 `checklist`（見下）。`missing` 與 `optional` 每項變成 `{key, item, type, question}`（`key`、`question` 照舊，`item` 是項目代碼，`type` 是值的型別，例如 `datetime`、`party`、`phone`、`text`）。`missing` 最多 5 題：規格的必問項依序，再來是當地需要的項目；放不下的、規格的選填、地區加的選填都在 `optional`（更多選項，主人可不填）。主人可先決定的（候補、缺貨替代、備案、預算）也列在選填，由主人決定要不要加；訂金只在當地常收或交辦有提到時才列。對方自己提出的替代、加收費用，通話中再問。這個語言沒有題目文字的項目不列，不會顯示代碼。只給這一筆的項目（地址、生日、證件號）只在 `popup`，規格沒有的就不問。原單號和原時間有其一，另一個移到 `optional`。詢問則是題目或整句。設定是空的或 `off`、種類不明、或規格不在清單裡時，沒有 `checklist`，其他欄位與現在相同。判斷種類時連不到模型則回 HTTP 503 `model_unreachable`，不附其他欄位。 |
| GET | `/calls/api/errands/lines` | 可以選的手機與 SIM。 |
| DELETE | `/calls/api/errands/{id}` | 刪除紀錄。 |
| POST | `/calls/api/errands/{id}/cancel` | 取消還沒打完的。 |
| POST | `/calls/api/errands/{id}/schedule` | 改撥出時間。Body `{scheduled_at}`，可另帶 `serial`、`sub_id` 換手機與 SIM、`abroad_ok`。不是排定時間的代打回 `not_scheduled`。 |
| POST | `/calls/api/errands/{id}/retry` | 再打一次。 |
| GET | `/calls/api/errands/{id}/live` | 通話中的即時內容。`?after=` 帶上次拿到的最後一句的序號，只回之後的。回 `{status, lines, question, watching}`。 |
| POST | `/calls/api/errands/{id}/say` | Body `{"text"}`，最多 300 字。照你打的原文交給 AI，由 AI 用這通電話的語言、自己的話轉述。不送翻譯服務。 |

`call_code` 常見值：`dialing`、`queued`、`answered`、`no_answer`、`phone_busy`（手機忙，最多等 10 分鐘）、`number_busy`（同一個號碼前面還有一通，最多等 25 分鐘）、`wrong_sim`、`cancelled`、`redial_wait`、`scheduled`、`time_passed`（走清單的代打要訂的時間在撥號時已經過了：沒撥，結果是「要你決定」；沒標上午下午的時間要兩個都過了才算；用對方所在時區的時間判斷，時區不明時用該號碼國家最西邊的時區）。

走清單的代打，結果（`outcome`）照對方確認了什麼來定。`done` 會再請摘要模型看一次，看不出對方清楚、無條件答應就改成 `need_owner`；模型沒回應就維持原結果，`details` 會寫這次沒經過複核。結果的每段文字都會遮掉你的地址、生日、證件號和電話。這時 `result` 另有 `checklist_lines` 和 `warnings`，空的就不出現。每一行是 `{item, label, value, status, state}`，`status` 是 `confirmed`、`heard`、`unconfirmed`、`missing`、`decide`、`not_talked`、`declined`、`refused` 其中之一；只給這一通用的值會遮起來。`warnings` 是 `code:item`（`ai_number`、`ai_answered`、`ai_out_of_range`、`role_swap`），不含值。MCP 的 `list_errands` 會替這種代打多給 `checklist`，只有 `{item, status}`。通話中，代打上的 `checklist.items` 有每項的 `id`、`role`、`need`、`state`。只給這一筆的值是 `{"set": true}`，原文是空的。控制台用這個數進度行，不顯示那些值。

通話中 AI 可以問主人（`ask_owner`）。你開著這筆代打的即時畫面（最近 6 秒內有讀取），問題才出現在控制台；開了可下指令的聊天室，也會送到那裡。有一邊問到了才等，最多 40 秒，一通最多 5 次。兩邊都沒有，就當作沒問到，AI 不能自己挑答案。一通最長 10 分鐘，9 分 30 秒開始收尾。70 秒沒人出聲算沒接。語音選單最多再等 90 秒。

### 用腳本測試代打

`tools/errand_test/errand_test.py` 會建一筆代打、等它結束、印出摘要，不用點畫面。只要 Python 3，不用另外安裝。代打會真的撥出去：只用測試號碼。

電腦上的 Bageo 走上面的 API，所以要先設好控制台密碼：沒設密碼時 API 每個要求都會拒絕（在那台電腦上回 `set_password`，從別台來回 `need_password`）。密碼放在 `BAGEO_PASSWORD`，或用 `--password-file` 指定存放密碼的檔案：

```bash
python3 tools/errand_test/errand_test.py --url http://127.0.0.1:8787 \
  run --number "+1 202 555 0100" --task "Ask if they are open on Sunday"
```

手機 App 沒有控制台的連接埠。加上 `--adb`（接了好幾支手機再加 `--device <序號>`），腳本就用 `adb shell su -c 'content call …'` 走 App 的代打測試入口。這個入口只接受 root，所以手機要有 root，而且要在 root 管理程式（例如 KernelSU）允許 Shell 取得 root。沒加 `su` 的 adb shell 會被拒絕，因為別的 App 也能用這個身分（例如 Shizuku）。另外要開著 USB 偵錯或無線偵錯，還要先 `enable`。一小時後（手機休眠的時間也算）、App 或手機重開，或執行 `disable`，就會自己關掉。其他 App 用不了。Bageo App 要開著，不然代打會得到 `no_phone`。

```bash
python3 tools/errand_test/errand_test.py --adb enable
python3 tools/errand_test/errand_test.py --adb run --number "+1 202 555 0100" --task "Ask if they are open on Sunday"
python3 tools/errand_test/errand_test.py --adb disable
```

| 指令 | 做什麼 |
|---|---|
| `enable`、`disable`、`status` | 打開、關掉或查看手機 App 的入口。只有手機 App 用得到。 |
| `run` | 建代打、等它結束（`--timeout`，預設 900 秒）、印摘要。時間到了會取消這筆代打，加 `--keep` 就不取消。 |
| `create` | 建代打並印出回應。選項和 `run` 一樣：`--number`、`--task`、`--name`、`--phone`、`--sub-id`、`--identity`、`--at`、`--redial`、`--abroad-ok`。 |
| `list`、`show <id>` | 全部代打的 JSON，或一筆的摘要。 |
| `live <id>` | 通話內容和正在等的問題。讀它算是在看，所以 `ask_owner` 的問題會送過來；`run` 和 `list` 不算。 |
| `say <id> <文字>` | 通話中告訴 AI 一件事。加 `--question <id>` 就是回答那個問題。 |
| `cancel <id>` | 取消這筆代打。 |

結束碼：0 代打結束了（結果看摘要）、1 Bageo 拒絕（會印出代碼）、2 時間到了、3 連不上 Bageo。

不用腳本：`adb shell su -c 'content call --uri content://com.pixelcallai.streamer.errand-test --method <指令> [--arg <參數>]'`。`create` 的參數是 `POST /calls/api/errands` 的 JSON 內容（或 `b64:` 加上 base64 編碼的 JSON）。`live`、`cancel`、`say` 的參數是代打 id，或帶 `id` 的 JSON。回應是 `Result: Bundle[{json={"status":200,"body":{…}}}]`，`body` 就是上面 API 的回應。拒絕的代碼：`caller_not_allowed`（不是 root）、`debugging_off`、`test_entry_off`（先執行 `enable`）、`unknown_action`、`bad_id`。

## 聯絡人

`kind`：`""`（一般聯絡人）、`whitelist`（白名單）、`blacklist`（黑名單）、`stall`（拖延名單）。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET、POST | `/calls/api/contacts` | 清單，或新增。POST 的 body 是 `{name, phones, note, kind}`，要有名字或號碼；`kind` 留空是一般聯絡人。重複回 409 `contact_exists`。 |
| PUT、DELETE | `/calls/api/contacts/{id}` | 修改或刪除。找不到 `contact_not_found`。 |
| POST | `/calls/api/contacts/block` | 把這個號碼放進黑名單。 |
| POST | `/calls/api/contacts/batch` | 一次改多筆。 |
| POST | `/calls/api/contacts/import` | Body 是檔案，另外帶 `X-Filename`。先回預覽，確認後才寫入。 |
| GET | `/calls/api/contacts/export.vcf` | 匯出 vCard。 |

匯入：vCard、CSV、TSV、純文字在你的電腦上讀。`.xlsx`、`.docx` 先在本機讀，讀不出人才送 Gemini。PDF 和圖片一律送 Gemini，要有 Gemini 金鑰，沒有回 `need_gemini_key`。

## 備份與還原

十二條路由對應控制台的「備份與還原」。檔案只留在你的電腦。排程、資料夾、保留幾份、備哪些項目、要不要加密，是設定裡的 `backup_schedule`、`backup_dir`、`backup_keep`、`backup_items`、`backup_encrypt`、`backup_password`，用 `PUT /calls/api/settings` 改。每個會改資料的 `POST` 要 `Content-Type: application/json`，`import` 除外（body 是檔案，帶 `X-Filename`）。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/backup` | 現在的備份狀態：有沒有排程、資料夾、最近一次。 |
| POST | `/calls/api/backup/run` | 立刻備份一次。 |
| POST | `/calls/api/backup/export` | 匯出勾選的項目。含金鑰時要帶密碼本身。給了匯出密碼就加密。沒給匯出密碼時，含金鑰或個資（聯絡人、號碼備註、SIM、代打、通話，或寫了主人姓名、備註的設定）要帶 `"allow_plain": true` 才匯出明文，否則 400 `backup_password_missing`。沒指定項目又沒給匯出密碼時，只匯出設定。 |
| POST | `/calls/api/backup/file-ticket` | 換一個下載碼。要帶密碼本身。網址裡沒有密碼。 |
| GET | `/calls/api/backup/download/{ticket}` | 用下載碼取檔。 |
| POST | `/calls/api/backup/import` | 上傳後先回預覽：裡面有哪些項目、會不會改通知去向。 |
| POST | `/calls/api/backup/restore` | 還原已上傳的檔。 |
| POST | `/calls/api/backup/apply` | 套用預覽過的還原。 |
| POST | `/calls/api/backup/discard` | 放棄這次預覽。 |
| POST | `/calls/api/backup/delete` | 刪一份備份。 |
| POST | `/calls/api/backup/unlock` | Body 帶密碼，打開加密檔（`.bageo`）。 |
| POST | `/calls/api/backup/open-folder` | 在這台電腦上打開備份資料夾。 |

沒設控制台密碼時，只能在執行 Bageo 的這台電腦上下載。

備份裡的代打不含只給那一筆的值（地址、生日、證件號），還原也拿不回來。

## 當地資料

提示詞和通話資料在內建的 `bageo-core.vpk`。設定裡的「更新」不會自己連網；按「檢查資料更新」才下載 `bageo-update.vpk`。索引必須有簽章。位址寫死在程式裡。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/packs/update` | 現在用的資料版本，和上次檢查的結果。不連網。 |
| POST | `/calls/api/packs/update` | 連去檢查並安裝較新的檔。`result`：`updated`、`up_to_date`、`offline` 等。下一通電話才用。 |
| POST | `/calls/api/packs/restore` | 「還原成內建版本」。會刪掉已下載的更新檔。 |
| POST | `/calls/api/packs/bageo-check` | 查有沒有新版 Bageo。只查，不安裝。對應按鈕「檢查 Bageo 新版」。 |
| GET | `/calls/api/extras` | 可下載的額外語言。 |
| POST | `/calls/api/extras/download` | 下載一種語言（`lang-<code>.json.gz`）。 |
| POST | `/calls/api/extras/delete` | 刪掉已下載的語言包。 |
| GET | `/calls/extras/art/{file}` | 地區插圖：`art-<國碼>.json` 是國家自己的，`art-<地區>.json` 是地區的。國家沒有自己的圖就回 404，頁面改用地區那張。全部已內建。 |
| GET | `/calls/i18n/desktop/{file}` | 桌面小程式的文字。 |

## 背景音

內建 12 種：`office`、`home`、`street`、`hospital`、`ambulance`、`typhoon`、`storm`、`construction`、`mrt`、`nightmarket`、`firecrackers`、`car`。也可以上傳自己的。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/calls/api/ambience` | 清單，含你上傳的。 |
| POST | `/calls/api/ambience/upload` | 上傳一段背景音。格式不對回 `amb_format`。 |
| POST | `/calls/api/ambience/delete` | 刪除你上傳的。 |

試聽用 [語音](#語音) 的 `preview`，`ambience` 填種類或 `user-<id>`，`voice=none` 只聽背景。有現成的直接播；要新做才帶 `make=true`。

## 手機這一端

手機用 WebSocket 跟 Bageo 說話，不做決定。

| 方法 | 路徑 | 做什麼 |
|---|---|---|
| GET | `/ws` | 升級成 WebSocket。USB 時手機連 `ws://127.0.0.1:8765/`，由 `adb reverse` 轉過來。Wi-Fi 配對後走 `PHONE_WIFI_PORT`（預設 `8788`），同一埠上也有 [配對三條](#手機)。 |

從這台電腦來的 USB 連線不需要 `DEVICE_TOKEN`。經過代理、或從別的裝置來，要 `DEVICE_TOKEN` 或配對金鑰。Wi-Fi 預設要 TLS；明文 `ws://` 只有設了 `PHONE_WIFI_ALLOW_PLAIN=true` 才收。

一條是控制連線（來電、`answer_plan`、`place_call`、發簡訊）。通話中再開一條媒體連線，送 16 kHz PCM。不認得的欄位雙方都忽略。

逐則訊息見 [android/README.md](../../android/README.md)（英文）。

## 舊路徑

`POST /v1/turn`、`GET /v1/transfer`、`POST /v1/transfer` 還掛著，要控制台密碼。那是以前的選單式路徑，不是現在 AI 接電話用的。不要對新的整合用它們。

## MCP

`POST /mcp` 是另一個入口，預設關閉，Token 跟控制台密碼分開。見 [MCP](MCP.md)。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
