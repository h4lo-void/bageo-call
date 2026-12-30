# 通知：通话摘要传到 Telegram、LINE、Discord、Email 等 32 种渠道

AI 接完电话，挂断几秒后，你的手机就会收到一则摘要：谁打来、要做什么、AI 怎么回、你要处理什么。

Bageo 也会在来电、黑名单来电、通话中插播、AI 回电、AI 代打等时候通知你（完整清单见[你会收到哪些消息](#你会收到哪些消息)）。

支持 32 种服务，从 Telegram、LINE、Teams、Signal 到企业微信、ntfy、Home Assistant、Email，以及你自己的 Webhook。

**一分钟设置好：**

1. 打开「设置 → 通知」。
2. 在「通知渠道」下选一个服务，按「添加渠道」。
3. 填好字段。各服务要填什么，见[各项服务](#各项服务)。
4. 按「发送测试」，确认有收到。
5. 按「保存更改」。

**先知道这几件事：**

- 渠道可以加好几个（最多 30 个），每则消息都会送到所有启用的渠道。
- 每个渠道可以取名称（例如「家人群组」）。想暂时停用，关掉「启用」就好，不用删除。
- 网址和令牌保存后，控制台只显示提示，不会再完整显示。编辑时字段留空，就保留原本的值；只改网址不重填令牌，令牌不会送到新的网址，要重新输入。
- 最上面的「发送通知」关掉后，通话相关的通知都会停，渠道不会被删除。
- 手机独立版的「所有手机通知」只管手机上的通知，这里的渠道照旧（见[设置参考](SETTINGS.md#通知)）。
- 用 API 传的消息（见[发送你自己的消息](#发送你自己的消息)），例如转发的短信，不受「发送通知」影响。
- 消息用「通知和摘要的语言」撰写，跟 AI 对来电者讲什么语言无关。
- 太长的消息会依各服务的上限截短。
- 哪个渠道失败，「发送测试」会显示该服务的回应。

## 消息长什么样子

一则来自联系人的通话摘要：

```text
通话摘要 · 小杰
号码：0912345678
手机：Pixel 8
时间：11月12日 18:02

对方：小杰（朋友）
事情：明天中午要不要一起吃饭？
AI 回复：说听起来不错，没有敲定时间
要处理：回电给小杰确认
日历：和小杰吃午餐 (11/13 12:00)
https://calendar.google.com/calendar/render?action=TEMPLATE&…
通话记录／录音：http://192.168.1.20:8787/calls/#call=…
```

- 标题：打来的人在「联系人」里时，后面会加名字。
- 日历那几行：通话中讲定了日期、而且「建议日历日程」开着时才会出现（[设置参考](SETTINGS.md#摘要与日历)）。链接会打开你在网页上按「添加到日历」时选的那一家；还没选过就不附链接。
- 最后一行：连到这通电话的网页。Bageo 有其他设备打得开的网址时才会出现：可以是「设置 → 通知」里的「通知里的地址」，或控制台对局域网开放时自动带入的网址（Docker 里不会自动带入）。见[从其他设备使用控制台](SETTINGS.md#从其他设备使用控制台)。
- AI 没接上时，摘要会写是额度用完还是密钥无效，以及下一步怎么做。

## 你会收到哪些消息

| 标题 | 什么时候 | Webhook `event` |
|---|---|---|
| 来电 | 电话被接起来。 | `incoming` |
| 去电 | Bageo 自己拨出电话：AI 代打、预约回电。 | `outgoing` |
| 黑名单来电 | 黑名单上的号码打来。消息会写是响铃时直接拒接，还是接起来播语音，以及原因。 | `blocked` |
| 通话摘要 | 通话结束几秒后：谁、什么事、AI 怎么回、你要处理什么，以及链接。 | `summary` |
| 通话中插播未接 | 通话中又有第二通打进来，手机把它拒接了（对方听到忙线）。 | `call_waiting` |
| 同一号码连续来电 | 同一个号码一分钟内一直打来。你会收到一则说明又打了几通的消息，不会每通都通知。 | `repeat_calls` |
| AI 回电 | AI 打给来电者告知预约结果。消息写结果和那通电话的摘要。 | `ai_callback` |
| AI 代打 | 你交办的 AI 代打结束，或没能开始。 | `ai_errand` |
| 新手机：请测试通话声音、通话声音测试结果、通话声音出问题 | 新手机需要测试电话、测试结果、声音后来变差。见[新手机第一次使用](PHONE.md#新手机第一次使用测试通话声音)。 | `audio_fit` |
| 预约待你确认 | 对方跟 AI 约了时间。见[日程预约](#日程预约)。 | `appointment_pending` |
| 已排入预约 | AI 在通话中直接订下预约。之后预约有变动或提醒短信没发到，也用这个 `event`。 | `appointment_booked` |
| 来电已转到你的手机 | 白名单的人打来，而且「转接方式」是不接、直接转到你的手机。 | `whitelist_direct_transfer` |
| 来电急事通知 | 白名单的人打来、AI 先接，对方说有急事时。 | `whitelist_urgent_transfer` |
| 语音留言 | 存下一则语音留言。 | `voicemail` |
| 测试通知 | 你按了「发送测试」。 | `test` |
| 新短信 | 选用的[短信转发工具](../../tools/sms_forward/README.md)（英文）转来的短信。 | `event` |
| 自动备份失败 | 调度备份失败。 | `event` |

同一个号码一直打来，不会刷屏：每个号码一分钟内，「来电」「黑名单来电」「通话中插播未接」各最多通知两次，之后用一则「同一号码连续来电」告诉你又打了几通。其他消息不受影响。

通话中插播的消息：

```text
通话中插播未接：0912345678（Pixel 9）
时间：11月14日 18:02
```

## AI 代打中问你

AI 代打的通话中遇到要你决定的事，会先问你，最多等 40 秒。问题会出现在这些地方，不会送到一般的通知渠道：

- 聊天室：开了「允许在这个聊天室下指令」的聊天室（见[在聊天室操作](CHAT_COMMANDS.md)）。有选项的话，每个选项是一个按钮。
- 控制台：「AI 代打」页的提问框，你正开着那通代打时才会出现。
- 手机独立版：手机自己的通知，而且要真的贴出来才算。点通知会开到那一题，从贴出起有 40 秒。通知没贴出就不算。电脑连动版没有这则通知。

先回答的算数。没有聊天室可以送、你也没在看那通代打、手机也没贴出通知时，AI 不会干等，会记下还没决定的事就收尾，结果再用「AI 代打」通知告诉你。

## 日程预约

开了「日程预约」（[设置参考](SETTINGS.md#摘要与日历)）后，对方跟 AI 约了时间、等你决定的那通电话，摘要下面会多一行，每个渠道都收得到：

```text
预约待你确认：11/14（周六）15:00–16:00 看房 — 到网页确认：http://192.168.1.20:8787/calls/#call=…
```

**在网页上决定：**

1. 打开「通话」页，找最上方的「待处理事项」，或打开那通电话的详情。
2. 选怎么告诉对方：「发短信」、「AI 回拨」或「不通知对方」。
3. 按「同意」或「不同意」。

- 没有其他设备打得开的网址时，这行改写「到网页控制台确认」。
- 完全没设通知渠道时不会推送，预约照样在网页上等你。
- 其他渠道（Telegram 以外）的通知，会附「同意」「不同意」两个一键链接或按钮。这类一键链接 7 天内有效，过期请到网页上决定。

**在 Telegram 上一键决定：** 用环境变量 `TELEGRAM_BOT_TOKEN` 和 `TELEGRAM_CHAT_ID` 指定了 Telegram Bot（见[改用环境变量设置](#改用环境变量设置)）时，等你决定的预约会另外收到一张有按钮的卡片：

```text
预约待确认

号码：0912345678
时间：11/14（周六）15:00–16:00
事由：看房
称呼：王先生
手机：Pixel 8
短信：按同意或不同意后会传短信告诉对方
网页确认：http://192.168.1.20:8787/calls/#call=…
[同意] [不同意]
```

「短信」那一行照这个号码的预约回复方式写，也可能是：

- 「不会传（设置里「发短信告诉对方」没开）」
- 「对方号码收不到短信，请自己回电」

卡片上按的是默认的回复方式；想换方式，请到网页上决定。按了之后，Bot 会回复结果，例如「已同意预约」「已婉拒预约」「已发短信给 0912345678」。短信没传出时会说原因（例如「手机没连线」），网页上那笔预约会出现「重发短信」。因为手机没信号而没发出的预约短短信（一条长度以内），白天会自动再试，发出去就停。

**只有第一次决定算数**，不管在网页、卡片或 [API](API.md#日程预约与任务) 决定。再决定一次会回「这个预约已经处理过了」。

**添加到日历。** 没写进手机日历的预约，Bot 回复、通知和网页里的链接，会打开你选的日历：Google 日历、Outlook.com、Microsoft 365、Yahoo 日历是填好的「新建活动」表单；Apple 日历或 `.ics` 是一个 `.ics` 文件。`.ics` 链接带的是只能开这个文件的密钥，不是你的控制台密码。Bageo 不需要你的日历账号。手机独立版选了「查手机日历」、而且有写入权限时，按「同意」会直接写进手机的日历。电脑联动版不写手机日历，要抄到自己的日历请用这些链接。

**AI 回拨。** 告知结果的 AI 回电用对方在那通电话讲的语言。听不出来时，仍用那通电话的语言。粤语仍照你的设置。等对方接起来出声，说是谁打来、说一次你的回复，然后道别。拨不出去也会通知你。

**推销、诈骗电话不会留下预约。** 通话后才被判定是这类电话时，预约会作废、不发卡片，摘要会写「判定是推销电话，已取消通话中排入的预约」。

## 各项服务

挑一个你每天都会看的 App：

| 服务 | 需要准备 | 常见用途 |
|---|---|---|
| [Telegram](#telegram) | Bot 令牌、聊天 ID | 通用；预约卡片只有它有 |
| [Discord](#discord) | Webhook 网址，或 Bot 令牌和频道 ID | Discord 服务器 |
| [Slack / Mattermost](#slack--mattermost) | Incoming Webhook 网址，或 Bot 令牌和频道 ID | 工作群组 |
| [Microsoft Teams](#microsoft-teams) | Workflow 网址 | 用 Microsoft 365 的公司 |
| [Google Chat](#google-chat) | Webhook 网址 | Google Workspace |
| [Rocket.Chat](#rocketchat) | Webhook 网址 | 自架团队聊天 |
| [Zulip](#zulip) | 服务器网址、Bot 信箱和 API 密钥、频道 | 开源团队聊天 |
| [Webex](#webex) | Bot 访问令牌、聊天室 ID 或信箱 | Cisco Webex |
| [Nextcloud Talk](#nextcloud-talk) | 服务器网址、用户和应用程序密码、对话代码 | 自架 Nextcloud |
| [Synology Chat](#synology-chat) | Webhook 网址 | 群晖 NAS 用户 |
| [LINE](#line) | Channel access token、用户或群组 ID | 台湾、日本、泰国 |
| [Signal](#signal) | 自己架的 signal-cli-rest-api、寄件号码、收件人 | Signal 用户 |
| [ntfy](#ntfy) | 主题 | 自架、Android 推送 |
| [Gotify](#gotify) | 服务器网址、App 令牌 | 自架 |
| [Bark (iOS)](#bark-ios) | 设备密钥 | iPhone 推送 |
| [Pushover](#pushover) | API 令牌、用户密钥 | iOS 与 Android 推送 |
| [Pushbullet](#pushbullet) | 访问令牌 | Android 与电脑推送 |
| [企业微信群机器人（WeCom）](#企业微信群机器人wecom) | Webhook 网址 | 企业微信 |
| [钉钉机器人（DingTalk）](#钉钉机器人dingtalk) | Webhook 网址、加签密钥 | 钉钉 |
| [飞书／Lark 机器人](#飞书lark-机器人) | Webhook 网址 | 飞书、Lark |
| [Server酱（ServerChan）](#server酱serverchan) | SendKey | 推到微信 |
| [PushPlus](#pushplus) | Token | 推到微信（推送加） |
| [PushDeer](#pushdeer) | PushKey | iOS 与 Android 推送，可自架 |
| [WxPusher](#wxpusher) | SPT，或 appToken 加 UID | 推到微信 |
| [Chanify](#chanify) | Token | iOS 与 Android 推送，可自架 |
| [Matrix](#matrix) | Homeserver 网址、访问令牌、聊天室 ID | Element 等 Matrix App |
| [电子邮件（Gmail）](#电子邮件gmail) | Gmail 地址、应用程序密码 | Email |
| [电子邮件（SMTP）](#电子邮件smtp) | SMTP 网址、密码 | 其他任何邮件服务 |
| [Home Assistant](#home-assistant) | 服务器网址、访问令牌、通知服务 | 智能家庭、Companion App |
| [IFTTT Webhooks](#ifttt-webhooks) | Webhooks 密钥、事件名称 | IFTTT Applet |
| [Apprise API](#apprise-api) | 通知网址 | 再连上百种服务 |
| [Webhook (JSON)](#webhook-json) | 网址 | n8n、Zapier、Make、Home Assistant、你自己的程序 |

### Telegram

1. 在 Telegram 跟 **@BotFather** 对话，传 `/newbot`，取个名字。
2. 你会拿到一组 **bot token**，这就是「Bot 令牌」。
3. 打开跟新机器人的聊天窗口，按 **Start**（机器人不能主动先传消息给你）。
4. 跟 **@userinfobot** 对话，它会回你的数字 ID，这就是「聊天 ID（Chat ID）」。
5. 要传到群组，就把机器人加进群组，改用群组 ID（负数）。

| 字段 | 填什么 |
|---|---|
| Bot 令牌 | @BotFather 给的 token |
| 聊天 ID（Chat ID） | 你的数字 ID，或群组 ID |

想收到有按钮的预约卡片，请把同一个 Bot 也用 `TELEGRAM_BOT_TOKEN` 和 `TELEGRAM_CHAT_ID` 指定；同一则消息不会收到两次。

想在这个聊天室查通话记录、叫 AI 代打或处理「待处理事项」，见[在聊天室操作](CHAT_COMMANDS.md)。要先在这个渠道打开「允许在这个聊天室下指令」。

### Discord

1. 打开频道设置 →「集成 → Webhook」。
2. 按「新 Webhook」。
3. 复制 Webhook 网址，贴到「Webhook 地址」字段。

| 字段 | 填什么 |
|---|---|
| Webhook 网址 | `https://discord.com/api/webhooks/…` |

也可以不填 Webhook，改填 Bot 令牌和频道 ID。用机器人还能传私信给你：「频道 ID」填你自己的用户 ID。要下指令就填 Bot 令牌和频道 ID，步骤见[在聊天室操作](CHAT_COMMANDS.md#discord)。

| 字段 | 填什么 |
|---|---|
| Bot 令牌 | 机器人的令牌 |
| 频道 ID | 频道的 ID；要收私信就填你自己的用户 ID |

### Slack / Mattermost

**Slack：**

1. 到 <https://api.slack.com/apps> 创建 App。
2. 打开「Incoming Webhooks」。
3. 按「Add New Webhook to Workspace」。
4. 复制网址。

**Mattermost：** 到「Integrations → Incoming Webhooks」。

| 字段 | 填什么 |
|---|---|
| Incoming Webhook 网址 | `https://hooks.slack.com/services/…` |

也可以不填 Webhook，改填 Bot 令牌和频道 ID。要在 Slack 频道里下指令（只限 Slack，Mattermost 不行），下面三栏都要填，步骤见[在聊天室操作](CHAT_COMMANDS.md#slack)。

| 字段 | 填什么 |
|---|---|
| Bot 令牌 | `xoxb-` 开头的令牌 |
| App 令牌（下指令） | `xapp-` 开头的令牌 |
| 频道 ID | 频道的 ID |

### Microsoft Teams

旧的 Office 365 连接器（`webhook.office.com` 开头的网址）已经停用。这里用的是 **Workflows（工作流程）** 的 Webhook。

1. 在 Teams 打开频道的「…」菜单 →「工作流程」。
2. 选「收到 Webhook 要求时张贴在频道中」，选好团队和频道，做完设置。
3. 复制它显示的网址（含签名，请像密码一样保管）。

| 字段 | 填什么 |
|---|---|
| Workflow 网址 | 第 3 步的网址 |

### Google Chat

需要 Google Workspace 账户，个人 Google 账户不能加 Webhook。

1. 打开聊天室，点聊天室名称。
2. 选「应用程序与集成 → Webhook → 添加 Webhook」。
3. 复制网址。

| 字段 | 填什么 |
|---|---|
| Webhook 网址 | `https://chat.googleapis.com/v1/spaces/…/messages?key=…&token=…` |

### Rocket.Chat

1. 到「管理 → 工作区 → 集成 → 添加 → 传入（Incoming）」。
2. 激活它，选频道和要用哪个用户发文。
3. 保存，复制「Webhook URL」。

| 字段 | 填什么 |
|---|---|
| Webhook 网址 | `https://chat.example.org/hooks/…/…` |

### Zulip

1. 到「个人设置 → Bot → 添加 Bot」创建一个 Bot（类型选「Incoming webhook」就够了）。
2. 让它订阅要发的频道。
3. 在 Bot 卡片上找到它的信箱和 API 密钥。

| 字段 | 填什么 |
|---|---|
| 服务器网址 | 你的组织，例如 `https://example.zulipchat.com` |
| Bot 信箱:API 密钥 | 两者用冒号连起来：`calls-bot@example.zulipchat.com:abc123…` |
| 频道 > 主题，或信箱 | `calls > phone`；只填频道（`calls`）会发到主题「Bageo」；填一个以上的信箱（用逗号分隔）则传私信 |

### Webex

1. 到 <https://developer.webex.com/my-apps> 创建 Bot。
2. 复制它的 **Bot 访问令牌**（只会显示一次）。
3. 把 Bot 加进聊天室。
4. 登录 developer.webex.com，用 Bot 的令牌运行「List Rooms」，查到聊天室 ID。
5. 要传给某个人，就改填对方的信箱。

| 字段 | 填什么 |
|---|---|
| Bot 访问令牌 | Bot 的 token |
| 聊天室 ID 或信箱 | `Y2lzY29zcGFyazovL3Vz…` 或 `someone@example.com` |

### Nextcloud Talk

以一个 Nextcloud 用户的身份发消息，另开一个 Bageo 专用的用户最清楚。

1. 在「个人设置 → 安全性 → 设备与工作阶段」替这个用户创建**应用专用密码**。
2. 把这个用户加进对话。
3. 取对话链接的最后一段当对话代码（`https://cloud.example.org/call/abc123xy` → `abc123xy`）。

| 字段 | 填什么 |
|---|---|
| 服务器网址 | `https://cloud.example.org` |
| 用户:应用程序密码 | `bageo:xxxxx-xxxxx-xxxxx-xxxxx-xxxxx` |
| 对话代码 | `abc123xy` |

### Synology Chat

1. 在 Synology Chat 点大头贴 →「集成 → 传入的 Webhook → 创建」。
2. 选频道并保存。
3. 复制 Webhook 网址。

| 字段 | 填什么 |
|---|---|
| Webhook 网址 | `https://nas.example.org:5001/webapi/entry.cgi?api=SYNO.Chat.External&method=incoming&version=2&token=…` |

Bageo 会检查 HTTPS 凭证。NAS 还在用它自己签的凭证的话，在自家网络里改用 5000 端口的 `http://` 网址。

### LINE

LINE Notify 已停止服务；这里用的是 **Messaging API**。

1. 到 <https://developers.line.biz/console/> 创建 provider 和「Messaging API」channel（会同时创建一个 LINE 官方账号）。
2. 在该 channel 的「Messaging API」分页发行 **channel access token（long-lived）**。
3. 用 LINE App 把这个官方账号加为好友（同一分页有 QR code）。
4. 你的**用户 ID**（`U…`）在「Basic settings」分页的「Your user ID」。
5. 要传到群组，就把官方账号邀进群组，改用群组 ID（`C…`）；群组 ID 要从 webhook 事件取得。

| 字段 | 填什么 |
|---|---|
| Channel access token | 那组 long-lived token |
| 用户或群组 ID | `U…` 或 `C…` |

官方账号的免费方案，每月可发的推送则数有限。

### Signal

Signal 没有 Bot API，所以要通过你自己架的服务器。

1. 自己架一个 [signal-cli-rest-api](https://github.com/bbernhard/signal-cli-rest-api)（一个 Docker 容器）。
2. 把它链接成你自己 Signal 账号的第二台设备，或用另一个号码注册。

| 字段 | 填什么 |
|---|---|
| API 服务器网址 | 容器的地址，例如 `http://signal-api:8080` |
| 寄件号码 | signal-cli 用的号码，国际格式（`+15550100`） |
| 收件人 | 号码（`+15550101`）或群组 ID（`group.…`），用逗号分隔 |

### ntfy

1. 安装 ntfy App。
2. 订阅一个**不容易被猜到**的主题名称。

在公用服务器上，知道名称的人都读得到消息。

| 字段 | 填什么 |
|---|---|
| 服务器 | 留空就是 `https://ntfy.sh`，或填你自己的服务器 |
| 主题（Topic） | 主题名称 |
| 访问令牌（选填） | 只有自架服务器上受保护的主题才需要（`tk_…`） |

### Gotify

1. 在 Gotify 打开「Apps → Create application」。
2. 复制它的 token。

| 字段 | 填什么 |
|---|---|
| 服务器网址 | 你的 Gotify 服务器，例如 `https://gotify.example.org` |
| App 令牌 | 该应用程序的 token |

### Bark (iOS)

1. 打开 iPhone 上的 Bark App。
2. 从范例网址复制设备密钥；范例网址长这样：`https://api.day.app/<device key>/…`。

| 字段 | 填什么 |
|---|---|
| 服务器 | 留空就是 `https://api.day.app`，或填你自己的 bark-server |
| 设备密钥 | App 里的那组 key |

### Pushover

1. 到 <https://pushover.net/apps/build> 创建一个应用程序。
2. 复制它的 API token。
3. 在 Pushover 首页复制你的 user key。

| 字段 | 填什么 |
|---|---|
| API 令牌 | 该应用程序的 token |
| 用户密钥 | Pushover 首页上你的 user key |

### Pushbullet

1. 到 pushbullet.com →「Settings → Account → Create Access Token」。
2. 复制产生的访问令牌。

| 字段 | 填什么 |
|---|---|
| 访问令牌 | `o.…` |
| 设备 ID 或信箱（选填） | 留空＝你所有的设备；填设备 ID（`iden`）只推到那台；填信箱则推给另一位 Pushbullet 用户 |

### 企业微信群机器人（WeCom）

1. 在群组里「添加群机器人」。
2. 复制 webhook 网址。

| 字段 | 填什么 |
|---|---|
| Webhook 网址 | `https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=…` |

### 钉钉机器人（DingTalk）

1. 打开群设置 →「机器人」→「自定义」。
2. 安全设置选「加签」。
3. 把 webhook 和密钥（`SEC…`）都复制下来。

如果改用关键字当安全设置，每则消息都必须含有其中一个关键字；加签比较简单。

| 字段 | 填什么 |
|---|---|
| Webhook 网址 | `https://oapi.dingtalk.com/robot/send?access_token=…` |
| 加签密钥（选填） | `SEC…` 那组值；机器人没设就留空 |

### 飞书／Lark 机器人

1. 打开群组 →「设置 → 群机器人 → 添加机器人 → 自定义机器人」。
2. 复制 webhook 网址（`open.feishu.cn` 或 `open.larksuite.com`）。

不要开签名验证，Bageo 不支持。自定义关键字或 IP 白名单都可以。

| 字段 | 填什么 |
|---|---|
| Webhook 网址 | `https://open.feishu.cn/open-apis/bot/v2/hook/…` |

### Server酱（ServerChan）

从 Server酱网站复制你的 SendKey。

| 字段 | 填什么 |
|---|---|
| SendKey | Turbo 版是 `SCT…`，Server酱³ 是 `sctp…` |

### PushPlus

1. 用微信登录 <https://www.pushplus.plus>。
2. 复制你的 **token**。

| 字段 | 填什么 |
|---|---|
| Token | 你的 token |
| 群组编码（选填） | 填群组编码就发给该群组；留空只发给自己 |

### PushDeer

1. 安装 PushDeer 并登录。
2. 在「Key」添加一把 **Key**。
3. 复制这把 Key。

| 字段 | 填什么 |
|---|---|
| 服务器 | 留空就是 `https://api2.pushdeer.com`，或填你自己的 PushDeer 服务器 |
| PushKey | `PDU…` |

### WxPusher

有两种方式，都在 <https://wxpusher.zjiekou.com>。

**极简推送：**

1. 用微信扫 QR code 关注。
2. 取得你的 SPT（`SPT_…`）。
3. 收件留空。

**应用程序：**

1. 创建应用程序，取得 **appToken**（`AT_…`）。
2. 用微信扫它的 QR code，每个扫过的人都会有一个用户 ID（`UID_…`）。
3. 要发到主题的话，用主题的数字 ID。

| 字段 | 填什么 |
|---|---|
| appToken 或 SPT | `SPT_…` 或 `AT_…` |
| UID 或主题 ID | 只有 appToken 才要填：`UID_…` 和主题数字，用逗号分隔 |

### Chanify

1. 在 Chanify App 里替一个发送者创建 **token**。
2. 复制这个 token。

| 字段 | 填什么 |
|---|---|
| 服务器 | 留空就是 `https://api.chanify.net`，或填你自己的 Chanify 节点 |
| Token | App 给的 token |

### Matrix

1. 创建一个机器人账号。
2. 邀请它进聊天室，并让它加入。
3. 在「Room settings → Advanced」找到聊天室 ID（`!abc…:example.org`）。填聊天室的别名（`#name:example.org`）也可以。

聊天室必须是未加密的：Bageo 读不到加密的聊天室。请另外创建一个没有加密的新聊天室。

| 字段 | 填什么 |
|---|---|
| Homeserver 网址 | `https://matrix.example.org` |
| 访问令牌 | 机器人账号的 access token |
| 聊天室 ID | `!…:example.org` 或 `#name:example.org` |

同一个渠道也能下指令，见[在聊天室操作](CHAT_COMMANDS.md#matrix)。

### 电子邮件（Gmail）

通过 Gmail 的 SMTP 服务器寄送，寄件人名称是「Bageo」。要先准备**应用专用密码**：

1. 在你的 Google 账户打开两步骤验证。
2. 到「安全性 → 两步骤验证 → 应用专用密码」创建一组。

| 字段 | 填什么 |
|---|---|
| Gmail 地址 | 寄件的账号 |
| 应用程序密码 | 16 个字符的应用程序密码 |
| 寄到（空白＝寄给自己） | 收件人 |

### 电子邮件（SMTP）

任何支持 TLS 的邮件服务器都行：iCloud、Yahoo、Fastmail、QQ 邮箱、163、公司的或你自己架的。服务器和登录账号写在同一个字段：

```text
smtp://you@example.com@smtp.example.com:587     STARTTLS（大多数邮件服务）
smtps://you@example.com@smtp.example.com:465    一连接就走 TLS
```

- 最后一个 `@` 前面是登录账号，同时也是寄件地址。
- 账号本身的 `@` 也可以写成 `%40`。
- 465 端口一律是一连接就走 TLS；没写端口就用 587（`smtps://` 则是 465）。
- 服务器要接受 `AUTH LOGIN`，不支持没有 TLS 的连接。

| 字段 | 填什么 |
|---|---|
| smtp://账号@主机 | 如上 |
| 密码 | 账号密码，或邮件服务要求的应用程序密码／授权码 |
| 寄到（空白＝寄给登录账号） | 收件人 |

寄 Gmail 的话，[Gmail](#电子邮件gmail) 渠道要填的字段比较少。

### Home Assistant

通过 Home Assistant 的 **notify** 动作送出，例如送到手机上的 Companion App。

1. 在 Home Assistant：个人数据 →「安全性」→「长期访问令牌」→「创建令牌」。
2. 在「开发者工具 → 动作」找服务：搜索 `notify.`（Companion App 会添加 `notify.mobile_app_<手机名称>`）。

| 字段 | 填什么 |
|---|---|
| 服务器网址 | 留空就是 `http://homeassistant.local:8123`，或填你的网址 |
| 长期访问令牌 | 第 1 步的令牌 |
| 通知服务 | `mobile_app_pixel_9`，前面有没有 `notify.` 都可以 |

### IFTTT Webhooks

1. 到 <https://ifttt.com/maker_webhooks> 链接 Webhooks；「Documentation」会显示你的**密钥**。
2. 创建 Applet：*If* Webhooks →「Receive a web request」，事件名称例如 `bageo_call`，*Then* 选你想做的事。

在 Applet 里，`{{Value1}}` 是标题、`{{Value2}}` 是内容、`{{Value3}}` 是事件（`summary`、`incoming`…）。事件名称要和 Applet 一样。

| 字段 | 填什么 |
|---|---|
| Webhooks 密钥 | 第 1 步的密钥 |
| 事件名称 | `bageo_call` |

### Apprise API

如果你已经在跑 [Apprise API](https://github.com/caronc/apprise-api)，它还能连到上百种服务：

| 字段 | 填什么 |
|---|---|
| 通知网址 | `http://apprise.local:8000/notify/<your config key>` |
| 标签（选填） | 要送到的标签 |

### Webhook (JSON)

给 n8n、Zapier、Make、Home Assistant、Node-RED 或你自己的程序用。Bageo 会用 `POST` 把 JSON 送到你的网址。

有填「Bearer 令牌（可选）」时，会加上 `Authorization: Bearer <token>`。下面是语言设为 English 时的内容：

```json
{
  "event": "summary",
  "title": "Call summary 0912345678",
  "body": "Call summary\nNumber: 0912345678\n…",
  "text": "(same as body)",
  "data": {
    "caller_id": "0912345678",
    "device": "Pixel 8",
    "time": "Nov 12, 18:02",
    "summary": "Caller: Jay (friend)\nAbout: …",
    "contact": ""
  }
}
```

有链接或按钮的消息，还会多 `link` 和 `actions`。

| `event` | 什么时候 | `data` |
|---|---|---|
| `incoming` | 电话被接起来 | `caller_id`、`device`、`time` |
| `outgoing` | Bageo 自己拨出的电话开始响铃 | `caller_id`（拨出的号码）、`device`、`time` |
| `blocked` | 黑名单上的号码打来 | `caller_id`、`device`、`time`、`reason`、`declined`（`true`：响铃时拒接；`false`：接起来播语音） |
| `summary` | 通话结束几秒后 | `caller_id`、`device`、`time`、`summary`、`contact`（不是联系人就是空字符串） |
| `call_waiting` | 通话中第二通打进来被拒接 | `caller_id`、`device`、`time`、`sim_country` |
| `repeat_calls` | 同一个号码一直打来，多出来的通知被合并 | `caller_id`、`count`、`kind`（`incoming`、`blocked` 或 `call_waiting`） |
| `ai_callback` | 日程预约的 AI 回电结束，或拨不出去 | `caller_id`、`device`、`time`、`summary` |
| `ai_errand` | AI 代打结束，或没能开始 | `number`、`device`、`time`、`summary` |
| `audio_fit` | 手机的通话声音需要测试、有测试结果，或变差了 | `device`、`time`、`audio_fit`（`untested`、`ok`、`adjusted`、`problem` 或 `unsupported`） |
| `appointment_pending` | 对方跟 AI 约了时间，等你决定 | `task_id`、`caller_id`、`confirm_url`、`ignore_url` |
| `appointment_booked` | 通话中直接订下预约，或已排入的预约有后续变化 | 预约卡片：`task_id`、`caller_id`、`cancel_url`；后续的文字消息：`{}` |
| `whitelist_direct_transfer` | 手机不接、由电信把来电转到你的手机 | `{}` |
| `whitelist_urgent_transfer` | 来电者说有急事，已马上通知你 | `{}` |
| `voicemail` | 存下一则语音留言 | `caller_id`、`device`、`time`、`seconds` |
| `event` | 通过 API 传的消息 | `null` |
| `test` | 「发送测试」 | `{}` |

收到 `2xx` 回应就算送达。通话的其他内容（逐字稿、录音），请用通话 ID 从 [API](API.md) 取得。

## 发送你自己的消息

你网络上的脚本也能用同一组渠道，例如车库门感应器：

```text
POST /calls/api/notify/send        {"title": "Garage", "body": "Door left open"}
```

- 跟其他 API 一样，要带控制台密码（见 [API](API.md)）。
- `body` 必填；`title` 没填就是「Bageo」。
- 至少一个渠道收下时回 `{"ok": true}`。
- 「发送通知」关着时，这类消息照样会送。

选用的[短信转发工具](../../tools/sms_forward/README.md)（英文）就是用这个方式转发手机收到的短信。

## 改用环境变量设置

给容器和脚本部署用：有三条通知路径可以在启动时指定，不必进控制台。它们会跟控制台的渠道一起使用：

| 环境变量 | 路径 |
|---|---|
| `TELEGRAM_BOT_TOKEN` + `TELEGRAM_CHAT_ID` | Telegram Bot；预约卡片也是由它送出。控制台里有同一个 Bot 和聊天时，不会重复送。 |
| `NOTIFY_WEBHOOK_URL` | 上面的 [JSON Webhook](#webhook-json)，不带令牌 |
| `NOTIFY_GATEWAY_URL` + `NOTIFY_GATEWAY_TAG` | Apprise API 的基底网址；消息送到 `<URL>/notify/<tag>`，标签留空时是 `normal` |

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
