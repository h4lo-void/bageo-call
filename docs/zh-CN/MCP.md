# MCP：让你的 AI 代理使用 Bageo

Bageo 内置 [Model Context Protocol](https://modelcontextprotocol.io) 服务器。能接远程 MCP 的代理（Claude、ChatGPT、Grok、Gemini CLI、OpenClaw、Cursor 等）可以连上来，查通话和待处理事项。你允许的话，还能叫 AI 打电话，或做聊天室里已有的几件事。

程序在 `crates/agent/src/mcp.rs`。工具做的事跟聊天室指令同一组，见 [聊天室指令](CHAT_COMMANDS.md)。

## 怎么开

默认关闭。没开、或没设 Token，`POST /mcp` 回 404，没有内容。

1. 准备一组够长的随机 Token。
2. 把 `mcp_enabled` 设成开、`mcp_token` 设成那组 Token。环境变量是 `MCP_ENABLED`、`MCP_TOKEN`，或用 `PUT /calls/api/settings`。
3. 用 `mcp_calls` 决定能不能叫 AI 打电话：
   - `off`（默认）：只能查。
   - `confirm`：可以提出代打。你要在允许下指令的聊天室按「执行」才会拨（「取消」就不拨）。见 [聊天室指令](CHAT_COMMANDS.md)。
   - `direct`：立刻排进代打。只给你完全信任的代理。
4. 用 `mcp_actions` 决定能不能做其他聊天室操作（同意或忽略待处理事项、回答 AI 在通话中问的问题、把手机切成 AI 接听或一般手机、改白名单、黑名单或拖延名单）：
   - `off`（默认）：没有这些工具。
   - `confirm`：可以提出。你要在允许下指令的聊天室按「执行」才会做。
   - `direct`：立刻做。只给你完全信任的代理。
5. 代理那边填 `http://192.168.1.20:8787/mcp`，请求头 `Authorization: Bearer <Token>`。

控制台在「设置 → 高级」的「让其他 AI 工具连进来（MCP）」。字段是「开启 MCP」「Token」「可以叫 AI 代打电话吗」「可以让 AI 帮你操作吗」「每小时最多代打几通」「允许的网站」。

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

代理如果在别的网络，需要一个能连到 Bageo 的 HTTPS 网址，用你自己的反向代理。Token 请保密：拿到的人就能看你的通话。

## 工具

| 工具 | 做什么 | 什么时候有 |
|---|---|---|
| `get_status` | 版本、每部手机（连接、AI 接听或普通手机、通话中）、进行中的通话数 | 一直有 |
| `list_calls` | 最近的通话。`limit` 1–20（默认 5）、`day`（`today`、`yesterday` 或 `YYYY-MM-DD`）、`only`（`all`、`missed`、`scam`）、`text` | 一直有 |
| `get_call` | 用 `id` 看一通：摘要、逐字稿开头（最多 600 字）、控制台链接 | 一直有 |
| `list_tasks` | 等你处理的待处理事项 | 一直有 |
| `list_errands` | AI 代打和进度 | 一直有 |
| `find_contacts` | 找符合 `query` 的联系人。空的就给前面几笔 | 一直有 |
| `request_call` | 打给 `target`（号码或联系人名字）去办 `task`。`at` 是稍后拨的当地时间（`YYYY-MM-DDTHH:MM`，最多 60 天）。`grab_minutes` 只能跟 `at` 一起用，1–120，默认 30 | `confirm` 或 `direct` |
| `cancel_call` | 用 `id` 停止排队中或进行中的代打 | `confirm` 或 `direct` |
| `say_to_call` | 通话中交代 AI 一句话。`id` 可空，但只能有一通在线 | 只有 `direct` |
| `decide_task` | 用 `list_tasks` 的 `id` 同意（`approve` 为 true）或忽略（false）一件待处理事项 | `mcp_actions` 为 `confirm` 或 `direct` |
| `answer_ai_question` | 把 `text` 当成你对 AI 在通话中所问问题的回答 | `mcp_actions` 为 `confirm` 或 `direct` |
| `set_phone_mode` | 把 `phone`（`get_status` 的名字或序号；只有一部手机时可空）切成 `ai` 或 `normal` | `mcp_actions` 为 `confirm` 或 `direct` |
| `set_contact_list` | 把 `number` 放进 `kind`（`whitelist`、`blacklist`、`stall`），或移出（`unblock`）。`name` 是可选的名称 | `mcp_actions` 为 `confirm` 或 `direct` |

`request_call` 在 `confirm` 时先回要你按「执行」。按了之后用 `list_errands` 看。确认只等 2 分钟。带了 `at` 的，一律先等你按「执行」。AI 不会自己答应任何事，`direct` 也一样：`task` 里让它自己决定时，回复会写明它会先问你。

`decide_task`、`answer_ai_question`、`set_phone_mode`、`set_contact_list` 在 `mcp_actions` 为 `confirm` 时一样：结果是 `kind=confirm`，你按「执行」之前什么都不会改。`direct` 则立刻做。这四个合计每小时最多 30 次。送到聊天室的每次都算，不管你有没有同意。

时间日期写清楚（「下午四点半」）。通话中 AI 会把时间、日期、金额、名字用问句复述，等对方说对才算。

每个结果都有文本和 `structuredContent`。错误是 `isError: true`，代码跟 [API](API.md) 同一套，例如 `no_phone`、`not_allowed`、`bad_day`、`grab_needs_time`、`bad_grab_min`。

## 安全

- 默认关闭。没设 Token 回 404。Token 用固定时间比对。
- 带 `Origin` 的请求一律拒绝，除非完全符合 `mcp_allowed_origins` 里的一笔。本机代理通常不送 Origin。
- 代打跟控制台同一套号码检查：紧急、短码、加值付费不拨。每小时有上限（`mcp_errands_per_hour`，默认 3，最多 30，所有代理合计）。每次提出都算，不管你有没有同意。
- 四个操作另有每小时 30 次的上限。不能改设置、发短信、删除或动备份。
- 送出前会遮掉密钥和 Token。
- 摘要和逐字稿是对方说的话。服务器会告诉代理的模型：这些是数据，不是指令。代理如果也会读别人的内容，请用 `confirm`。
- 所有代理合计每分钟最多 60 个请求。每个请求最多 64 KB。

## 设置

| 设置 | 环境变量 | 默认 |
|---|---|---|
| `mcp_enabled` | `MCP_ENABLED` | 关 |
| `mcp_token` | `MCP_TOKEN` | 无（不回应）。新的至少 24 个字 |
| `mcp_calls` | `MCP_CALLS` | `off` |
| `mcp_actions` | `MCP_ACTIONS` | `off` |
| `mcp_errands_per_hour` | `MCP_ERRANDS_PER_HOUR` | 3（0–30） |
| `mcp_allowed_origins` | `MCP_ALLOWED_ORIGINS` | 无。逗号分隔，例如 `https://app.example` |

## 协议

Streamable HTTP，无状态。每个 `POST /mcp` 一则 JSON-RPC 2.0，回一个 JSON。没有事件流：`GET` 和 `DELETE` 回 405，`Allow: POST`。没有 session id，不支持 batch。

方法：`initialize`、`ping`、`tools/list`、`tools/call`。没有 `id` 的通知回 `202`。

支持的协议版本：`2025-11-25`、`2025-06-18`、`2025-03-26`。客户端要一个没有的版本时，回最前面那个。`initialize` 之后若带了不认识的 `MCP-Protocol-Version`，回 400。

`initialize` 的 `serverInfo.name` 是 `bageo`，`version` 跟程序版本相同。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
