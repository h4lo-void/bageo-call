# Bageo 怎么运作

Bageo 让 AI 用你的真实号码接电话、打电话。这一页跟着一通电话走一遍：手机响铃、你电脑上的程序、Gemini Live，再回到手机。要改程序，或想用别的东西代替手机，先读这页。

路由与字段见 [API](API.md)。提示词怎么组，见 [提示词](PROMPTS.md)。

## 全貌

没有数据库，没有消息队列，也没有项目自己的云端服务。

1. **一部已 root 的 Android 手机**，插着你的 SIM。它接电话、拨号、传声音，不做决定。
2. **Bageo 程序**：你电脑上的一个 Rust 程序。什么时候接、怎么跟 Gemini 说话、摘要、联系人、待处理事项、AI 代打、通知，都在这里。
3. **控制台**：内置在程序里的网页，内置九种语言。

```mermaid
flowchart LR
    subgraph phone["Android 手机（已 root）"]
        app["Bageo App"]
    end
    subgraph pc["你的电脑"]
        agent["Bageo 程序"]
        data[("data/calls")]
        ui["控制台"]
    end
    other(["来电者或受话方"]) <-- "移动网络" --> app
    app <-- "WebSocket<br/>JSON + 16 kHz PCM" --> agent
    agent <-- "音频与工具调用" --> gemini[("Gemini Live<br/>gemini-4-live")]
    agent --> data
    ui <--> agent
    agent -- "你设置的通知" --> notify["通知服务"]
```

## 各个部分

| 部分 | 位置 | 角色 |
|---|---|---|
| 手机 App | [`android/`](../../android) | 接起或拨出、收对方的声音、把 AI 的声音播进通话、回报 SIM、依指示发短信。细节见 [手机端架构](../../android/ARCHITECTURE.md)（英文）。 |
| Root 模块 | `android/magisk/pixelcallai_uplink` | 把 App 装成特权系统 App，开机时设好手机，并运行「AI 接听／普通手机」切换。 |
| Bageo 程序 | [`crates/agent`](../../crates/agent) | 通话、Gemini、录音、摘要、控制台与 API。 |
| 控制台 | `crates/agent/static/calls.html` | 版面。文本在 `static/i18n/`，不写在 HTML 里。 |
| Bageo Status | [`desktop/`](../../desktop) | 选用。桌面系统列程序，在背景带起 Bageo，并显示状态。 |
| 短信转发 | [`tools/sms_forward`](../../tools/sms_forward) | 选用。独立脚本，把手机短信转给 Bageo。 |

### 程序里谁做什么

