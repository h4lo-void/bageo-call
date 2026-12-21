# API 参考

这一页给要写程序来操作 Bageo 的人。版本看 `GET /health` 的 `version`。

控制台在 `http://192.168.1.20:8787/calls/`。端口是 `AGENT_PORT`，默认 `8787`。没设 `AGENT_HOST` 时，能开的话也听 80 端口（`http://bageo.local/`）。下面的路径都挂在同一个程序上。不认识的 JSON 字段请忽略。

通话怎么走见 [架构](ARCHITECTURE.md)。让别的 AI 代理来用，见 [MCP](MCP.md)。

## 时间

| 哪里 | 格式 |
|---|---|
| 通话记录的 `started_at`、`ended_at` | UTC，RFC 3339，例如 `2026-11-14T07:02:11Z` |
| 日程预约的 `start`、`end` | 当地时间，`YYYY-MM-DDTHH:MM` |
| AI 代打的 `scheduled_at` | 带时差的当地时间，例如 `2026-11-15T19:00:00+08:00` |

## 怎么调用

控制台有密码时，`/calls/api/…` 要带密码，三种写法都可以：

- 请求头 `Authorization: Bearer <密码>`
- 请求头 `X-Calls-Token: <密码>`
- 查询参数 `?token=<密码>`

`POST /calls/api/login` 会设登录 cookie：一般 HTTP 是 `bageo_session`（`Path=/calls`），HTTPS 是 `__Host-bageo_session`（`Secure`，`Path=/`）。有效 30 天。用 cookie 改东西还要带 `X-Bageo-Console: 1`。改密码、密钥、通知要送到哪、`backup_dir`、导出含密钥的备份、`POST /calls/api/backup/file-ticket`、`POST /calls/api/logout-all`、删除数据（`DELETE /calls/api/call/{id}`、`POST /calls/api/calls/clear`、`DELETE /calls/api/sms/{id}`、`DELETE /calls/api/sms/thread`、`POST /calls/api/sms/clear`、`POST /calls/api/backup/delete`），cookie 不够，请求上要再带密码本身，否则 403 `current_password`。

没设密码时，别的设备进不了控制台（API 回 403 `need_password`）。在运行 Bageo 的这台电脑上会要求先设第一组密码（403 `set_password`）。

会改数据的 `POST`／`PUT`，`Content-Type` 必须是 `application/json`（文件本体的导入除外）。这样同一个网络上的其他网页不能用表单代你送出。

经过反向代理时，请照原样送出浏览器的 `Host`，或送 `X-Forwarded-Host`，否则登录 cookie 改东西会一直被要求再输入密码。代理要送 `X-Forwarded-For`；走 HTTPS 再加 `X-Forwarded-Proto`。

```bash
curl -s -H "Authorization: Bearer 你的密码" \
  http://192.168.1.20:8787/calls/api/list
```

每个回应都带 `X-Bageo-Source: h4lo-void/bageo-call`。

## 错误

错误多半是 `{ok: false, code, error}`。请读 `code`。两组例外：切换手机模式回 `{ok, mode, error_code}`；AI 代打的 `error` 和 `code` 放同一个代码。

| HTTP | 什么时候 | 常见的 `code` |
|---|---|---|
| 400 | 不是 JSON、没带 `Content-Type: application/json`、字段不对 | `bad_request`、`invalid_id`、`missing_field`、`no_key`、`unknown_voice`、`unknown_background`、代打的代码 |
| 401 | 没带密码或密码错 | `unauthorized`。内容是 `{"error":"unauthorized","code":"unauthorized","hint":"pass ?token= or Authorization: Bearer"}` |
| 403 | 还没设密码、只有 cookie、设置码错 | `set_password`、`need_password`、`current_password`、`wrong_setup_code` |
| 404 | 找不到这笔 | `not_found`、`task_not_found`、`contact_not_found`、`no_audio`、`no_calendar`、`background_missing` |
| 409 | 跟现况冲突 | `contact_exists`、`call_in_progress`、`sms_not_retryable`、`device_online`、`not_made` |
| 413、415 | 导入太大或不认识 | `file_too_large`、`too_many_rows`、`unsupported_file` |
| 500 | 写不进自己的文件 | `save_failed`、`contacts_save_failed`、`import_failed` |
| 502 | 通知或 Gemini 失败 | `auth_failed`、`network_error`、`ai_failed`、`preview_failed` |

