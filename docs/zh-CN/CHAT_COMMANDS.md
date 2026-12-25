# 在聊天室操作：用 Telegram、Discord、Slack 或 Matrix 遥控 Bageo

人不在控制台前面时，可以在收通知的聊天室里操作 Bageo：

- 查通话记录。
- 叫 AI 代打电话。
- 处理待处理事项。
- 回答 AI 通话中问你的问题。
- 把手机切到 AI 接听或普通手机。

支持 Telegram、Discord、Slack 和 Matrix。其他通知渠道不能聊天，但可以用[一键按钮与指令网址](#其他通知渠道)。

## 怎么开

聊天室指令默认**关闭**，每个聊天室要各自打开。先设好那个聊天软件的通知渠道，再打开指令。

打开的位置都一样：控制台「设置」→「通知」→ 那个渠道。

1. 勾选**允许在这个聊天室下指令**。
2. 在**可以下指令的人**填你的用户 ID。群组、频道和有其他人的聊天室一定要填：没填就没有人能下指令。和机器人的私信可以留空。
3. 按**保存更改**，再传 `/help` 给机器人。

各软件要先准备的事如下。

### Telegram

1. 先设好 Telegram 通知渠道（[通知 → Telegram](NOTIFICATIONS.md#telegram)）。
2. 用户 ID 可以问 **@userinfobot**。

在群组里，机器人只理会指令（`/calls` 或 `/calls@你的机器人`）和回复它自己消息的话。

如果机器人是启动 Bageo 时用环境变量设置的，「设置」→「高级」的「在聊天室操作」会多一个开关：**允许环境变量聊天室下指令**。可以下指令的人用 `TELEGRAM_CONTROL_USERS` 设置，多个 ID 用逗号隔开；也可以用 `TELEGRAM_CONTROL=true` 代替开关。

### Discord

1. 打开 <https://discord.com/developers/applications>，按「New Application」，再打开「Bot」。
2. 在「Bot」页面按「Reset Token」，复制令牌。
3. 同一页把 **Message Content Intent** 打开。没打开的话，机器人读不到你打的字。
4. 邀请机器人：到「OAuth2 → URL Generator」，勾选「bot」，再勾选「View Channels」「Send Messages」「Read Message History」。打开它产生的网址，选你的服务器。
5. 如果是私人频道，也要让机器人在该频道有读写权限。
6. 设置好 Discord 通知渠道（[通知 → Discord](NOTIFICATIONS.md#discord)），填「Bot 令牌」和「频道 ID」。
7. 找频道 ID：先在「用户设置 → 高级」打开开发者模式，再在频道上按右键 →「复制频道 ID」。
8. 找用户 ID：开发者模式打开后，在自己的名字上按右键 →「复制用户 ID」。

### Slack

只有 Slack 可以下指令，Mattermost 不行。

1. 到 <https://api.slack.com/apps> 创建 App（「Create New App → From scratch」）。
2. 打开「Socket Mode」，创建一组 App 级令牌，权限选 `connections:write`。它以 `xapp-` 开头，复制下来。
3. 打开「Event Subscriptions」，在「Subscribe to bot events」加入 `message.channels` 和 `message.im`。
4. 打开「Interactivity & Shortcuts」，把「Interactivity」打开，按钮才按得动。
5. 打开「OAuth & Permissions」，在「Bot Token Scopes」加入 `chat:write`、`channels:history`、`im:history`。
6. 按「Install to Workspace」，复制 Bot 令牌（`xoxb-` 开头）。
7. 把 App 加进要用的频道：在频道里打开「Integrations → Add apps」。
8. 设置好 Slack 通知渠道（[通知 → Slack / Mattermost](NOTIFICATIONS.md#slack--mattermost)），填「Bot 令牌」「App 令牌（下指令）」和「频道 ID」。
9. 找频道 ID：打开频道详细数据，在最下面，`C` 开头。
10. 找成员 ID：个人文件 → ⋮ →「复制成员 ID」。

Slack 会把 `/` 开头的消息当成它自己的指令，所以要写成「`@你的机器人 /help`」。

### Matrix

只能用未加密的聊天室。Element 的私信默认是加密的，请另外开一个聊天室。

1. 创建一个机器人专用的 Matrix 账号。
2. 用它登录 Element，复制令牌：「All settings → Help & About → Advanced → Access Token」。把它当密码保管。
3. 用你自己的账号创建新聊天室，并关掉「Enable end-to-end encryption」。创建后就不能再关。
4. 邀请机器人账号进聊天室，再用机器人账号加入。
5. 在「Room settings → Advanced」找聊天室 ID（`!` 开头）。填聊天室别名（`#名称:example.org`）也可以。
6. 设置好 Matrix 通知渠道（[通知 → Matrix](NOTIFICATIONS.md#matrix)），填「Homeserver 地址」「访问令牌」和「房间 ID」。
7. 可以下指令的人填你的 Matrix ID，例如 `@lee:example.org`（在 Element 的个人数据看得到）。只有你和机器人的聊天室可以留空。

Element 也会把 `/` 开头的消息当成它自己的指令，所以要写成「`@你的机器人 /help`」。

Matrix 没有按钮。要确认时，直接回复 **1** 或 **2**。

## 指令

在 Discord 或 Slack 的频道，以及超过两个人的 Matrix 聊天室里，机器人只理会 `/` 开头的指令、提到它的消息，和回复它自己消息的话。

`1`、`#2` 这种编号，指的是这个聊天室最近一次列出的清单（`/calls`、`/tasks`、`/errands`、`/status`）。

| 指令 | 做什么 |
|---|---|
| `/help` | 列出指令 |
| `/status` | Bageo 版本、每部手机的状态、进行中的通话 |
| `/calls [笔数] [today\|yesterday\|YYYY-MM-DD] [missed\|scam] [关键字或号码]` | 最近的通话，一通一行。默认 5 笔，最多 20 |
| `/call <#>` | 某一通：摘要、逐字稿开头（最多 600 字）、控制台链接 |
| `/tasks` | 等你处理的待处理事项 |
| `/confirm <#>`・`/ignore <#>` | 同意或忽略待处理事项，跟控制台上按一样 |
| `/errand [日期 时间] <号码或联系人> <要办的事>` | 叫 AI 帮你打电话，例如 `/errand 0912345678 订今晚七点两位`。名字有空格请加引号；前面加日期和时间（例如 `12/1 08:00`）就是排到那时候再打 |
| `/errands` | AI 代打的电话与结果 |
| `/cancel [#]` | 停止 AI 代打（不填编号 = 正在进行的那通） |
| `/say [#] <內容>` | 通话中交代 AI 一句话 |
| `/answer <內容>` | 回答 AI 问你的问题 |
| `/mode <手机> ai\|normal` | 切换手机模式（`ai` = AI 接听，`normal` = 普通手机）。手机写名称，或 `/status` 里的编号 |
| `/contacts <名字>` | 找联系人 |
| `/block <号码> [名称或原因]` | 加入黑名单 |
| `/stall <号码> [名称或备注]` | 加入拖延名单 |
| `/white <号码> [名称或备注]` | 加入白名单 |
| `/unblock <号码>` | 从黑名单或拖延名单移除，恢复正常接听 |

也可以直接打字，不用记指令，例如：

- 「帮我打给 0912345678 订今晚七点两位」
- 「昨天有谁打来」
- 「把 0912345678 加进黑名单」

一般文本会交给 Gemini 转成上面的指令，用的是「设置」→「基本设置」里的 Gemini API 密钥。没有密钥时，机器人会请你改用 `/help` 看指令。

## 哪些事会先问你

这几件事会先回一则摘要，附**运行／取消**按钮（也可以回复 **1**／**2**），你按了才做：

- 拨电话。
- 切换手机模式。
- 同意或忽略待处理事项。
- 一般文本被读成「要 AI 在通话中说的话」或「回答 AI 的问题」。直接打 `/say` 或回复那则问题，则会立刻送出。

确认的规则：

- 只等 **2 分钟**，过了就作废。
- 只有下指令的人、在同一个聊天室才能确认，而且只能用一次。
- 新的请求会取代旧的。已经在控制台或卡片上处理过的待处理事项，不会被改掉。
- 拨电话前的检查跟控制台一样：紧急电话、短码和加值付费号码一律不拨，要有那个号码国家的 SIM 卡等等。

## AI 通话中问你的问题

AI 代打时拿不准、要你决定，会先问你，再继续讲电话。问题会传到所有开了指令的聊天室，AI 列的选项会变成按钮。

- 40 秒内点击按钮，或回复那则消息。
- 控制台照样能答，先回答的算数。
- 你要正在看那通代打的即时画面（AI 代打页）才算数；控制台开着但停在别的页面，不算。
- 手机独立版若真的贴出这题的通知，也算问到。从贴出起有 40 秒，点通知会开到那一题。通知没贴出就不算。电脑连动版没有这则通知。
- 没有开了指令的聊天室可以送、你也没在看那通代打、手机也没贴出通知时，AI 不会干等，会记下还没决定的事就收尾。
- 问题会送到开了指令的聊天室、控制台，以及手机独立版自己的通知。不会走一般通知渠道。

AI 代打的结果照旧用一般通知送出。

## 安全

- 默认关闭，每个聊天室各自一个开关。
- 其他聊天室或其他人传来的消息**完全不回复**（只记在日志），别人无从知道这个机器人存在。
- 每个聊天室有两个上限，在「设置」→「高级」的「在聊天室操作」：
  - **每个聊天室每小时最多代打几通**：默认 5，最多 30，0 = 只能在控制台叫。
  - **每个聊天室每分钟最多几条消息**：默认 20，超过就安静到这一分钟结束。
- 代打的号码检查、SIM 卡规则、排队跟控制台创建的完全一样。
- 回复不会带出密钥或密码，逐字稿只给一小段。
- 只有你自己传的那句话会被当成指令。通话逐字稿、摘要、对方说的话都不会交给读你消息的模型，所以电话里说的话不会变成指令。
- 在群组、频道或有其他人的聊天室，只有**可以下指令的人**里的人能用。没填名单就没有人能用。和机器人的私信不用填名单：Telegram、Slack、Discord 的私信，或只有你和机器人的 Matrix 聊天室。
- 这份名单也套用在待处理事项卡片的按钮上。

### 设置名称对照

| 控制台 | 配置文件字段 | 环境变量 | 默认 |
|---|---|---|---|
| 渠道的「允许在这个聊天室下指令」 | `control` | — | 关 |
| 渠道的「可以下指令的人」 | `control_users` | — | 群组没填就没有人；私信不用填 |
| 「允许环境变量聊天室下指令」 | `telegram_control` | `TELEGRAM_CONTROL` | 关 |
| （环境变量设置的 Telegram 机器人专用） | `telegram_control_users` | `TELEGRAM_CONTROL_USERS` | 群组没填就没有人 |
| 每个聊天室每小时最多代打几通 | `control_errands_per_hour` | `CONTROL_ERRANDS_PER_HOUR` | 5（0 到 30） |
| 每个聊天室每分钟最多几则消息 | `control_commands_per_minute` | `CONTROL_COMMANDS_PER_MINUTE` | 20（1 到 120） |

## 其他通知渠道

不能聊天的通知渠道，也能交互：

- **一键按钮：** 填好「设置」→「通知」的「通知里的地址」后，每通电话的摘要和日程预约通知会附上按钮或链接（加入黑名单、设为拖延、加入白名单、同意、不同意、取消预约）。每个链接只能用一次，7 天后失效。各渠道怎么呈现，见[通知](NOTIFICATIONS.md)。
- **指令地址：** Home Assistant、n8n、Apple 捷径这类工具可以直接把文本指令送给 Bageo，用法见 [API](API.md#通知)。

AI 代理（Claude、ChatGPT 等）可以通过 MCP 使用同一组动作：见 [MCP](MCP.md)。

## 测试程度

Discord、Slack、Matrix 只用仿真的服务器测试过，还没在真实账号上试过。

## 给开发者

指令、检查、确认和上限都在 `crates/agent/src/control/`。要接新的聊天软件，只要写一层薄薄的转接：把消息转成 `control::Inbound` 交给 `Controller::handle`，或直接调用 `POST /calls/api/control/inbound`。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
