# 在聊天室操作：用 Telegram、Discord、Slack 或 Matrix 遙控 Bageo

人不在控制台前面時，可以在收通知的聊天室裡操作 Bageo：

- 查通話紀錄。
- 叫 AI 代打電話。
- 處理待處理事項。
- 回答 AI 通話中問你的問題。
- 把手機切到 AI 接聽或一般手機。

支援 Telegram、Discord、Slack 和 Matrix。其他通知管道不能聊天，但可以用[一鍵按鈕與指令網址](#其他通知管道)。

## 怎麼開

聊天室指令預設**關閉**，每個聊天室要各自打開。先設好那個聊天軟體的通知管道，再打開指令。

打開的位置都一樣：控制台「設定」→「通知」→ 那個管道。

1. 勾選**允許在這個聊天室下指令**。
2. 在**可以下指令的人**填你的使用者 ID。群組、頻道和有其他人的聊天室一定要填：沒填就沒有人能下指令。和機器人的私訊可以留空。
3. 按**儲存變更**，再傳 `/help` 給機器人。

各軟體要先準備的事如下。

### Telegram

1. 先設好 Telegram 通知管道（[通知 → Telegram](NOTIFICATIONS.md#telegram)）。
2. 使用者 ID 可以問 **@userinfobot**。

在群組裡，機器人只理會指令（`/calls` 或 `/calls@你的機器人`）和回覆它自己訊息的話。

如果機器人是啟動 Bageo 時用環境變數設定的，「設定」→「進階」的「在聊天室操作」會多一個開關：**允許環境變數聊天室下指令**。可以下指令的人用 `TELEGRAM_CONTROL_USERS` 設定，多個 ID 用逗號隔開；也可以用 `TELEGRAM_CONTROL=true` 代替開關。

### Discord

1. 打開 <https://discord.com/developers/applications>，按「New Application」，再打開「Bot」。
2. 在「Bot」頁面按「Reset Token」，複製權杖。
3. 同一頁把 **Message Content Intent** 打開。沒打開的話，機器人讀不到你打的字。
4. 邀請機器人：到「OAuth2 → URL Generator」，勾選「bot」，再勾選「View Channels」「Send Messages」「Read Message History」。打開它產生的網址，選你的伺服器。
5. 如果是私人頻道，也要讓機器人在該頻道有讀寫權限。
6. 設定好 Discord 通知管道（[通知 → Discord](NOTIFICATIONS.md#discord)），填「Bot 權杖」和「頻道 ID」。
7. 找頻道 ID：先在「使用者設定 → 進階」打開開發者模式，再在頻道上按右鍵 →「複製頻道 ID」。
8. 找使用者 ID：開發者模式打開後，在自己的名字上按右鍵 →「複製使用者 ID」。

### Slack

只有 Slack 可以下指令，Mattermost 不行。

1. 到 <https://api.slack.com/apps> 建立 App（「Create New App → From scratch」）。
2. 打開「Socket Mode」，建立一組 App 層級權杖，權限選 `connections:write`。它以 `xapp-` 開頭，複製下來。
3. 打開「Event Subscriptions」，在「Subscribe to bot events」加入 `message.channels` 和 `message.im`。
4. 打開「Interactivity & Shortcuts」，把「Interactivity」打開，按鈕才按得動。
5. 打開「OAuth & Permissions」，在「Bot Token Scopes」加入 `chat:write`、`channels:history`、`im:history`。
6. 按「Install to Workspace」，複製 Bot 權杖（`xoxb-` 開頭）。
7. 把 App 加進要用的頻道：在頻道裡打開「Integrations → Add apps」。
8. 設定好 Slack 通知管道（[通知 → Slack / Mattermost](NOTIFICATIONS.md#slack--mattermost)），填「Bot 權杖」「App 權杖（下指令）」和「頻道 ID」。
9. 找頻道 ID：打開頻道詳細資料，在最下面，`C` 開頭。
10. 找成員 ID：個人檔案 → ⋮ →「複製成員 ID」。

Slack 會把 `/` 開頭的訊息當成它自己的指令，所以要寫成「`@你的機器人 /help`」。

### Matrix

只能用未加密的聊天室。Element 的私訊預設是加密的，請另外開一個聊天室。

1. 建立一個機器人專用的 Matrix 帳號。
2. 用它登入 Element，複製權杖：「All settings → Help & About → Advanced → Access Token」。把它當密碼保管。
3. 用你自己的帳號建立新聊天室，並關掉「Enable end-to-end encryption」。建立後就不能再關。
4. 邀請機器人帳號進聊天室，再用機器人帳號加入。
5. 在「Room settings → Advanced」找聊天室 ID（`!` 開頭）。填聊天室別名（`#名稱:example.org`）也可以。
6. 設定好 Matrix 通知管道（[通知 → Matrix](NOTIFICATIONS.md#matrix)），填「Homeserver 網址」「存取權杖」和「聊天室 ID」。
7. 可以下指令的人填你的 Matrix ID，例如 `@lee:example.org`（在 Element 的個人資料看得到）。只有你和機器人的聊天室可以留空。

Element 也會把 `/` 開頭的訊息當成它自己的指令，所以要寫成「`@你的機器人 /help`」。

Matrix 沒有按鈕。要確認時，直接回覆 **1** 或 **2**。

## 指令

在 Discord 或 Slack 的頻道，以及超過兩個人的 Matrix 聊天室裡，機器人只理會 `/` 開頭的指令、提到它的訊息，和回覆它自己訊息的話。

`1`、`#2` 這種編號，指的是這個聊天室最近一次列出的清單（`/calls`、`/tasks`、`/errands`、`/status`）。

| 指令 | 做什麼 |
|---|---|
| `/help` | 列出指令 |
| `/status` | Bageo 版本、每支手機的狀態、進行中的通話 |
| `/calls [筆數] [today\|yesterday\|YYYY-MM-DD] [missed\|scam] [關鍵字或號碼]` | 最近的通話，一通一行。預設 5 筆，最多 20 |
| `/call <#>` | 某一通：摘要、逐字稿開頭（最多 600 字）、控制台連結 |
| `/tasks` | 等你處理的待處理事項 |
| `/confirm <#>`・`/ignore <#>` | 同意或忽略待處理事項，跟控制台上按一樣 |
| `/errand [日期 時間] <號碼或聯絡人> <要辦的事>` | 叫 AI 幫你打電話，例如 `/errand 0912345678 訂今晚七點兩位`。名字有空格請加引號；前面加日期和時間（例如 `12/1 08:00`）就是排到那時候再打 |
| `/errands` | AI 代打的電話與結果 |
| `/cancel [#]` | 停止 AI 代打（不填編號 = 正在進行的那通） |
| `/say [#] <內容>` | 通話中交代 AI 一句話 |
| `/answer <內容>` | 回答 AI 問你的問題 |
| `/mode <手機> ai\|normal` | 切換手機模式（`ai` = AI 接聽，`normal` = 一般手機）。手機寫名稱，或 `/status` 裡的編號 |
| `/contacts <名字>` | 找聯絡人 |
| `/block <號碼> [名稱或原因]` | 加入黑名單 |
| `/stall <號碼> [名稱或備註]` | 加入拖延名單 |
| `/white <號碼> [名稱或備註]` | 加入白名單 |
| `/unblock <號碼>` | 從黑名單或拖延名單移除，恢復正常接聽 |

也可以直接打字，不用記指令，例如：

- 「幫我打給 0912345678 訂今晚七點兩位」
- 「昨天有誰打來」
- 「把 0912345678 加進黑名單」

一般文字會交給 Gemini 轉成上面的指令，用的是「設定」→「基本設定」裡的 Gemini API 金鑰。沒有金鑰時，機器人會請你改用 `/help` 看指令。

## 哪些事會先問你

這幾件事會先回一則摘要，附**執行／取消**按鈕（也可以回覆 **1**／**2**），你按了才做：

- 撥電話。
- 切換手機模式。
- 同意或忽略待處理事項。
- 一般文字被讀成「要 AI 在通話中說的話」或「回答 AI 的問題」。直接打 `/say` 或回覆那則問題，則會立刻送出。

確認的規則：

- 只等 **2 分鐘**，過了就作廢。
- 只有下指令的人、在同一個聊天室才能確認，而且只能用一次。
- 新的請求會取代舊的。已經在控制台或卡片上處理過的待處理事項，不會被改掉。
- 撥電話前的檢查跟控制台一樣：緊急電話、短碼和加值付費號碼一律不撥，要有那個號碼國家的 SIM 卡等等。

## AI 通話中問你的問題

AI 代打時拿不準、要你決定，會先問你，再繼續講電話。問題會傳到所有開了指令的聊天室，AI 列的選項會變成按鈕。

- 40 秒內點選按鈕，或回覆那則訊息。
- 控制台照樣能答，先回答的算數。
- 你要正在看那通代打的即時畫面（AI 代打頁）才算數；控制台開著但停在別的頁面，不算。
- 手機獨立版若真的貼出這題的通知，也算問到。從貼出起有 40 秒，點通知會開到那一題。通知沒貼出就不算。電腦連動版沒有這則通知。
- 沒有開了指令的聊天室可以送、你也沒在看那通代打、手機也沒貼出通知時，AI 不會乾等，會記下還沒決定的事就收尾。
- 問題會送到開了指令的聊天室、控制台，以及手機獨立版自己的通知。不會走一般通知管道。

AI 代打的結果照舊用一般通知送出。

## 安全

- 預設關閉，每個聊天室各自一個開關。
- 其他聊天室或其他人傳來的訊息**完全不回覆**（只記在記錄檔），別人無從知道這個機器人存在。
- 每個聊天室有兩個上限，在「設定」→「進階」的「在聊天室操作」：
  - **每個聊天室每小時最多代打幾通**：預設 5，最多 30，0 = 只能在控制台叫。
  - **每個聊天室每分鐘最多幾則訊息**：預設 20，超過就安靜到這一分鐘結束。
- 代打的號碼檢查、SIM 卡規則、排隊跟控制台建立的完全一樣。
- 回覆不會帶出金鑰或密碼，逐字稿只給一小段。
- 只有你自己傳的那句話會被當成指令。通話逐字稿、摘要、對方說的話都不會交給讀你訊息的模型，所以電話裡說的話不會變成指令。
- 在群組、頻道或有其他人的聊天室，只有**可以下指令的人**裡的人能用。沒填名單就沒有人能用。和機器人的私訊不用填名單：Telegram、Slack、Discord 的私訊，或只有你和機器人的 Matrix 聊天室。
- 這份名單也套用在待處理事項卡片的按鈕上。

### 設定名稱對照

| 控制台 | 設定檔欄位 | 環境變數 | 預設 |
|---|---|---|---|
| 管道的「允許在這個聊天室下指令」 | `control` | — | 關 |
| 管道的「可以下指令的人」 | `control_users` | — | 群組沒填就沒有人；私訊不用填 |
| 「允許環境變數聊天室下指令」 | `telegram_control` | `TELEGRAM_CONTROL` | 關 |
| （環境變數設定的 Telegram 機器人專用） | `telegram_control_users` | `TELEGRAM_CONTROL_USERS` | 群組沒填就沒有人 |
| 每個聊天室每小時最多代打幾通 | `control_errands_per_hour` | `CONTROL_ERRANDS_PER_HOUR` | 5（0 到 30） |
| 每個聊天室每分鐘最多幾則訊息 | `control_commands_per_minute` | `CONTROL_COMMANDS_PER_MINUTE` | 20（1 到 120） |

## 其他通知管道

不能聊天的通知管道，也能互動：

- **一鍵按鈕：** 填好「設定」→「通知」的「通知裡的網址」後，每通電話的摘要和行程預約通知會附上按鈕或連結（加入黑名單、設為拖延、加入白名單、同意、不同意、取消預約）。每個連結只能用一次，7 天後失效。各管道怎麼呈現，見[通知](NOTIFICATIONS.md)。
- **指令網址：** Home Assistant、n8n、Apple 捷徑這類工具可以直接把文字指令送給 Bageo，用法見 [API](API.md#通知)。

AI 代理（Claude、ChatGPT 等）可以透過 MCP 使用同一組動作：見 [MCP](MCP.md)。

## 測試程度

Discord、Slack、Matrix 只用模擬的伺服器測試過，還沒在真實帳號上試過。

## 給開發者

指令、檢查、確認和上限都在 `crates/agent/src/control/`。要接新的聊天軟體，只要寫一層薄薄的轉接：把訊息轉成 `control::Inbound` 交給 `Controller::handle`，或直接呼叫 `POST /calls/api/control/inbound`。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