## 健康状态

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/health` | 没带密码只回 `ok`、`version`、`build`。有设密码时，一定要带密码才给完整内容，这台电脑也一样。还没设密码时，只有手机 App 里的控制台看得到完整内容。 |
| GET | `/calls/api/health` | 控制台读的完整内容，一样要密码。 |

完整内容字段很多，含旧路径留下的字段。不认识的请忽略，不要当成现在的功能。

## 页面与登录

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/` | 控制台。 |
| GET | `/calls/mobile`、`/calls/mobile/` | 手机版控制台。 |
| GET | `/calls/i18n/{file}` | 切语言时才抓的文本文件。内置九语以外的，用到才有。 |
| GET | `/calls/manifest.webmanifest`、`/icon-192.png`、`/icon-512.png`、`/apple-touch-icon.png`、`/favicon.ico` | 加到主画面用的图标与清单。 |
| GET | `/` | 手机的 WebSocket 入口。浏览器开会转到 `/calls/`。 |
| GET | `/index` | 转到控制台。 |
| GET | `/favicon.ico` | 图标。 |
| GET | `/calls/api/auth-status` | `{ok, password_set, authenticated, prompt_initial, language}`。还没设密码时 `prompt_initial` 为 true。 |
| POST | `/calls/api/initial-password` | 设第一组密码。只能从这台电脑。Body：`{"password","setup_code"}`。设置码在数据文件夹的 `console-setup-code.txt`（Bageo Status 会读）。错 5 次换一组，一小时最多换 3 次。已有密码时要带那组密码。少了码回 `wrong_setup_code`。 |
| POST | `/calls/api/login` | Body `{}`，密码放在请求头。回登录 cookie。 |
| POST | `/calls/api/logout` | 注销这一次。 |
| POST | `/calls/api/logout-all` | 注销所有登录。要带密码本身。 |

新密码至少 8 个字符，否则 400 `password_too_short`。不能把最后一组密码清掉，否则 `password_required`。

## 通话

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/list` | 通话清单。可筛 `status`、`serial`、`caller`、`q`、`has_voicemail`、`has_transcript`，分页用 `limit`、`offset`。不带 `limit` 就是整份。回 `{ok, calls, total, limit, offset, tasks_by_call, contacts_by_number}`。 |
| GET | `/calls/api/stats` | `{ok, stats: {total, today, voicemails, blocked}}`。 |
| GET | `/calls/api/live` | `{ok, count, calls, contacts_by_number, control_idle_clients, control_idle_serials, normal_mode_serials}`。`contacts_by_number` 是来电者为联系人时的名字。 |
| GET | `/calls/api/call/{id}` | `{ok, call, notes, contact, calendar_link, calendar_links, scam_names}`。`notes` 是通话原文，给模型用的遮罩版不回传。没有这笔回 `not_found`。 |
| DELETE | `/calls/api/call/{id}` | 删除已结束的一笔。还在进行回 409 `call_in_progress`。回 `{ok, id, tasks_deleted}`。 |
| POST | `/calls/api/calls/clear` | 清空已结束的记录。回 `{ok, deleted, tasks_deleted}`。 |
| GET | `/calls/api/export.csv` | 导出 CSV。查询参数同 `list`。 |
| GET | `/calls/api/call/{id}/event.ics` | 这一笔的日历文件。没有行程回 404 `no_calendar`。 |
| POST | `/calls/api/call/{id}/scam-feedback` | Body `{"verdict":"scam"\|"sales"\|"safe"}`，可再带 `typology`。错的回 `invalid_verdict` 或 `invalid_typology`。 |
| POST | `/calls/api/call/{id}/label-dismiss` | 关掉这一通的短标签。Body `{"tag":"scam"\|"sales"\|"stall_list"}`。较轻的关掉就保持关掉；后来判成诈骗再出现一次。现在没有标签回 `not_live`。 |
| GET | `/calls/api/call/{id}/translate` | 读还没翻的逐字稿行。不送模型。 |
| POST | `/calls/api/call/{id}/translate` | 产生逐字稿翻译。空 body 或 `{}` 由摘要服务翻；代打的通话一律不送，回 409 `errand_no_service`（请在手机上翻，或看原文）。`{"lines":[{"i","text"}]}` 存手机自己翻好的，代打也可以，不经过模型。没有要翻的回 `source: "none"`；摘要服务失败回 503 `translate_unavailable`。 |
| GET | `/calls/api/call/{id}/live` | 这一笔的即时内容。 |
| POST | `/calls/api/call/{id}/live/translate` | 由摘要服务即时翻译。Body `{"lines":[{"i","text"}]}`。代打的通话不送，回 409 `errand_no_service`：手机自己翻，不能翻就显示原文。摘要服务失败回 503 `translate_unavailable`。 |
| GET | `/calls/api/audio/{id}` | 整通录音。新的是 FLAC，旧的是 WAV。没有回 404 `no_audio`。 |
| GET | `/calls/api/audio/{id}/listen` | 听的那一轨（AI 说话时对方音量会压低）。 |
| GET | `/calls/api/audio/{id}/tts` | 只有 AI 的声音。 |
| GET | `/calls/api/audio/{id}/remote` | 只有对方的声音。 |
| GET | `/calls/api/audio/{id}/vm` | 语音留言那一段。没有就 404。 |

`call` 里常用的字段：`id`、`serial`、`caller_id`、`started_at`、`ended_at`、`duration_ms`、`status`（`ringing`、`active`、`ended`）、`events`、`summary`、`ended_by`（`remote`、`bageo`、`unknown`）、`ended_why`（`wrap_up`、`time_limit`、`rejected`、`ai_fail` 等）、`sim_country`、`sim_sub_id`。判定是推销或诈骗时有 `scam`：`kind`、`typology`、`source`、`released`。

`notes` 在摘要写好之后才有：`summary`、`dialogue`、`dialogue_translations`（跟逐字稿一行对一笔）、`dialogue_unheard`（对方没听到的字；只有控制台用灰字显示）、`calendar`、`appointment`。

## 设置

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/settings` | `{ok, settings, storage_path, console_url, console_ip_url, …}`。密钥会遮掉，并附 `<name>_set`。 |
| PUT | `/calls/api/settings` | 送一个 JSON 对象，只改你带的字段。改了不用重新启动。没带或空字符串的密钥保留原值；`"<字段>_clear": true` 才清空。`notify_channels` 是整组替换：没列出来的渠道会被删掉。 |
| GET | `/calls/api/packs/regions` | 地区清单，给设置页用。 |