| 模块 | 负责 |
|---|---|
| `lib.rs` | 启动、手机的 WebSocket、来电状态机、响铃时先连好 Gemini。 |
| `gemini_live.rs` | 每通一条 Live 连接。默认模型 `gemini-4-live`。音频、插话、挂断、推销侦测、代打时等对方接起。 |
| `prompts.rs`、`prompt_book.rs`、`locale.rs` | 按语言和接听身份组提示词。说法从数据包读，不写死在程序里。 |
| `core_pack.rs`、`update_pack.rs`、`pack_update.rs` | 内置 `bageo-core.vpk`。按「检查数据更新」才下载 `bageo-update.vpk`。 |
| `closing.rs` | 在本机判断对方是不是要挂了。 |
| `scenario.rs`、`stall_review.rs`、`scam_db.rs` | 来电情境、拖延前的复审、诈骗词库。 |
| `appointments.rs`、`tasks.rs` | 日程预约、待处理事项、同意之后的短信或 AI 回电。 |
| `booking.rs`、`phone_calendar.rs`、`closures.rs`、`reminders.rs` | 可约时间的规则、手机日历的查询和写入、临时休息、提醒短信。 |
| `errands.rs`、`callback.rs` | AI 代打、`ask_owner`、把拨号和短信送到正确的手机。 |
| `contacts.rs` | 通讯录。号码怎么写都能比对。 |
| `summary.rs` | 通话后的摘要和翻译。默认走 Gemini，也可改成 OpenAI 兼容的服务。 |
| `notify.rs` | 32 种通知服务。 |
| `mcp.rs` | `POST /mcp`，以及 `POST /calls/api/control/inbound`。 |
| `calls.rs`、`calls_http.rs` | 通话记录与控制台 API。 |
| `backup.rs` | 备份、还原、`.bageo` 加密。 |
| `settings_store.rs` | 环境变量加上控制台存的设置。旧的 3.8 模型名称会改成 `gemini-4-live`。 |
| `lan.rs`、`phone_wifi.rs`、`usb_bridge.rs` | 局域网把关、Wi-Fi 配对、USB 的 `adb reverse`。 |
| `extras.rs` | 额外语言包。地区插图内置在 `bageo-art.json.gz`。 |
| `region_voices.rs`、`voice_preview.rs` | 声音菜单与试听。见 [语音](#语音)。 |

## 一通来电

```mermaid
sequenceDiagram
    participant C as 来电者
    participant P as 手机 App
    participant A as Bageo
    participant G as Gemini Live
    C->>P: 响铃
    P->>A: incoming（号码、SIM）
    A->>P: answer_plan
    A->>G: 开连接、准备开场
    P->>A: 接起、开媒体连接
    loop 对话
        P->>A: 对方声音
        A->>G: 对方声音
        G->>A: AI 声音与逐字稿
        A->>P: AI 声音，可混背景音
    end
    A->>P: hangup
    A->>A: 录音、摘要、待处理事项、通知
```

1. **待机。** 每部手机保持一条控制 WebSocket。USB 走 `adb reverse` 到 `8765`。Wi-Fi 见 [API](API.md#手机这一端)。
2. **响铃。** App 回报号码和 SIM。黑名单可以在响铃时直接挂断，或接起播事先做好的拒接语音，两种都不连 Gemini。其他电话回 `answer_plan`，响一下子再接。开了「响铃时先让 AI 准备好」，就先把 Live 连接和开场白做好。
3. **接起。** 媒体连接送上对方的 PCM。有些手机这时才回报 SIM；若因此要换开场语言，准备好的那句会丢掉，改用对的语言。
4. **对话。** 对方的声音送给 `gemini-4-live`，AI 的声音混上背景音送回手机。挂断、黑名单、推销复审不交给模型决定。确认是推销或诈骗、而且开了「陪他聊、拖时间」，会换一条带拖延提示的连接。台湾或韩国的 SIM 接到国外来电时，电信预录提示最多等 7.5 秒；香港 SIM 接到显示 `+852` 的来电，最多等 13 秒，或安静 1.5 秒。
5. **挂断。** 对方道别，或 AI 道别后在线安静，就送 `hangup`。AI 一直没出声就立刻结束，不让对方对着一片安静，并在通知里告诉你。
6. **之后。** 录音存成整通、只有对方、只有 AI。逐字稿送去摘要。对方提出的预约变成一项待处理事项（通话中直接订下的也列在里面）；推销或诈骗电话不产生。其他语言的句子在背景翻译。

## 一通拨出

AI 代打和预约回电走同一条拨出路线。同一个号码一次只打一通。拨出用的脚本只套在这部手机为这项工作回报的那通，不会套到之后打进来的电话。

1. **发起。** 代打来自 `POST /calls/api/errands`（「AI 代打」）。回电来自待处理事项上的同意或不同意，而且你选了 AI 回电。
2. **号码。** 代打不打紧急电话、短码、加值付费号码，也不打写在国际冠码后面的号码。国外号码用 `+`。回电只打给对方本人，只限国内号码。
3. **手机与 SIM。** 代打挑一部在 AI 接听、而且有那个国家 SIM 的手机。没回报过 SIM 的手机不接代打。回电用原本接那通的手机和 SIM。
4. **等真人。** 对方接起并开口之前，Gemini 只收到静音。AI 不对着回铃音打招呼。70 秒都没人出声就算没接。语音菜单最多再等 90 秒。
5. **对话。** 回电把你的答复讲一次就收。代打不会自己决定任何事（`errands/universal.rs` 的 `AI_MAY_DECIDE` 是关的）；要决定时调用 `ask_owner` 或 `check_proposal` 问主人，主人同意哪个方案才答应哪个。你开着这笔代打的即时画面（最近 6 秒内有读取），问题才出现在控制台；开了可下指令的聊天室，也会送到那里。手机独立版若真的贴出这题的通知，也算问到，点通知会开到那一题。有一边问到了才等，从问到起最多 40 秒。都没有，就当作没问到，AI 不能自己挑答案。你打的字（`say`）会先翻成这通电话的语言，再当成指示交给 AI，由它用自己的话转述。翻不出来就照你打的。一通代打最长 10 分钟，9 分 30 秒开始收尾。
6. **排队。** 手机正忙，最多再等 10 分钟（`phone_busy`）。同一个号码前面还有一通，最多等 25 分钟（`number_busy`）。还没结束的代打（含指定时间的）最多 50 笔。
7. **之后。** 代打的逐字稿和交办送到摘要模型。你没回答的问题如果 AI 先答应了，结果改成要你决定。

## AI 什么时候有工具

一般通话时，模型不能中途上网。只有开了查空档（手机独立版的「查手机日历」、联动版的「AI 看电脑日历约时间」）时，能用工具问某个时段能不能约。没有可查的东西时，不该说「我查一下」。

只有两种通话给工具：

- **日程预约**（开了才有；拖延模式没有）：`propose_appointment` 记下对方要的时间。没查日历时，你按同意之前什么都不算数。查手机日历时另有 `check_availability`，对方可改旧预约时还有 `manage_booking`；能不能直接订下看你的设置。
- **AI 代打**：`ask_owner` 问主人。一通最多 5 次。

什么时候挂断、哪些号码不接、哪些号码可以拨、用哪张 SIM，都由程序决定，不由模型决定。

## 语言

通话只用语音模型官方支持的语言。清单在程序里（`crates/packs/src/data.rs` 的 `OFFICIAL_LANGS`，对过 [Gemini Live 的官方页](https://firebase.google.com/docs/ai-logic/live-api/limits-and-specs)）。中文在那份清单上只有普通话。

另外这四种，照程序现在的做法：

| 语言 | 什么时候用 |
|---|---|
| 粤语 | 优先讲粤语的条件：你选了粤语声音，或地区选了「香港／澳门（粤语）」（语言是繁體中文）。香港、澳门的号码或地区本身不会因此改讲粤语。其他情况用普通话；来电者整句讲粤语，AI 会跟着讲。你改选其他语言的声音，就照那个声音。 |
| 埃及阿拉伯语 | 埃及的阿拉伯语通话，开场就用埃及口语。 |
| 爪哇语 | 印尼仍以印尼语开场。对方整句讲爪哇语，AI 才跟着讲。声音菜单会标「爪哇语」。 |
| 瑞士德语 | 瑞士德语区用瑞士的德语声音，开场仍是标准德语。对方讲方言，可以跟着讲。 |

台语、客语：听得懂多少就用普通话回，不改用方言开场或回话。

开场语言看号码和「各 SIM 卡的语言」。手机没回报是哪张 SIM 时，带 `+` 的外国号码仍照那个国家的语言开场，或用那个国家自己的接法。本地、未显示和 `00` 开头的号码仍用你的语言设置。对方第一句清楚的外语就换；正在讲的那一段仍是原本的语言，下一段才换。

## 语音

声音菜单只列当地推荐的几个，其他用搜索框找。试听在 `voice_preview.rs`。

没有整包下载，也没有下载用的路由。以前下载到文件夹里的，启动时清掉（`lib.rs` 调用 `remove_downloaded_packs`）。随程序附的试听样本留着。控制台询问要不要下载其他语言的卡片还在；旧设置里关掉那种询问的记录会留着。整包声音的旧选项不会留。

试听有现成的就直接播，不连 Gemini。没有的，要按「制作试听」（查询参数 `make=true`，也收 `make=1`）才用主人的密钥做一次，之后留在本机。没带 `make` 就不连网。

拒接可以自定义一句文本（`reject_text`，最多 200 个字），所有 SIM 共用，只用在黑名单和拒接未显示号码。留空、做不成或没有密钥，用内置那句。AI 接不了时也播内置那句，通话当下不为了这句连 Gemini。以前选过的声音名称会留着。

## 数据存在哪里

默认在工作目录的 `data/calls/`。设了 `CALLS_DATA_DIR` 就用那个。容器里若已有 `/data/calls`，就用那里。

```text
data/calls/
  config/settings.json          控制台存的设置（密钥是明文）
  index.json                    通话清单
  2026-11-14/<id>.flac          录音（旧的是 .wav）
  2026-11-14/<id>_notes.json    摘要、逐字稿、翻译
  contacts.json                 联系人
  tasks/                        待处理事项
  errands.json                  AI 代打，保留最新 500 笔
  phone_sims.json               每部手机回报过的 SIM
  phone-pairing.key             Wi-Fi 配对密钥
  sms/messages.json             短信
  backups/                      备份（.zip / .bageo）
  packs/                        「检查数据更新」装上的 bageo-update.vpk，以及额外语言包
```

都是 JSON 和音频文件。写入先写临时文件再改名。通话再长也整通录音。硬盘剩余空间少于 512 MiB 加上这通已写的量，或录满 12 小时，就停录，通话照常。

### 内置数据包

提示词和通话数据在内置的 `bageo-core.vpk`（编译时由 `data/prompts/`、`data/words/` 和通话数据建成）。格式来自另一个项目 [cretula](https://github.com/cretula/cretula)，授权跟 Bageo 分开。

「检查数据更新」下载 `bageo-update.vpk`：地区数据、其他语言的通话说法、诈骗词库、以及有改过的提示词。锁定的提示词不会被盖过。词表和简繁转换表不在这包里。每一部分各自判断：比使用中新的部分才应用，旧的或相同的部分跳过，继续用手上那一份（内置的或之前下载的）。没有任何一部分比较新，才算已是最新。正在打的那通电话保持开始时的那一份。

「还原成内置版本」会删掉已下载的更新文件，回到内置的那一份。

地区插图内置（`bageo-art.json.gz`）：国家有自己的插图就用那张，没有就用所属地区那张。控制台九语内置；其他语言是 `lang-<code>.json.gz`，用到才下载。

## 设计取舍

- **语音对语音。** 同一个模型听也讲，不是语音转文本、语言模型、文本转语音串成一条。
- **你的 SIM、你的手机。** 不用 SIP，也不用云端电话。手机协议见 [API](API.md#手机这一端)。
- **有风险的路径一律保守。** 听到不管谁说都是诈骗的话，复审答不出来也照样拖延。SIM 不明的手机不接代打。预约默认等你决定，只有你设成直接答应才会在通话中订下。

## 还挂着的旧路径

`/v1/turn` 和 `/v1/transfer` 还在程序里。那是以前的菜单式系统，不是现在接电话的路。新的集成不要用它们。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
