# Bageo 怎麼運作

Bageo 讓 AI 用你的真實門號接電話、打電話。這一頁跟著一通電話走一遍：手機響鈴、你電腦上的程式、Gemini Live，再回到手機。要改程式，或想用別的東西代替手機，先讀這頁。

路由與欄位見 [API](API.md)。提示詞怎麼組，見 [提示詞](PROMPTS.md)。

## 全貌

沒有資料庫，沒有訊息佇列，也沒有專案自己的雲端服務。

1. **一支已 root 的 Android 手機**，插著你的 SIM。它接電話、撥號、傳聲音，不做決定。
2. **Bageo 程式**：你電腦上的一個 Rust 程式。什麼時候接、怎麼跟 Gemini 說話、摘要、聯絡人、待處理事項、AI 代打、通知，都在這裡。
3. **控制台**：編進程式的網頁，內建九種語言。

```mermaid
flowchart LR
    subgraph phone["Android 手機（已 root）"]
        app["Bageo App"]
    end
    subgraph pc["你的電腦"]
        agent["Bageo 程式"]
        data[("data/calls")]
        ui["控制台"]
    end
    other(["來電者或受話方"]) <-- "行動網路" --> app
    app <-- "WebSocket<br/>JSON + 16 kHz PCM" --> agent
    agent <-- "音訊與工具呼叫" --> gemini[("Gemini Live<br/>gemini-4-live")]
    agent --> data
    ui <--> agent
    agent -- "你設定的通知" --> notify["通知服務"]
```

## 各個部分

| 部分 | 位置 | 角色 |
|---|---|---|
| 手機 App | [`android/`](../../android) | 接起或撥出、收對方的聲音、把 AI 的聲音播進通話、回報 SIM、依指示發簡訊。細節見 [手機端架構](../../android/ARCHITECTURE.md)（英文）。 |
| Root 模組 | `android/magisk/pixelcallai_uplink` | 把 App 裝成特權系統 App，開機時設好手機，並執行「AI 接聽／一般手機」切換。 |
| Bageo 程式 | [`crates/agent`](../../crates/agent) | 通話、Gemini、錄音、摘要、控制台與 API。 |
| 控制台 | `crates/agent/static/calls.html` | 版面。文字在 `static/i18n/`，不寫在 HTML 裡。 |
| Bageo Status | [`desktop/`](../../desktop) | 選用。桌面系統列程式，在背景帶起 Bageo，並顯示狀態。 |
| 簡訊轉發 | [`tools/sms_forward`](../../tools/sms_forward) | 選用。獨立腳本，把手機簡訊轉給 Bageo。 |

### 程式裡誰做什麼