字段名称在 `crates/agent/src/settings_store.rs`。画面上的说明见 [设置参考](SETTINGS.md)。

通话模型是 `gemini-4-live`。已保存的设置里的 `gemini-3.8-live` 和 `gemini-3.8-live-extended-thinking` 会自动改成这个；再送旧名字也会改过去。`gemini_stall_model` 留空，拖延时就跟这通电话用同一个模型。

## 语音

声音菜单只列当地推荐的几个，其他用搜索框找。没有整包可下载。以前下载过的，启动时会清掉。控制台的其他语言仍可下载，跟声音无关。

试听有现成的就直接播，不连网。还没有的，查询参数要带 `make=true`（也收 `make=1`）才会用你的 Gemini 密钥做一次，之后留着用。没带 `make`，或带 `false`、`0`，就不连 Gemini。

自定义拒接句只用于黑名单和拒接未显示号码，所有 SIM 共用。设置项 `reject_text` 留空表示用内置那句；保存时会清掉看不见的字，最多 200 个字。留空、做不成或没有密钥，用内置那句。AI 接不了时也播内置那句，不用你写的那句。

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/preview` | 试听，回一段音频文件。查询参数可带 `voice`（或 `none` 只听背景）、`ambience`、`level`（1 低、2 中、3 高）、`lang`、`clip=reject`（拒接语音）、`text`（`clip=reject` 时这次要念的字；没带用已存的，空的用内置那句）、`make`（`true` 或 `1` 才制作）。没带的其他项用已存的设置。还没做过回 409 `not_made`。没有密钥回 400 `no_key`。不认识的声音回 400 `unknown_voice`，不认识的背景回 400 `unknown_background`，背景音文件没加载回 404 `background_missing`，做不出来回 502 `preview_failed`。 |
| GET | `/calls/api/reject-words` | 查已存的自定义拒接句。只看本机，不连网，也不会开始制作。回应的 `status` 是 `empty`（没写）、`not_made`（尚未制作）、`making`（制作中）、`ready`（已做好）、`failed`（制作失败）或 `no_key`（缺少密钥）。 |
| POST | `/calls/api/reject-words` | 要求制作已存的自定义拒接句。要带 `Content-Type: application/json`，否则 400 `bad_request`。有文本和密钥，且目前既没有成品也没有在制作，才会排入。回应格式和 GET 相同。 |

选了粤语声音，或地区选「香港／澳门（粤语）」，通话才优先讲粤语。埃及阿拉伯语、爪哇语、瑞士德语的声音会标在菜单上，用法见 [架构](ARCHITECTURE.md#语言)。

背景音试听走同一条。种类见 [背景音](#背景音)。

## 通知

| 方法 | 路径 | 做什么 |
|---|---|---|
| POST | `/calls/api/notify/test` | Body `{"channel":{kind, url, token, target, id?}}`。200 `{ok:true}`。不认识的渠道 400 `unknown_channel`。送失败 502，`code` 如 `missing_field`、`auth_failed`、`network_error`，`field` 指出哪一项。 |
| POST | `/calls/api/notify/send` | Body `{"title","body"}`。`body` 空白回 `empty_body`。有一个渠道接受就 `{ok:true}`。可再带 `"kind":"sms"` 把短信存进控制台。 |
| GET | `/calls/api/notify/recent` | `?after=<id>`。回 `{ok, last_id, events}`。只留内存里最近的几十笔。 |
| GET、POST | `/calls/api/quick-action` | 通知里的一键动作。查询参数有 `act`（`confirm`、`ignore`、`block`、`stall`、`white`）、`target`、`sig`。GET 只显示会做什么；POST 才运行。链接只能用一次，约 7 天失效。带密码可以重复开。 |
| POST | `/calls/api/control/inbound` | Body `{"text","channel_id","sender_id","reply","token"}`。空的 `text` 回 400 `empty_text`。要带控制台密码；MCP 开着时，MCP 的 Token 只能做 MCP 允许的事。回 `{ok, text, buttons, pushed}`。 |

你自己的 webhook 会收到的 JSON，见 [通知](NOTIFICATIONS.md)。

短信路由只在 Bageo 负责短信时才挂上（手机 App 自己的短信不会有这些）：

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/sms` | `{ok, total, retention_days, has_more, messages}`。可带 `q`、`before`、`limit`（1–200，默认 50）。 |
| POST | `/calls/api/sms/clear` | `{ok, removed}`。 |
| POST | `/calls/api/sms/hook-status` | Body 要有 `serial` 和 `state`（`live`、`unlocked`、`off`）。缺了或 `state` 不认识回 `bad_report`。 |
| GET | `/calls/api/sms/threads` | 依号码分组。回 `threads` 和可用来传的 `lines`。 |
| GET、DELETE | `/calls/api/sms/thread` | 查询参数 `number` 或 `key`。删除回 `{ok, removed}`。 |
| POST | `/calls/api/sms/thread/read` | Body `{"up_to":<id>}` 或 `{}`。回 `{ok, marked}`。 |
| POST | `/calls/api/sms/send` | Body 必填 `to`、`text`（1–500 字）、`serial`、`sub_id`。错的号码 `bad_number`，错的卡 `bad_line`，空的字 `bad_text`。 |
| POST | `/calls/api/sms/{id}/retry` | 只重送 `failed` 或 `timeout`。其他回 409 `not_retryable`。 |
| DELETE | `/calls/api/sms/{id}` | `{ok:true}`。找不到 404 `not_found`。 |

