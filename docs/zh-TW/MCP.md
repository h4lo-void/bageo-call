# MCP：讓你的 AI 代理使用 Bageo

Bageo 內建 [Model Context Protocol](https://modelcontextprotocol.io) 伺服器。能接遠端 MCP 的代理（Claude、ChatGPT、Grok、Gemini CLI、OpenClaw、Cursor 等）可以連上來，查通話和待處理事項。你允許的話，還能叫 AI 打電話，或做聊天室裡已有的幾件事。

程式在 `crates/agent/src/mcp.rs`。工具做的事跟聊天室指令同一組，見 [聊天室指令](CHAT_COMMANDS.md)。

## 怎麼開

預設關閉。沒開、或沒設 Token，`POST /mcp` 回 404，沒有內容。

1. 準備一組夠長的隨機 Token。
2. 把 `mcp_enabled` 設成開、`mcp_token` 設成那組 Token。環境變數是 `MCP_ENABLED`、`MCP_TOKEN`，或用 `PUT /calls/api/settings`。
3. 用 `mcp_calls` 決定能不能叫 AI 打電話：
   - `off`（預設）：只能查。
   - `confirm`：可以提出代打。你要在允許下指令的聊天室按「執行」才會撥（「取消」就不撥）。見 [聊天室指令](CHAT_COMMANDS.md)。
   - `direct`：立刻排進代打。只給你完全信任的代理。
4. 用 `mcp_actions` 決定能不能做其他聊天室操作（同意或忽略待處理事項、回答 AI 在通話中問的問題、把手機切成 AI 接聽或一般手機、改白名單、黑名單或拖延名單）：
   - `off`（預設）：沒有這些工具。
   - `confirm`：可以提出。你要在允許下指令的聊天室按「執行」才會做。
   - `direct`：立刻做。只給你完全信任的代理。
5. 代理那邊填 `http://192.168.1.20:8787/mcp`，標頭 `Authorization: Bearer <Token>`。

控制台在「設定 → 進階」的「讓其他 AI 工具連進來（MCP）」。欄位是「開啟 MCP」「Token」「可以叫 AI 代打電話嗎」「可以讓 AI 幫你操作嗎」「每小時最多代打幾通」「允許的網站」。

```json
{
  "mcpServers": {
    "bageo": {
      "type": "http",
      "url": "http://192.168.1.20:8787/mcp",
      "headers": { "Authorization": "Bearer 你的TOKEN" }
    }
  }
}
```

Claude Code：`claude mcp add --transport http bageo http://192.168.1.20:8787/mcp --header "Authorization: Bearer 你的TOKEN"`。

代理如果在別的網路，需要一個能連到 Bageo 的 HTTPS 網址，用你自己的反向代理。Token 請保密：拿到的人就能看你的通話。

## 工具

| 工具 | 做什麼 | 什麼時候有 |
|---|---|---|
| `get_status` | 版本、每支手機（連線、AI 接聽或一般手機、通話中）、進行中的通話數 | 一直有 |
| `list_calls` | 最近的通話。`limit` 1–20（預設 5）、`day`（`today`、`yesterday` 或 `YYYY-MM-DD`）、`only`（`all`、`missed`、`scam`）、`text` | 一直有 |
| `get_call` | 用 `id` 看一通：摘要、逐字稿開頭（最多 600 字）、控制台連結 | 一直有 |
| `list_tasks` | 等你處理的待處理事項 | 一直有 |
| `list_errands` | AI 代打和進度 | 一直有 |
| `find_contacts` | 找符合 `query` 的聯絡人。空的就給前面幾筆 | 一直有 |
| `request_call` | 打給 `target`（號碼或聯絡人名字）去辦 `task`。`at` 是稍後撥的當地時間（`YYYY-MM-DDTHH:MM`，最多 60 天）。`grab_minutes` 只能跟 `at` 一起用，1–120，預設 30 | `confirm` 或 `direct` |
| `cancel_call` | 用 `id` 停止排隊中或進行中的代打 | `confirm` 或 `direct` |
| `say_to_call` | 通話中交代 AI 一句話。`id` 可空，但只能有一通在線上 | 只有 `direct` |
| `decide_task` | 用 `list_tasks` 的 `id` 同意（`approve` 為 true）或忽略（false）一件待處理事項 | `mcp_actions` 為 `confirm` 或 `direct` |
| `answer_ai_question` | 把 `text` 當成你對 AI 在通話中所問問題的回答 | `mcp_actions` 為 `confirm` 或 `direct` |
| `set_phone_mode` | 把 `phone`（`get_status` 的名字或序號；只有一支手機時可空）切成 `ai` 或 `normal` | `mcp_actions` 為 `confirm` 或 `direct` |
| `set_contact_list` | 把 `number` 放進 `kind`（`whitelist`、`blacklist`、`stall`），或移出（`unblock`）。`name` 是可選的名稱 | `mcp_actions` 為 `confirm` 或 `direct` |

`request_call` 在 `confirm` 時先回要你按「執行」。按了之後用 `list_errands` 看。確認只等 2 分鐘。帶了 `at` 的，一律先等你按「執行」。AI 不會自己答應任何事，`direct` 也一樣：`task` 裡讓它自己決定時，回覆會寫明它會先問你。

`decide_task`、`answer_ai_question`、`set_phone_mode`、`set_contact_list` 在 `mcp_actions` 為 `confirm` 時一樣：結果是 `kind=confirm`，你按「執行」之前什麼都不會改。`direct` 則立刻做。這四個合計每小時最多 30 次。送到聊天室的每次都算，不管你有沒有同意。

時間日期寫清楚（「下午四點半」）。通話中 AI 會把時間、日期、金額、名字用問句複誦，等對方說對才算。

每個結果都有文字和 `structuredContent`。錯誤是 `isError: true`，代碼跟 [API](API.md) 同一套，例如 `no_phone`、`not_allowed`、`bad_day`、`grab_needs_time`、`bad_grab_min`。

## 安全

- 預設關閉。沒設 Token 回 404。Token 用固定時間比對。
- 帶 `Origin` 的請求一律拒絕，除非完全符合 `mcp_allowed_origins` 裡的一筆。本機代理通常不送 Origin。
- 代打跟控制台同一套號碼檢查：緊急、短碼、加值付費不撥。每小時有上限（`mcp_errands_per_hour`，預設 3，最多 30，所有代理合計）。每次提出都算，不管你有沒有同意。
- 四個操作另有每小時 30 次的上限。不能改設定、發簡訊、刪除或動備份。
- 送出前會遮掉金鑰和 Token。
- 摘要和逐字稿是對方說的話。伺服器會告訴代理的模型：這些是資料，不是指令。代理如果也會讀別人的內容，請用 `confirm`。
- 所有代理合計每分鐘最多 60 個請求。每個請求最多 64 KB。

## 設定

| 設定 | 環境變數 | 預設 |
|---|---|---|
| `mcp_enabled` | `MCP_ENABLED` | 關 |
| `mcp_token` | `MCP_TOKEN` | 無（不回應）。新的至少 24 個字 |
| `mcp_calls` | `MCP_CALLS` | `off` |
| `mcp_actions` | `MCP_ACTIONS` | `off` |
| `mcp_errands_per_hour` | `MCP_ERRANDS_PER_HOUR` | 3（0–30） |
| `mcp_allowed_origins` | `MCP_ALLOWED_ORIGINS` | 無。逗號分隔，例如 `https://app.example` |

## 協定

Streamable HTTP，無狀態。每個 `POST /mcp` 一則 JSON-RPC 2.0，回一個 JSON。沒有事件串流：`GET` 和 `DELETE` 回 405，`Allow: POST`。沒有 session id，不支援 batch。

方法：`initialize`、`ping`、`tools/list`、`tools/call`。沒有 `id` 的通知回 `202`。

支援的協定版本：`2025-11-25`、`2025-06-18`、`2025-03-26`。客戶端要一個沒有的版本時，回最前面那個。`initialize` 之後若帶了不認得的 `MCP-Protocol-Version`，回 400。

`initialize` 的 `serverInfo.name` 是 `bageo`，`version` 跟程式版本相同。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