| 模組 | 負責 |
|---|---|
| `lib.rs` | 啟動、手機的 WebSocket、來電狀態機、響鈴時先連好 Gemini。 |
| `gemini_live.rs` | 每通一條 Live 連線。預設模型 `gemini-4-live`。音訊、插話、掛斷、推銷偵測、代打時等對方接起。 |
| `prompts.rs`、`prompt_book.rs`、`locale.rs` | 依語言和接聽身分組提示詞。說法從資料包讀，不寫死在程式裡。 |
| `core_pack.rs`、`update_pack.rs`、`pack_update.rs` | 內建 `bageo-core.vpk`。按「檢查資料更新」才下載 `bageo-update.vpk`。 |
| `closing.rs` | 在本機判斷對方是不是要掛了。 |
| `scenario.rs`、`stall_review.rs`、`scam_db.rs` | 來電情境、拖延前的複審、詐騙詞庫。 |
| `appointments.rs`、`tasks.rs` | 行程預約、待處理事項、同意之後的簡訊或 AI 回電。 |
| `booking.rs`、`phone_calendar.rs`、`closures.rs`、`reminders.rs` | 可約時間的規則、手機行事曆的查詢和寫入、臨時休息、提醒簡訊。 |
| `errands.rs`、`callback.rs` | AI 代打、`ask_owner`、把撥號和簡訊送到正確的手機。 |
| `contacts.rs` | 通訊錄。號碼怎麼寫都能比對。 |
| `summary.rs` | 通話後的摘要和翻譯。預設走 Gemini，也可改成 OpenAI 相容的服務。 |
| `notify.rs` | 32 種通知服務。 |
| `mcp.rs` | `POST /mcp`，以及 `POST /calls/api/control/inbound`。 |
| `calls.rs`、`calls_http.rs` | 通話紀錄與控制台 API。 |
| `backup.rs` | 備份、還原、`.bageo` 加密。 |
| `settings_store.rs` | 環境變數加上控制台存的設定。舊的 3.8 模型名稱會改成 `gemini-4-live`。 |
| `lan.rs`、`phone_wifi.rs`、`usb_bridge.rs` | 區網把關、Wi-Fi 配對、USB 的 `adb reverse`。 |
| `extras.rs` | 額外語言包。地區插圖內建在 `bageo-art.json.gz`。 |
| `region_voices.rs`、`voice_preview.rs` | 聲音選單與試聽。見 [語音](#語音)。 |

## 一通來電

```mermaid
sequenceDiagram
    participant C as 來電者
    participant P as 手機 App
    participant A as Bageo
    participant G as Gemini Live
    C->>P: 響鈴
    P->>A: incoming（號碼、SIM）
    A->>P: answer_plan
    A->>G: 開連線、準備開場
    P->>A: 接起、開媒體連線
    loop 對話
        P->>A: 對方聲音
        A->>G: 對方聲音
        G->>A: AI 聲音與逐字稿
        A->>P: AI 聲音，可混背景音
    end
    A->>P: hangup
    A->>A: 錄音、摘要、待處理事項、通知
```

1. **待機。** 每支手機保持一條控制 WebSocket。USB 走 `adb reverse` 到 `8765`。Wi-Fi 見 [API](API.md#手機這一端)。
2. **響鈴。** App 回報號碼和 SIM。黑名單可以在響鈴時直接掛斷，或接起播事先做好的拒接語音，兩種都不連 Gemini。其他電話回 `answer_plan`，響一下子再接。開了「響鈴時先讓 AI 準備好」，就先把 Live 連線和開場白做好。
3. **接起。** 媒體連線送上對方的 PCM。有些手機這時才回報 SIM；若因此要換開場語言，準備好的那句會丟掉，改用對的語言。
4. **對話。** 對方的聲音送給 `gemini-4-live`，AI 的聲音混上背景音送回手機。掛斷、黑名單、推銷複審不交給模型決定。確認是推銷或詐騙、而且開了「陪他聊、拖時間」，會換一條帶拖延提示的連線。台灣或韓國的 SIM 接到國外來電時，電信預錄提示最多等 7.5 秒；香港 SIM 接到顯示 `+852` 的來電，最多等 13 秒，或安靜 1.5 秒。
5. **掛斷。** 對方道別，或 AI 道別後線上安靜，就送 `hangup`。AI 一直沒出聲就立刻結束，不讓對方對著一片安靜，並在通知裡告訴你。
6. **之後。** 錄音存成整通、只有對方、只有 AI。逐字稿送去摘要。對方提出的預約變成一項待處理事項（通話中直接訂下的也列在裡面）；推銷或詐騙電話不產生。其他語言的句子在背景翻譯。

## 一通撥出

AI 代打和預約回電走同一條撥出路線。同一個號碼一次只打一通。撥出用的腳本只套在這支手機為這項工作回報的那通，不會套到之後打進來的電話。

1. **發起。** 代打來自 `POST /calls/api/errands`（「AI 代打」）。回電來自待處理事項上的同意或不同意，而且你選了 AI 回電。
2. **號碼。** 代打不打緊急電話、短碼、加值付費號碼，也不打寫在國際冠碼後面的號碼。國外號碼用 `+`。回電只打給對方本人，只限國內號碼。
3. **手機與 SIM。** 代打挑一支在 AI 接聽、而且有那個國家 SIM 的手機。沒回報過 SIM 的手機不接代打。回電用原本接那通的手機和 SIM。
4. **等真人。** 對方接起並開口之前，Gemini 只收到靜音。AI 不對著回鈴音打招呼。70 秒都沒人出聲就算沒接。語音選單最多再等 90 秒。
5. **對話。** 回電把你的答覆講一次就收。代打不會自己決定任何事（`errands/universal.rs` 的 `AI_MAY_DECIDE` 是關的）；要決定時呼叫 `ask_owner` 或 `check_proposal` 問主人，主人同意哪個方案才答應哪個。你開著這筆代打的即時畫面（最近 6 秒內有讀取），問題才出現在控制台；開了可下指令的聊天室，也會送到那裡。手機獨立版若真的貼出這題的通知，也算問到，點通知會開到那一題。有一邊問到了才等，從問到起最多 40 秒。都沒有，就當作沒問到，AI 不能自己挑答案。你打的字（`say`）會先翻成這通電話的語言，再當成指示交給 AI，由它用自己的話轉述。翻不出來就照你打的。一通代打最長 10 分鐘，9 分 30 秒開始收尾。
6. **排隊。** 手機正忙，最多再等 10 分鐘（`phone_busy`）。同一個號碼前面還有一通，最多等 25 分鐘（`number_busy`）。還沒結束的代打（含指定時間的）最多 50 筆。
7. **之後。** 代打的逐字稿和交辦送到摘要模型。你沒回答的問題如果 AI 先答應了，結果改成要你決定。

## AI 什麼時候有工具

一般通話時，模型不能中途上網。只有開了查空檔（手機獨立版的「查手機行事曆」、連動版的「AI 看電腦月曆約時間」）時，能用工具問某個時段能不能約。沒有可查的東西時，不該說「我查一下」。

只有兩種通話給工具：

- **行程預約**（開了才有；拖延模式沒有）：`propose_appointment` 記下對方要的時間。沒查行事曆時，你按同意之前什麼都不算數。查手機行事曆時另有 `check_availability`，對方可改舊預約時還有 `manage_booking`；能不能直接訂下看你的設定。
- **AI 代打**：`ask_owner` 問主人。一通最多 5 次。

什麼時候掛斷、哪些號碼不接、哪些號碼可以撥、用哪張 SIM，都由程式決定，不由模型決定。

## 語言

通話只用語音模型官方支援的語言。清單在程式裡（`crates/packs/src/data.rs` 的 `OFFICIAL_LANGS`，對過 [Gemini Live 的官方頁](https://firebase.google.com/docs/ai-logic/live-api/limits-and-specs)）。中文在那份清單上只有普通話。

另外這四種，照程式現在的做法：

| 語言 | 什麼時候用 |
|---|---|
| 粵語 | 優先講粵語的條件：你選了粵語聲音，或地區選了「香港／澳門（粵語）」（語言是繁體中文）。香港、澳門的號碼或地區本身不會因此改講粵語。其他情況用普通話；來電者整句講粵語，AI 會跟著講。你改選其他語言的聲音，就照那個聲音。 |
| 埃及阿拉伯語 | 埃及的阿拉伯語通話，開場就用埃及口語。 |
| 爪哇語 | 印尼仍以印尼語開場。對方整句講爪哇語，AI 才跟著講。聲音選單會標「爪哇語」。 |
| 瑞士德語 | 瑞士德語區用瑞士的德語聲音，開場仍是標準德語。對方講方言，可以跟著講。 |

台語、客語：聽得懂多少就用普通話回，不改用方言開場或回話。

開場語言看號碼和「各 SIM 卡的語言」。手機沒回報是哪張 SIM 時，帶 `+` 的外國號碼仍照那個國家的語言開場，或用那個國家自己的接法。本地、未顯示和 `00` 開頭的號碼仍用你的語言設定。對方第一句清楚的外語就換；正在講的那一段仍是原本的語言，下一段才換。

## 語音

聲音選單只列當地推薦的幾個，其他用搜尋框找。試聽在 `voice_preview.rs`。

沒有整包下載，也沒有下載用的路由。以前下載到資料夾裡的，啟動時清掉（`lib.rs` 呼叫 `remove_downloaded_packs`）。隨程式附的試聽樣本留著。控制台詢問要不要下載其他語言的卡片還在；舊設定裡關掉那種詢問的紀錄會留著。整包聲音的舊選項不會留。

試聽有現成的就直接播，不連 Gemini。沒有的，要按「製作試聽」（查詢 `make=true`，也收 `make=1`）才用主人的金鑰做一次，之後留在本機。沒帶 `make` 就不連網。

拒接可以自訂一句文字（`reject_text`，最多 200 個字），所有 SIM 共用，只用在黑名單和拒接未顯示號碼。留空、做不成或沒有金鑰，用內建那句。AI 接不了時也播內建那句，通話當下不為了這句連 Gemini。以前選過的聲音名稱會留著。

## 資料存在哪裡

預設在工作目錄的 `data/calls/`。設了 `CALLS_DATA_DIR` 就用那個。容器裡若已有 `/data/calls`，就用那裡。

```text
data/calls/
  config/settings.json          控制台存的設定（金鑰是明文）
  index.json                    通話清單
  2026-11-14/<id>.flac          錄音（舊的是 .wav）
  2026-11-14/<id>_notes.json    摘要、逐字稿、翻譯
  contacts.json                 聯絡人
  tasks/                        待處理事項
  errands.json                  AI 代打，保留最新 500 筆
  phone_sims.json               每支手機回報過的 SIM
  phone-pairing.key             Wi-Fi 配對金鑰
  sms/messages.json             簡訊
  backups/                      備份（.zip / .bageo）
  packs/                        「檢查資料更新」裝上的 bageo-update.vpk，以及額外語言包
```

都是 JSON 和音檔。寫入先寫暫存檔再改名。通話再長都整通錄。硬碟剩餘空間少於 512 MiB 加上這通已寫的量，或錄滿 12 小時，就停錄，通話照常。

### 內建資料包

提示詞和通話資料在內建的 `bageo-core.vpk`（編譯時由 `data/prompts/`、`data/words/` 和通話資料建成）。格式來自另一個專案 [cretula](https://github.com/cretula/cretula)，授權跟 Bageo 分開。

「檢查資料更新」下載 `bageo-update.vpk`：地區資料、其他語言的通話說法、詐騙詞庫、以及有改過的提示詞。鎖定的提示詞不會被蓋過。詞表和簡繁轉換表不在這包裡。每一部分各自判斷：比使用中新的部分才套用，舊的或相同的部分略過，繼續用手上那一份（內建的或之前下載的）。沒有任何一部分比較新，才算已是最新。正在打的那通電話保持開始時的那一份。

「還原成內建版本」會刪掉已下載的更新檔，回到內建的那一份。

地區插圖內建（`bageo-art.json.gz`）：國家有自己的插圖就用那張，沒有就用所屬地區那張。控制台九語內建；其他語言是 `lang-<code>.json.gz`，用到才下載。

## 設計取捨

- **語音對語音。** 同一個模型聽也講，不是語音轉文字、語言模型、文字轉語音串成一條。
- **你的 SIM、你的手機。** 不用 SIP，也不用雲端電話。手機協定見 [API](API.md#手機這一端)。
- **有風險的路徑一律保守。** 聽到不管誰說都是詐騙的話，複審答不出來也照樣拖延。SIM 不明的手機不接代打。預約預設等你決定，只有你設成直接答應才會在通話中訂下。

## 還掛著的舊路徑

`/v1/turn` 和 `/v1/transfer` 還在程式裡。那是以前的選單式系統，不是現在接電話的路。新的整合不要用它們。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