转发工具的说明在 [tools/sms_forward](../../tools/sms_forward/README.md)（英文）。

## 手机

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/devices` | 连上的手机。`mode` 是 `ai`（AI 接听）或 `normal`（普通手机）。 |
| DELETE | `/calls/api/devices/{serial}` | 移除离线的旧手机。还在线或通话中会拒绝。 |
| POST | `/calls/api/devices/{serial}/mode` | Body 必须是 `{"mode":"ai"}` 或 `{"mode":"normal"}`。回 `{ok, mode, error_code}`。常见的 `error_code`：`bad_request`、`invalid_mode`、`offline`、`unsupported`、`in_call`、`busy`、`no_root`、`timeout`；手机自己回报的失败（例如 `save_failed`、`dialer_failed`）也会原样出现在这里。 |
| POST | `/calls/api/devices/{serial}/audio-problem` | Body 要是 JSON（可以是 `{}`）。成功 `{ok, audio_fit:"problem"}`。409 `offline` 或 `unsupported`。 |
| POST | `/calls/api/devices/{serial}/audio-heard` | 标声音已恢复。 |
| PUT | `/calls/api/devices/{serial}/sim-number` | 手动填这张 SIM 的号码。 |
| POST | `/calls/api/phone-pairing/renew` | 换一组手机配对密钥。 |
| POST | `/calls/api/phone-pairing/code` | 产生 6 位数配对码。 |
| GET | `/calls/api/phone-pairing/code` | 这组码还有没有用。 |

手机自己来配对（不用控制台密码）走这三条。控制台入口端口和 Wi-Fi 入口端口（`PHONE_WIFI_PORT`，默认 `8788`）都能用：

| 方法 | 路径 | 做什么 |
|---|---|---|
| POST | `/api/phone-pairing/v2/start` | Body `{"pA":"<hex>"}`，P-256 的点。成功 `{ok, session, pB}`。要走 TLS。没开 Wi-Fi 配对回 `phone_wifi_off`。 |
| POST | `/api/phone-pairing/v2/finish` | Body `{"session","cA"}`。成功才回 `token`、`link_key`、`path`（`/ws`）。手机要先核对 `cB`。 |
| POST | `/api/phone-pairing/claim` | 旧版 App 的配对。 |

配对失败的代码：`too_many_tries`（429）、`no_code`、`wrong_code`、`no_session`（403）、`unavailable`（503）、`tls_required`、`tls_unavailable`。

普通手机怎么切，见 [手机](PHONE.md)。

## 日程预约与任务

同意之前什么都不算数。只有第一个决定有效。

预约对象常见字段：`start`、`end`（当地时间）、`title`、`caller_name`、`status`（`pending`、`confirmed`、`declined`）、`reply`（`sms`、`call`、`none`）、`sms`、`call`、`call_lang`、`tag`。

`sms`：`sent`，或没送出的原因（`offline`、`old_app`、`timeout`、`no_number` 等）。`call`：`queued`、`dialing`、`answered`、`no_answer`，或没拨出的原因（`no_phone`、`not_callable` 等）。

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/tasks` | `{ok, tasks}`，最新在前。每笔可有 `calendar_links`、`reply`（这位来电者能不能收短信、能不能回电）、`contact_name`。 |
| POST | `/calls/api/tasks/{id}/confirm` | **同意**。Body 空的、`{}`，或 `{"reply":"sms"\|"call"\|"none"}`。回 `{ok, task, message}`。 |
| POST | `/calls/api/tasks/{id}/ignore` | **不同意**。Body 和回应跟同意一样。 |
| GET | `/calls/api/tasks/{id}/event.ics` | 下载这一笔的日历文件。没有预约回 404 `no_calendar`。通知里的 `?k=` 只能打开这一个文件。 |
| POST | `/calls/api/appointments/{id}/retry-sms` | Body 空的、`{}`，或 `{"serial"}` 换一部手机。已送出或不能送回 409 `sms_not_retryable`。 |

## AI 代打

`POST /calls/api/errands` 的 body：

| 字段 | 要不要 | 意思 |
|---|---|---|
| `number` 或 `contact_id` | 必填其一 | 要打的号码，或联系人 id。 |
| `task` | 必填 | 交办，最多 1,000 字。空的回 `no_task`，太长回 `task_too_long`。 |
| `name` | 可空 | 显示名称，最多 80 字。 |
| `identity` | 可空 | `assistant` 或 `owner`。其他值用设置里的。 |
| `serial`、`sub_id` | 可空；指定时间时必填 | 要用的手机和 SIM。指定时间却没给回 `need_line`。 |
| `scheduled_at` | 可空 | 稍后拨，最多 60 天。格式不对回 `bad_time`。 |
| `redial` 或 `grab` | 可空 | 立刻打的代打默认不重拨。指定时间的默认打开「拨到通」。 |
| `grab_min` | 可空 | 「拨到通」要打几分钟。1 到 120 的整数，默认 30。其他值回 `bad_grab_min`。立刻打的代打带 `redial:true` 也能设。MCP 和聊天室的名字是 `grab_minutes`，而且只能跟指定时间一起用。 |
| `abroad_ok` | 可空 | 跨国拨号已确认。没确认回 `sim_other_country`。 |
| `answers` | 可空 | 拨出前补问的答案。原本的代打只收原本的键（和 `note`），其他键丢掉。走清单时键是全部项目代码。只给这一笔的值（地址、生日、医疗类的证件号）只存在这一笔，不写进设置，也不进 `note`、摘要、通知、log。走清单时，这类值超过 80 个字（以看到的字算，不切在组合字中间）回 `answer_too_long`，不会截掉尾端。原本的代打照旧把 `address` 截到 80 个字符。 |
| `legacy` | 可空 | `true` 时走原本的代打，在判断种类之前就决定。交办写了订位、同时带了 `spec`，也不建清单。没带这个字段的旧客户端行为不变。 |
| `spec` | 可空 | `place.action`，例如 `restaurant.book`。隐藏设定 `errand_checklist` 没开任何种类时不读这个字段，照原本的代打。`null` 或空字符串视同没带；前后空白先去掉，再算长度。不是字符串、去掉空白后超过 64 字、或不是已知种类回 `bad_spec`。投诉或账户类（含销户、重置密码）的交办不建清单，照原本的代打，不回错。交办明确写了别的店家类别或别的动作（例如选 `clinic.book` 却写“帮我订餐厅”，选 `restaurant.book` 却写“帮我问营业时间”）回 `spec_mismatch`；交办没有动作字眼、或同时有两种动作时，照这个字段。取消或改期没有原单号（`reference_no`、`booking_ref`）或明确标成原本订的时间（例如“原本订明晚七点”“was booked for 7pm”“7時に予約していた”）回 `need_reference`；只有新时间、或“原本想订”不算。答案里的原时间要读得出日期或时间、单号要像单号，`unknown` 这类不算。没带这个字段、由交办自动判断出的改期或取消没有原约时不回错，照原本的代打。 |
| `follow_up_of` | 可空 | 接上一笔再打。找不到回 `not_found`。 |

其他常见错误：`no_number`、`bad_number`、`no_phone`、`sim_unknown`、`line_taken`、`line_reserved`、`bad_spec`、`spec_mismatch`、`need_reference`、`model_unreachable`。紧急电话、短码、加值付费号码不拨。

判断种类时连不到模型（连接失败、超时、HTTP 错误含 429 与 5xx、或回应不是 JSON）回 `model_unreachable`（HTTP 503）：不建立代打、不拨号，请稍后再试。模型有回应但判断不出（被挡、没有候选、文字是空的、或文字里没有 JSON），或选不到开放清单上的种类，或交办是账户、投诉，仍照原本的代打。清单没开、或没有设置 Gemini 密钥时不调用模型。

有 `checklist` 时：

| 字段 | 意思 |
|---|---|
| `spec` | `place.action`，例如 `restaurant.book`。 |
| `sure` | 取消或改期为 `false`，请主人确认种类。模型选到开放清单上的其他种类为 `true`。 |
| `label` | 主人语言的种类，例如 `餐厅・订位`。 |
| `choices` | 可改的 `{spec, label}`。 |
| `confirm` | 对方要接受的项目标签。 |
| `give` | 主人已给的 `{item, label, value}`。只给这一笔的值不在这里。 |
| `warn` | 最多两行提醒。 |
| `popup` | 只给这一笔、可填可不填的 `{item, label}`（地址、生日、医疗类证件号）。默认不填。不算进 `missing` 的题数。 |
| `time_choices` | 只有时间没标上午或下午时才有。数组，元素是 `{item: string, candidates: string[], date: string, tz: string\|null}`，例如 `[{"item":"time","candidates":["07:00","19:00"],"date":"2026-12-21","tz":"Asia/Taipei"}]`。卡片显示两个，请主人选。提交时 `answers.time` 只带选的时间（例如 `"19:00"`）就留在交办说的那天；带完整日期才换日。 |

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/errands` | 代打清单。保留最新 500 笔。还没结束的（含指定时间）最多 50 笔。 |
| POST | `/calls/api/errands` | 添加一笔。见上表。 |
| POST | `/calls/api/errands/preflight` | 拨出前检查还缺什么。不拨号。Body `{task, lang, number}`，可另带 `spec`（卡片上显示的种类：主人点过的，或切换语言时沿用的）。没带 `spec` 就照交办判断。带了就直接用该规格算卡片，不再猜一次；规则与建立代打的 `spec` 相同（`bad_spec`）。投诉或账户类仍不建清单。这个请求不读 `answers`，不要带地址、生日、证件号。`task` 必填（`no_task`、`task_too_long`），`lang` 不带就用通知的语言，`number` 用来判断当地习惯。回 `{ok, kind, type, missing, optional, note, remind, region, ladder, source, ms, unverified}`，`missing` 与 `optional` 每项是 `{key, question}`。隐藏设定 `errand_checklist` 有开这一种时，同一个回应另外有 `checklist`（见下）。`missing` 与 `optional` 每项变成 `{key, item, type, question}`（`key`、`question` 照旧，`item` 是项目代码，`type` 是值的类型，例如 `datetime`、`party`、`phone`、`text`）。`missing` 最多 5 题：规格的必问项依序，再来是当地需要的项目；放不下的、规格的选填、地区加的选填都在 `optional`（更多选项，主人可不填）。主人可先决定的（候补、缺货替代、备案、预算）也列在选填，由主人决定要不要加；订金只在当地常收或交办有提到时才列。对方自己提出的替代、加收费用，通话中再问。这个语言没有题目文字的项目不列，不会显示代码。只给这一笔的项目（地址、生日、证件号）只在 `popup`，规格没有的就不问。原单号和原时间有其一，另一个移到 `optional`。询问则是题目或整句。设定是空的或 `off`、种类不明、或规格不在清单里时，没有 `checklist`，其他字段与现在相同。判断种类时连不到模型则回 HTTP 503 `model_unreachable`，不附其他字段。 |
| GET | `/calls/api/errands/lines` | 可以选的手机与 SIM。 |
| DELETE | `/calls/api/errands/{id}` | 删除记录。 |
| POST | `/calls/api/errands/{id}/cancel` | 取消还没打完的。 |
| POST | `/calls/api/errands/{id}/schedule` | 改拨出时间。Body `{scheduled_at}`，可另带 `serial`、`sub_id` 换手机与 SIM、`abroad_ok`。不是排定时间的代打回 `not_scheduled`。 |
| POST | `/calls/api/errands/{id}/retry` | 再打一次。 |
| GET | `/calls/api/errands/{id}/live` | 通话中的即时内容。`?after=` 带上次拿到的最后一句的序号，只回之后的。回 `{status, lines, question, watching}`。 |
| POST | `/calls/api/errands/{id}/say` | Body `{"text"}`，最多 300 字。照你打的原文交给 AI，由 AI 用这通电话的语言、自己的话转述。不送翻译服务。 |

`call_code` 常见值：`dialing`、`queued`、`answered`、`no_answer`、`phone_busy`（手机忙，最多等 10 分钟）、`number_busy`（同一个号码前面还有一通，最多等 25 分钟）、`wrong_sim`、`cancelled`、`redial_wait`、`scheduled`、`time_passed`（走清单的代打要订的时间在拨号时已经过了：没拨，结果是“要你决定”；没标上午下午的时间要两个都过了才算；用对方所在时区的时间判断，时区不明时用该号码国家最西边的时区）。

走清单的代打，结果（`outcome`）按对方确认了什么来定。`done` 会再请摘要模型看一次，看不出对方明确、无条件答应就改成 `need_owner`；模型没回应就维持原结果，`details` 会写这次没有经过复核。结果的每段文字都会遮掉你的地址、生日、证件号和电话。这时 `result` 另有 `checklist_lines` 和 `warnings`，空的就不出现。每一行是 `{item, label, value, status, state}`，`status` 是 `confirmed`、`heard`、`unconfirmed`、`missing`、`decide`、`not_talked`、`declined`、`refused` 其中之一；只给这一通用的值会遮起来。`warnings` 是 `code:item`（`ai_number`、`ai_answered`、`ai_out_of_range`、`role_swap`），不含值。MCP 的 `list_errands` 会给这种代打多加 `checklist`，只有 `{item, status}`。通话中，代打上的 `checklist.items` 有每项的 `id`、`role`、`need`、`state`。只给这一笔的值是 `{"set": true}`，原文是空的。控制台用这个数进度行，不显示那些值。

通话中 AI 可以问主人（`ask_owner`）。你开着这笔代打的即时画面（最近 6 秒内有读取），问题才出现在控制台；开了可下指令的聊天室，也会送到那里。有一边问到了才等，最多 40 秒，一通最多 5 次。两边都没有，就当作没问到，AI 不能自己挑答案。一通最长 10 分钟，9 分 30 秒开始收尾。70 秒没人出声算没接。语音菜单最多再等 90 秒。

### 用脚本测试代打

`tools/errand_test/errand_test.py` 会建一笔代打、等它结束、打印摘要，不用点屏幕。只要 Python 3，不用另外安装。代打会真的拨出去：只用测试号码。

电脑上的 Bageo 走上面的 API，所以要先设好控制台密码：没设密码时 API 每个请求都会拒绝（在那台电脑上回 `set_password`，从别的设备来回 `need_password`）。密码放在 `BAGEO_PASSWORD`，或用 `--password-file` 指定存放密码的文件：

```bash
python3 tools/errand_test/errand_test.py --url http://127.0.0.1:8787 \
  run --number "+1 202 555 0100" --task "Ask if they are open on Sunday"
```

手机 App 没有控制台的端口。加上 `--adb`（接了好几部手机再加 `--device <序列号>`），脚本就用 `adb shell su -c 'content call …'` 走 App 的代打测试入口。这个入口只接受 root，所以手机要有 root，而且要在 root 管理程序（例如 KernelSU）允许 Shell 获取 root。没加 `su` 的 adb shell 会被拒绝，因为别的 App 也能用这个身份（例如 Shizuku）。另外要开着 USB 调试或无线调试，还要先 `enable`。一小时后（手机休眠的时间也算）、App 或手机重启，或执行 `disable`，就会自己关掉。其他 App 用不了。Bageo App 要开着，不然代打会得到 `no_phone`。

```bash
python3 tools/errand_test/errand_test.py --adb enable
python3 tools/errand_test/errand_test.py --adb run --number "+1 202 555 0100" --task "Ask if they are open on Sunday"
python3 tools/errand_test/errand_test.py --adb disable
```

| 命令 | 做什么 |
|---|---|
| `enable`、`disable`、`status` | 打开、关掉或查看手机 App 的入口。只有手机 App 用得到。 |
| `run` | 建代打、等它结束（`--timeout`，默认 900 秒）、打印摘要。时间到了会取消这笔代打，加 `--keep` 就不取消。 |
| `create` | 建代打并打印响应。选项和 `run` 一样：`--number`、`--task`、`--name`、`--phone`、`--sub-id`、`--identity`、`--at`、`--redial`、`--abroad-ok`。 |
| `list`、`show <id>` | 全部代打的 JSON，或一笔的摘要。 |
| `live <id>` | 通话内容和正在等的问题。读它算是在看，所以 `ask_owner` 的问题会送过来；`run` 和 `list` 不算。 |
| `say <id> <文字>` | 通话中告诉 AI 一件事。加 `--question <id>` 就是回答那个问题。 |
| `cancel <id>` | 取消这笔代打。 |

退出码：0 代打结束了（结果看摘要）、1 Bageo 拒绝（会打印代码）、2 时间到了、3 连不上 Bageo。

不用脚本：`adb shell su -c 'content call --uri content://com.pixelcallai.streamer.errand-test --method <命令> [--arg <参数>]'`。`create` 的参数是 `POST /calls/api/errands` 的 JSON 内容（或 `b64:` 加上 base64 编码的 JSON）。`live`、`cancel`、`say` 的参数是代打 id，或带 `id` 的 JSON。响应是 `Result: Bundle[{json={"status":200,"body":{…}}}]`，`body` 就是上面 API 的响应。拒绝的代码：`caller_not_allowed`（不是 root）、`debugging_off`、`test_entry_off`（先执行 `enable`）、`unknown_action`、`bad_id`。

## 联系人

`kind`：`""`（普通联系人）、`whitelist`（白名单）、`blacklist`（黑名单）、`stall`（拖延名单）。

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET、POST | `/calls/api/contacts` | 清单，或添加。POST 的 body 是 `{name, phones, note, kind}`，要有名字或号码；`kind` 留空是普通联系人。重复回 409 `contact_exists`。 |
| PUT、DELETE | `/calls/api/contacts/{id}` | 修改或删除。找不到 `contact_not_found`。 |
| POST | `/calls/api/contacts/block` | 把这个号码放进黑名单。 |
| POST | `/calls/api/contacts/batch` | 一次改多笔。 |
| POST | `/calls/api/contacts/import` | Body 是文件，另外带 `X-Filename`。先回预览，确认后才写入。 |
| GET | `/calls/api/contacts/export.vcf` | 导出 vCard。 |

导入：vCard、CSV、TSV、纯文本在你的电脑上读。`.xlsx`、`.docx` 先在本机读，读不出人才送 Gemini。PDF 和图片一律送 Gemini，要有 Gemini 密钥，没有回 `need_gemini_key`。

## 备份与还原

十二条路由对应控制台的「备份与还原」。文件只留在你的电脑。调度、文件夹、保留几份、备哪些项目、要不要加密，是设置里的 `backup_schedule`、`backup_dir`、`backup_keep`、`backup_items`、`backup_encrypt`、`backup_password`，用 `PUT /calls/api/settings` 改。每个会改数据的 `POST` 要 `Content-Type: application/json`，`import` 除外（body 是文件，带 `X-Filename`）。

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/backup` | 现在的备份状态：有没有调度、文件夹、最近一次。 |
| POST | `/calls/api/backup/run` | 立刻备份一次。 |
| POST | `/calls/api/backup/export` | 导出勾选的项目。含密钥时要带密码本身。给了导出密码就加密。没给导出密码时，含密钥或个人资料（联系人、号码备注、SIM、代打、通话，或写了主人姓名、备注的设置）要带 `"allow_plain": true` 才导出明文，否则 400 `backup_password_missing`。没指定项目又没给导出密码时，只导出设置。 |
| POST | `/calls/api/backup/file-ticket` | 换一个下载码。要带密码本身。网址里没有密码。 |
| GET | `/calls/api/backup/download/{ticket}` | 用下载码取文件。 |
| POST | `/calls/api/backup/import` | 上传后先回预览：里面有哪些项目、会不会改通知去向。 |
| POST | `/calls/api/backup/restore` | 还原已上传的文件。 |
| POST | `/calls/api/backup/apply` | 套用预览过的还原。 |
| POST | `/calls/api/backup/discard` | 放弃这次预览。 |
| POST | `/calls/api/backup/delete` | 删一份备份。 |
| POST | `/calls/api/backup/unlock` | Body 带密码，打开加密文件（`.bageo`）。 |
| POST | `/calls/api/backup/open-folder` | 在这台电脑上打开备份文件夹。 |

没设控制台密码时，只能在运行 Bageo 的这台电脑上下载。

备份里的代打不含只给那一笔的值（地址、生日、证件号），还原也拿不回来。

## 当地数据

提示词和通话数据在内置的 `bageo-core.vpk`。设置里的「更新」不会自己连网；按「检查数据更新」才下载 `bageo-update.vpk`。索引必须有签名。地址写死在程序里。

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/packs/update` | 现在用的数据版本，和上次检查的结果。不连网。 |
| POST | `/calls/api/packs/update` | 连去检查并安装较新的文件。`result`：`updated`、`up_to_date`、`offline` 等。下一通电话才用。 |
| POST | `/calls/api/packs/restore` | 「还原成内置版本」。会删掉已下载的更新文件。 |
| POST | `/calls/api/packs/bageo-check` | 查有没有新版 Bageo。只查，不安装。对应按钮「检查 Bageo 新版」。 |
| GET | `/calls/api/extras` | 可下载的额外语言。 |
| POST | `/calls/api/extras/download` | 下载一种语言（`lang-<code>.json.gz`）。 |
| POST | `/calls/api/extras/delete` | 删掉已下载的语言包。 |
| GET | `/calls/extras/art/{file}` | 地区插图：`art-<国码>.json` 是国家自己的，`art-<地区>.json` 是地区的。国家没有自己的图就回 404，页面改用地区那张。全部已内置。 |
| GET | `/calls/i18n/desktop/{file}` | 桌面小程序的文本。 |

## 背景音

内置 12 种：`office`、`home`、`street`、`hospital`、`ambulance`、`typhoon`、`storm`、`construction`、`mrt`、`nightmarket`、`firecrackers`、`car`。也可以上传自己的。

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/calls/api/ambience` | 清单，含你上传的。 |
| POST | `/calls/api/ambience/upload` | 上传一段背景音。格式不对回 `amb_format`。 |
| POST | `/calls/api/ambience/delete` | 删除你上传的。 |

试听用 [语音](#语音) 的 `preview`，`ambience` 填种类或 `user-<id>`，`voice=none` 只听背景。有现成的直接播；要新做才带 `make=true`。

## 手机这一端

手机用 WebSocket 跟 Bageo 说话，不做决定。

| 方法 | 路径 | 做什么 |
|---|---|---|
| GET | `/ws` | 升级成 WebSocket。USB 时手机连 `ws://127.0.0.1:8765/`，由 `adb reverse` 转过来。Wi-Fi 配对后走 `PHONE_WIFI_PORT`（默认 `8788`），同一端口上也有 [配对三条](#手机)。 |

从这台电脑来的 USB 连接不需要 `DEVICE_TOKEN`。经过代理、或从别的设备来，要 `DEVICE_TOKEN` 或配对密钥。Wi-Fi 默认要 TLS；明文 `ws://` 只有设了 `PHONE_WIFI_ALLOW_PLAIN=true` 才收。

一条是控制连接（来电、`answer_plan`、`place_call`、发短信）。通话中再开一条媒体连接，送 16 kHz PCM。不认识的字段双方都忽略。

逐则消息见 [android/README.md](../../android/README.md)（英文）。

## 旧路径

`POST /v1/turn`、`GET /v1/transfer`、`POST /v1/transfer` 还挂着，要控制台密码。那是以前的菜单式路径，不是现在 AI 接电话用的。不要对新的集成用它们。

## MCP

`POST /mcp` 是另一个入口，默认关闭，Token 跟控制台密码分开。见 [MCP](MCP.md)。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
