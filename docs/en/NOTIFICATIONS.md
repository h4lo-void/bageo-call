# Notifications: call summaries to Telegram, LINE, Discord, email, and 28 more

A few seconds after the AI hangs up, your phone gets a summary: who called, what they wanted, what the AI said, and what you need to handle.

Bageo also notifies you about an incoming call, a blocked-number call, a call that arrived during another call, an AI call-back, an AI errand, and more. The full list is under [Messages you get](#messages-you-get).

Thirty-two services are supported, from Telegram, LINE, Teams, and Signal to WeCom, ntfy, Home Assistant, email, and your own webhook.

**Set up in a minute:**

1. Open Settings → Notifications.
2. Under Channels, pick a service and press Add channel.
3. Fill in the fields. What each service needs is under [Services](#services).
4. Press Send test and check that it arrived.
5. Press Save changes.

**A few things to know first:**

- You can add several channels (at most 30). Every message goes to every channel that is on.
- Each channel can have a name (for example "Family group"). To pause one, turn off Enabled. You do not have to delete it.
- After a URL or a token is saved, the console shows only a hint, not the full value. Leave the field empty while editing and the old value stays. Changing only the URL does not send the old token to the new URL; type it again.
- Turn off Send notifications at the top and call-related notices stop. The channels are not deleted.
- *All phone notifications* in the standalone phone app covers only notifications on the phone; these channels are unchanged (see [Settings](SETTINGS.md#notifications)).
- A message sent through the API ([Send your own message](#send-your-own-message)), such as a forwarded text, is not affected by Send notifications.
- Messages are written in Language of notifications and summaries. That is separate from the language the AI speaks to callers.
- A message that is too long is cut to that service's limit.
- When a channel fails, Send test shows that service's reply.

## What a message looks like

A call summary from a contact:

```text
Call summary · Jay
Number: 555-0100
Phone: Pixel 8
Time: Nov 12, 18:02

Caller: Jay (friend)
About: Lunch tomorrow?
AI said: Said it sounded good, and didn't set a time
To do: Call Jay back to confirm
Calendar: Lunch with Jay (Nov 13, 12:00)
https://calendar.google.com/calendar/render?action=TEMPLATE&…
Transcript / recording: http://192.168.1.20:8787/calls/#call=…
```

- Title: when the caller is in Contacts, their name is added after it.
- The calendar lines appear only when a date was agreed on the call and Suggest calendar events is on ([Settings](SETTINGS.md#summary--calendar)). The link opens the calendar you last picked with Add to calendar. If you have never picked one, no link is attached.
- The last line opens this call in the console. It appears only when Bageo has an address other devices can open: Address in notifications under Settings → Notifications, or the address filled in automatically when the console is open on the local network (Docker does not fill one in). See [Using the console from other devices](SETTINGS.md#using-the-console-from-other-devices).
- When the AI did not connect, the summary says whether the quota ran out or the key is not valid, and what to do next.

## Messages you get

| Title | When | Webhook `event` |
|---|---|---|
| Incoming call | The call was picked up. | `incoming` |
| Outgoing call | Bageo placed a call itself: an AI errand or an appointment call-back. | `outgoing` |
| Blocked number called | A number on the Blacklist called. The message says whether it was declined while it rang or answered and an announcement was played, and the reason. | `blocked` |
| Call summary | A few seconds after the call ended: who, what it was about, what the AI said, what you should handle, and the links. | `summary` |
| Missed while on another call | A second call came in during a call and the phone declined it (the caller heard busy). | `call_waiting` |
| Repeated calls from one number | The same number kept calling within a minute. You get one message saying how many more calls came, not one for each. | `repeat_calls` |
| AI call-back | The AI called the caller to tell them the appointment result. The message has the result and that call's summary. | `ai_callback` |
| AI errand call | An AI errand you gave it has ended, or could not start. | `ai_errand` |
| New phone: test the call audio, Call audio test result, Call audio problem | A new phone needs a test call, the result of that test, or the audio later got worse. See [First use on a new phone](PHONE.md#first-use-on-a-new-phone-test-the-call-audio). | `audio_fit` |
| Appointment to confirm | The caller set a time with the AI. See [Appointments](#appointments). | `appointment_pending` |
| Booked | The AI booked a time during the call. Later changes to an appointment, or a reminder text that did not go out, use this `event` too. | `appointment_booked` |
| Call Forwarded to Your Phone | Someone who can be forwarded called, and Transfer is Don't answer: send to your phone. | `whitelist_direct_transfer` |
| Urgent Call Alert | Someone who can be forwarded called, the AI answered first, and the caller said it was urgent. | `whitelist_urgent_transfer` |
| Voicemail | A voicemail was saved. | `voicemail` |
| Test notification | You pressed Send test. | `test` |
| New SMS | A text passed on by the optional [SMS forwarder](../../tools/sms_forward/README.md). | `event` |
| Bageo couldn't finish the automatic backup | A scheduled backup failed. | `event` |

One number calling again and again does not flood you. For each number, within a minute, Incoming call, Blocked number called, and Missed while on another call are each sent at most twice. After that, one Repeated calls from one number tells you how many more came. Other messages are not affected.

A call that arrived during another call:

```text
Missed while on another call: 555-0100 (Pixel 9)
Time: Nov 14, 18:02
```

## Questions during an AI errand

When an AI errand hits something only you can decide, it asks you first and waits at most 40 seconds. The question appears in these places. It is not sent to ordinary notification channels:

- A chat with Take commands from this chat on (see [Chat commands](CHAT_COMMANDS.md)). If there are choices, each one is a button.
- The console: the question box on the Errands page, and only while you have that errand open.
- On the phone app, a notice on the phone, and only when the phone actually shows it. Tapping it opens that question. You then have 40 seconds. If notifications are off, it does not count. The computer-linked app has no such notice.

Whichever side answers first counts. If there is no chat to send it to, you are not watching that errand, and the phone did not show the notice, the AI does not wait it out. It notes what is still undecided, wraps up, and tells you the result in an AI errand call notice.

## Appointments

With Appointments on ([Settings](SETTINGS.md#summary--calendar)), a call where the other person set a time with the AI that waits for your decision gets an extra line under the summary. Every channel receives it:

```text
Appointment to confirm: Sat, Nov 14, 3:00 PM–4:00 PM house viewing — confirm in the web console: http://192.168.1.20:8787/calls/#call=…
```

**Decide on the web:**

1. Open the Calls page, find To do at the top, or open that call's details.
2. Choose how to tell them: Text, AI call-back, or Don't tell them.
3. Press Accept or Decline.

- When no address is open to other devices, this line says "confirm in the web console" instead.
- With no notification channel set at all, nothing is pushed. The appointment still waits for you on the web.
- Channels other than Telegram attach two one-tap links or buttons, Accept and Decline. An appointment already booked on the call carries only *Cancel booking*. Those links work for 7 days. After that, decide on the web.

**Decide in one tap on Telegram.** When a Telegram bot is set with the environment variables `TELEGRAM_BOT_TOKEN` and `TELEGRAM_CHAT_ID` ([Set them with environment variables](#set-them-with-environment-variables)), an appointment waiting for you also arrives as a card with buttons:

```text
Appointment to confirm

Number: 555-0100
Time: Sat, Nov 14, 3:00 PM–4:00 PM
What: house viewing
Name: Mr. Lee
Phone: Pixel 8
Text to caller: sent when you tap Accept or Decline
Confirm on the web: http://192.168.1.20:8787/calls/#call=…
[Accept] [Decline]
```

The Text to caller line follows this number's appointment reply. It may instead be:

- `Text to caller: won't be sent ("Text the caller" is off in Settings)`
- `Text to caller: can't text this number, so call them back yourself`
- `Reply: the AI calls them back once you tap Accept or Decline`

The card uses the default reply. To use another, decide on the web. After you tap, the bot replies with the result, for example "Appointment accepted", "Appointment declined", or "Text sent to 555-0100". When the text did not go out, it says why (for example "the phone is not connected"), and that appointment on the web shows Send the text again. A short appointment text (one message long) that did not go out because the phone had no signal is tried again by day until it goes.

**Only the first decision counts**, whether you make it on the web, on the card, or through the [API](API.md#appointments-and-tasks). Deciding again gets "This appointment has already been handled".

**Add it to a calendar.** For an appointment that is not in the phone's calendar, the links in the bot's reply, in the notice, and on the web open the calendar you picked: Google Calendar, Outlook.com, Microsoft 365, and Yahoo Calendar open a filled-in new-event form; Apple Calendar or `.ics` is an `.ics` file. The key on an `.ics` link can open only that file. It is not your console password. Bageo does not need your calendar account. When the standalone phone app checks the phone calendar and may write to it, *Accept* writes the event there. With a computer, no phone calendar is written; use these links to copy a booking into your own calendar.

**AI call-back.** The call-back that tells them the result uses the language they spoke on that call. If that is not clear, it keeps the language of the call. Cantonese still follows your setting. It waits until they pick up and speak, says who is calling, says your answer once, then says goodbye. If it cannot be placed, you are notified too.

**A sales or scam call does not keep an appointment.** If the call is judged to be one of those only after it ends, the appointment is dropped, no card is sent, and the summary says "Judged a sales call, so the appointment booked during the call was canceled".

## Services

Pick an app you already look at every day:

| Service | You need | Often used for |
|---|---|---|
| [Telegram](#telegram) | Bot token, Chat ID | General use; the appointment card exists only here |
| [Discord](#discord) | Webhook URL, or Bot token and Channel ID | A Discord server |
| [Slack / Mattermost](#slack--mattermost) | Incoming webhook URL, or Bot token and Channel ID | A work group |
| [Microsoft Teams](#microsoft-teams) | Workflow URL | A company on Microsoft 365 |
| [Google Chat](#google-chat) | Webhook URL | Google Workspace |
| [Rocket.Chat](#rocketchat) | Webhook URL | Self-hosted team chat |
| [Zulip](#zulip) | Server URL, bot email and API key, channel | Open-source team chat |
| [Webex](#webex) | Bot access token, Room ID or email | Cisco Webex |
| [Nextcloud Talk](#nextcloud-talk) | Server URL, user and app password, conversation token | A self-hosted Nextcloud |
| [Synology Chat](#synology-chat) | Webhook URL | A Synology NAS |
| [LINE](#line) | Channel access token, User or group ID | Taiwan, Japan, Thailand |
| [Signal](#signal) | Your own signal-cli-rest-api, sender number, recipients | Signal |
| [ntfy](#ntfy) | Topic | Self-hosted, Android push |
| [Gotify](#gotify) | Server URL, App token | Self-hosted |
| [Bark (iOS)](#bark-ios) | Device key | iPhone push |
| [Pushover](#pushover) | API token, User key | iOS and Android push |
| [Pushbullet](#pushbullet) | Access token | Android and desktop push |
| [WeCom group bot](#wecom-group-bot) | Webhook URL | WeCom |
| [DingTalk bot](#dingtalk-bot) | Webhook URL, signing secret | DingTalk |
| [Feishu / Lark bot](#feishu--lark-bot) | Webhook URL | Feishu, Lark |
| [ServerChan](#serverchan) | SendKey | Push to WeChat |
| [PushPlus](#pushplus) | Token | Push to WeChat (PushPlus) |
| [PushDeer](#pushdeer) | PushKey | iOS and Android push, can be self-hosted |
| [WxPusher](#wxpusher) | SPT, or appToken plus UID | Push to WeChat |
| [Chanify](#chanify) | Token | iOS and Android push, can be self-hosted |
| [Matrix](#matrix) | Homeserver URL, Access token, Room ID | Element and other Matrix apps |
| [Email (Gmail)](#email-gmail) | Gmail address, App password | Email |
| [Email (SMTP)](#email-smtp) | SMTP URL, password | Any other mail service |
| [Home Assistant](#home-assistant) | Server URL, access token, notify service | A smart home, the Companion app |
| [IFTTT Webhooks](#ifttt-webhooks) | Webhooks key, Event name | An IFTTT applet |
| [Apprise API](#apprise-api) | Notify URL | On to a hundred more services |
| [Webhook (JSON)](#webhook-json) | URL | n8n, Zapier, Make, Home Assistant, your own program |

### Telegram

1. In Telegram, talk to **@BotFather**, send `/newbot`, and pick a name.
2. You get a **bot token**. That is Bot token.
3. Open the chat with the new bot and press **Start** (a bot cannot message you first).
4. Talk to **@userinfobot**. It replies with your numeric ID. That is Chat ID.
5. To send to a group, add the bot to the group and use the group ID (a negative number).

| Field | What to enter |
|---|---|
| Bot token | The token from @BotFather |
| Chat ID | Your numeric ID, or the group ID |

To get the appointment card with buttons, also set the same bot with `TELEGRAM_BOT_TOKEN` and `TELEGRAM_CHAT_ID`. The same message is not delivered twice.

To look up calls, start an AI errand, or handle To do from this chat, see [Chat commands](CHAT_COMMANDS.md). Turn on Take commands from this chat on this channel first.

### Discord

1. Open the channel settings → Integrations → Webhooks.
2. Press New Webhook.
3. Copy the webhook URL into Webhook URL.

| Field | What to enter |
|---|---|
| Webhook URL | `https://discord.com/api/webhooks/…` |

You can leave the webhook empty and fill in Bot token and Channel ID instead. A bot can also send you a direct message: put your own user ID in Channel ID. Chat commands need Bot token and Channel ID. The steps are in [Chat commands](CHAT_COMMANDS.md#discord).

| Field | What to enter |
|---|---|
| Bot token | The bot's token |
| Channel ID | The channel's ID, or your own user ID for a direct message |

### Slack / Mattermost

**Slack:**

1. Create an app at <https://api.slack.com/apps>.
2. Turn on Incoming Webhooks.
3. Press Add New Webhook to Workspace.
4. Copy the URL.

**Mattermost:** go to Integrations → Incoming Webhooks.

| Field | What to enter |
|---|---|
| Incoming webhook URL | `https://hooks.slack.com/services/…` |

You can leave the webhook empty and fill in Bot token and Channel ID instead. To give commands in a Slack channel (Slack only; Mattermost cannot), fill in all three fields below. The steps are in [Chat commands](CHAT_COMMANDS.md#slack).

| Field | What to enter |
|---|---|
| Bot token | A token that starts with `xoxb-` |
| App token (commands) | A token that starts with `xapp-` |
| Channel ID | The channel's ID |

### Microsoft Teams

The old Office 365 connector (a URL starting with `webhook.office.com`) is retired. This uses a **Workflows** webhook.

1. In Teams, open the channel's "…" menu → Workflows.
2. Pick "Post to a channel when a webhook request is received", choose the team and channel, and finish the setup.
3. Copy the URL it shows (it includes a signature; keep it like a password).

| Field | What to enter |
|---|---|
| Workflow URL | The URL from step 3 |

### Google Chat

A Google Workspace account is required. A personal Google account cannot add a webhook.

1. Open the space and click the space name.
2. Choose Apps & integrations → Webhooks → Add webhook.
3. Copy the URL.

| Field | What to enter |
|---|---|
| Webhook URL | `https://chat.googleapis.com/v1/spaces/…/messages?key=…&token=…` |

### Rocket.Chat

1. Go to Administration → Workspace → Integrations → New → Incoming.
2. Enable it, and pick the channel and which user posts.
3. Save, and copy the Webhook URL.

| Field | What to enter |
|---|---|
| Webhook URL | `https://chat.example.org/hooks/…/…` |

### Zulip

1. Go to Personal settings → Bots → Add a new bot (Incoming webhook is enough).
2. Have it subscribe to the channel you want to post in.
3. On the bot's card, find its email and API key.

| Field | What to enter |
|---|---|
| Server URL | Your organization, for example `https://example.zulipchat.com` |
| Bot email:API key | The two joined by a colon: `calls-bot@example.zulipchat.com:abc123…` |
| Channel > topic, or email | `calls > phone`. A channel alone (`calls`) posts to the topic "Bageo". One or more emails, separated by commas, send a direct message |

### Webex

1. Create a bot at <https://developer.webex.com/my-apps>.
2. Copy its **Bot access token** (shown only once).
3. Add the bot to a space.
4. Sign in at developer.webex.com, run List Rooms with the bot's token, and find the room ID.
5. To send to a person, enter their email instead.

| Field | What to enter |
|---|---|
| Bot access token | The bot's token |
| Room ID or email | `Y2lzY29zcGFyazovL3Vz…` or `someone@example.com` |

### Nextcloud Talk

Messages are sent as a Nextcloud user. A user used only for Bageo is the clearest.

1. Under Personal settings → Security → Devices & sessions, create an **app password** for that user.
2. Add that user to the conversation.
3. The conversation token is the last part of the conversation link (`https://cloud.example.org/call/abc123xy` → `abc123xy`).

| Field | What to enter |
|---|---|
| Server URL | `https://cloud.example.org` |
| User:app password | `bageo:xxxxx-xxxxx-xxxxx-xxxxx-xxxxx` |
| Conversation token | `abc123xy` |

### Synology Chat

1. In Synology Chat, click the avatar → Integration → Incoming Webhooks → Create.
2. Pick a channel and save.
3. Copy the webhook URL.

| Field | What to enter |
|---|---|
| Webhook URL | `https://nas.example.org:5001/webapi/entry.cgi?api=SYNO.Chat.External&method=incoming&version=2&token=…` |

Bageo checks the HTTPS certificate. If the NAS still uses a certificate it signed itself, use the `http://` address on port 5000 while you are on your own network.

### LINE

LINE Notify has shut down. This uses the **Messaging API**.

1. At <https://developers.line.biz/console/>, create a provider and a Messaging API channel (that also creates a LINE Official Account).
2. On that channel's Messaging API tab, issue a **channel access token (long-lived)**.
3. In the LINE app, add that Official Account as a friend (the same tab has a QR code).
4. Your **user ID** (`U…`) is Your user ID on the Basic settings tab.
5. To send to a group, invite the Official Account into the group and use the group ID (`C…`). The group ID comes from a webhook event.

| Field | What to enter |
|---|---|
| Channel access token | That long-lived token |
| User or group ID | `U…` or `C…` |

The free plan of an Official Account can send only a limited number of pushes each month.

### Signal

Signal has no bot API, so this goes through a server you run yourself.

1. Run your own [signal-cli-rest-api](https://github.com/bbernhard/signal-cli-rest-api) (a Docker container).
2. Link it as a second device on your own Signal account, or register it with another number.

| Field | What to enter |
|---|---|
| API server URL | The container's address, for example `http://signal-api:8080` |
| Sender number | The number signal-cli uses, in international form (`+15550100`) |
| Recipients | A number (`+15550101`) or a group ID (`group.…`), separated by commas |

### ntfy

1. Install the ntfy app.
2. Subscribe to a topic name that is **hard to guess**.

On a public server, anyone who knows the name can read the messages.

| Field | What to enter |
|---|---|
| Server | Leave empty for `https://ntfy.sh`, or enter your own server |
| Topic | The topic name |
| Access token (optional) | Only for a protected topic on a server you run (`tk_…`) |

### Gotify

1. In Gotify, open Apps → Create application.
2. Copy its token.

| Field | What to enter |
|---|---|
| Server URL | Your Gotify server, for example `https://gotify.example.org` |
| App token | That application's token |

### Bark (iOS)

1. Open the Bark app on the iPhone.
2. Copy the device key from the sample URL. It looks like `https://api.day.app/<device key>/…`.

| Field | What to enter |
|---|---|
| Server | Leave empty for `https://api.day.app`, or enter your own bark-server |
| Device key | The key in the app |

### Pushover

1. Create an application at <https://pushover.net/apps/build>.
2. Copy its API token.
3. Copy your user key from the Pushover home page.

| Field | What to enter |
|---|---|
| API token | That application's token |
| User key | Your user key on the Pushover home page |

### Pushbullet

1. Go to pushbullet.com → Settings → Account → Create Access Token.
2. Copy the access token it creates.

| Field | What to enter |
|---|---|
| Access token | `o.…` |
| Device ID or email (optional) | Empty = all of your devices. A device ID (`iden`) pushes only to that one. An email pushes to another Pushbullet user |

### WeCom group bot

1. In the group, add a group bot.
2. Copy the webhook URL.

| Field | What to enter |
|---|---|
| Webhook URL | `https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=…` |

### DingTalk bot

1. Open the group settings → Bots → Custom.
2. For security, choose Sign.
3. Copy both the webhook and the secret (`SEC…`).

If you use a keyword as the security setting instead, every message must contain one of those keywords. Sign is simpler.

| Field | What to enter |
|---|---|
| Webhook URL | `https://oapi.dingtalk.com/robot/send?access_token=…` |
| Signing secret (optional) | The `SEC…` value. Leave empty if the bot has none |

### Feishu / Lark bot

1. Open the group → Settings → Group bots → Add bot → Custom bot.
2. Copy the webhook URL (`open.feishu.cn` or `open.larksuite.com`).

Do not turn on signature check. Bageo does not support it. A custom keyword or an IP allowlist is fine.

| Field | What to enter |
|---|---|
| Webhook URL | `https://open.feishu.cn/open-apis/bot/v2/hook/…` |

### ServerChan

Copy your SendKey from the ServerChan site.

| Field | What to enter |
|---|---|
| SendKey | Turbo is `SCT…`. ServerChan³ is `sctp…` |

### PushPlus

1. Sign in at <https://www.pushplus.plus> with WeChat.
2. Copy your **token**.

| Field | What to enter |
|---|---|
| Token | Your token |
| Group code (optional) | A group code sends to that group. Empty sends only to you |

### PushDeer

1. Install PushDeer and sign in.
2. Under Key, add a **Key**.
3. Copy that key.

| Field | What to enter |
|---|---|
| Server | Leave empty for `https://api2.pushdeer.com`, or enter your own PushDeer server |
| PushKey | `PDU…` |

### WxPusher

Two ways, both at <https://wxpusher.zjiekou.com>.

**Simple push:**

1. Scan the QR code with WeChat and follow.
2. Get your SPT (`SPT_…`).
3. Leave the recipient empty.

**An application:**

1. Create an application and get the **appToken** (`AT_…`).
2. Scan its QR code with WeChat. Each person who scans gets a user ID (`UID_…`).
3. To send to a topic, use the topic's numeric ID.

| Field | What to enter |
|---|---|
| appToken or SPT | `SPT_…` or `AT_…` |
| UIDs or topic IDs | Only for an appToken: `UID_…` and topic numbers, separated by commas |

### Chanify

1. In the Chanify app, create a **token** for a sender.
2. Copy that token.

| Field | What to enter |
|---|---|
| Server | Leave empty for `https://api.chanify.net`, or enter your own Chanify node |
| Token | The token from the app |

### Matrix

1. Create a bot account.
2. Invite it to the room, and have it join.
3. Under Room settings → Advanced, find the room ID (`!abc…:example.org`). A room alias (`#name:example.org`) works too.

The room must be unencrypted: Bageo cannot read an encrypted room. Create a new room with encryption off.

| Field | What to enter |
|---|---|
| Homeserver URL | `https://matrix.example.org` |
| Access token | The bot account's access token |
| Room ID | `!…:example.org` or `#name:example.org` |

The same channel can take commands. See [Chat commands](CHAT_COMMANDS.md#matrix).

### Email (Gmail)

Sent through Gmail's SMTP server. The sender name is "Bageo". Prepare an **app password** first:

1. Turn on 2-Step Verification on the Google account.
2. Under Security → 2-Step Verification → App passwords, create one.

| Field | What to enter |
|---|---|
| Gmail address | The account that sends |
| App password | The 16-character app password |
| Send to (empty = yourself) | The recipient |

### Email (SMTP)

Any mail server that supports TLS works: iCloud, Yahoo, Fastmail, QQ Mail, 163, a company server, or one you run. The server and the login go in one field:

```text
smtp://you@example.com@smtp.example.com:587     STARTTLS (most mail services)
smtps://you@example.com@smtp.example.com:465    TLS from the first byte
```

- Everything before the last `@` is the login, and also the sender address.
- The `@` inside the login can be written as `%40`.
- Port 465 is always TLS from the first byte. With no port, 587 is used (`smtps://` uses 465).
- The server must accept `AUTH LOGIN`. A connection without TLS is not supported.

| Field | What to enter |
|---|---|
| smtp://user@host | As above |
| Password | The account password, or the app password or authorization code the mail service requires |
| Send to (empty = the login) | The recipient |

For Gmail, the [Gmail](#email-gmail) channel has fewer fields to fill in.

### Home Assistant

Sent through Home Assistant's **notify** action, for example to the Companion app on a phone.

1. In Home Assistant: Profile → Security → Long-lived access tokens → Create token.
2. Under Developer tools → Actions, find the service: search `notify.` (the Companion app adds `notify.mobile_app_<phone name>`).

| Field | What to enter |
|---|---|
| Server URL | Leave empty for `http://homeassistant.local:8123`, or enter your address |
| Long-lived access token | The token from step 1 |
| Notify service | `mobile_app_pixel_9`. A leading `notify.` is optional |

### IFTTT Webhooks

1. Connect Webhooks at <https://ifttt.com/maker_webhooks>. Documentation shows your **key**.
2. Create an applet: *If* Webhooks → Receive a web request, with an event name such as `bageo_call`, *Then* whatever you want done.

In the applet, `{{Value1}}` is the title, `{{Value2}}` is the body, and `{{Value3}}` is the event (`summary`, `incoming`, and so on). The event name must match the applet.

| Field | What to enter |
|---|---|
| Webhooks key | The key from step 1 |
| Event name | `bageo_call` |

### Apprise API

If you already run [Apprise API](https://github.com/caronc/apprise-api), it can reach a hundred more services:

| Field | What to enter |
|---|---|
| Notify URL | `http://apprise.local:8000/notify/<your config key>` |
| Tag (optional) | The tag to send to |

### Webhook (JSON)

For n8n, Zapier, Make, Home Assistant, Node-RED, or your own program. Bageo `POST`s JSON to your URL.

When Bearer token (optional) is filled in, it adds `Authorization: Bearer <token>`. This is the body when the language is English:

```json
{
  "event": "summary",
  "title": "Call summary 555-0100",
  "body": "Call summary\nNumber: 555-0100\n…",
  "text": "(same as body)",
  "data": {
    "caller_id": "555-0100",
    "device": "Pixel 8",
    "time": "Nov 12, 18:02",
    "summary": "Caller: Jay (friend)\nAbout: …",
    "contact": ""
  }
}
```

A message with a link or buttons also includes `link` and `actions`.

| `event` | When | `data` |
|---|---|---|
| `incoming` | The call was picked up | `caller_id`, `device`, `time` |
| `outgoing` | A call Bageo placed itself starts ringing | `caller_id` (the number dialed), `device`, `time` |
| `blocked` | A number on the Blacklist called | `caller_id`, `device`, `time`, `reason`, `declined` (`true`: declined while it rang; `false`: answered and an announcement was played) |
| `summary` | A few seconds after the call ended | `caller_id`, `device`, `time`, `summary`, `contact` (an empty string when they are not a contact) |
| `call_waiting` | A second call during a call was declined | `caller_id`, `device`, `time`, `sim_country` |
| `repeat_calls` | The same number kept calling, and the extra notices were folded into one | `caller_id`, `count`, `kind` (`incoming`, `blocked`, or `call_waiting`) |
| `ai_callback` | An appointment's AI call-back ended, or could not be placed | `caller_id`, `device`, `time`, `summary` |
| `ai_errand` | An AI errand ended, or could not start | `number`, `device`, `time`, `summary` |
| `audio_fit` | The phone's call audio needs a test, has a result, or got worse | `device`, `time`, `audio_fit` (`untested`, `ok`, `adjusted`, `problem`, or `unsupported`) |
| `appointment_pending` | The caller set a time with the AI, and it is waiting for you | `task_id`, `caller_id`, `confirm_url`, `ignore_url` |
| `appointment_booked` | A time booked during the call, or a later change to a booked appointment | Appointment card: `task_id`, `caller_id`, `cancel_url`; later text messages: `{}` |
| `whitelist_direct_transfer` | The phone does not answer; the carrier forwards the call to your phone | `{}` |
| `whitelist_urgent_transfer` | The caller said it was urgent, and you were alerted at once | `{}` |
| `voicemail` | A voicemail was saved | `caller_id`, `device`, `time`, `seconds` |
| `event` | A message sent through the API | `null` |
| `test` | Send test | `{}` |

A `2xx` response counts as delivered. For the rest of a call (the transcript, the recording), fetch it from the [API](API.md) with the call's ID.

## Send your own message

A script on your network can use the same channels, for example a garage-door sensor:

```text
POST /calls/api/notify/send        {"title": "Garage", "body": "Door left open"}
```

- Like the other API calls, it needs the console password (see [API](API.md)).
- `body` is required. With no `title`, the title is "Bageo".
- When at least one channel accepts it, the response is `{"ok": true}`.
- These messages are still sent when Send notifications is off.

The optional [SMS forwarder](../../tools/sms_forward/README.md) forwards texts the phone receives this way.

## Set them with environment variables

For a container or a scripted setup: three notification paths can be set at startup, without opening the console. They are used together with the console's channels:

| Environment variable | Path |
|---|---|
| `TELEGRAM_BOT_TOKEN` + `TELEGRAM_CHAT_ID` | A Telegram bot. The appointment card is sent by this one too. When the console already has the same bot and chat, it is not sent twice. |
| `NOTIFY_WEBHOOK_URL` | The [JSON webhook](#webhook-json) above, with no token |
| `NOTIFY_GATEWAY_URL` + `NOTIFY_GATEWAY_TAG` | The base URL of an Apprise API. Messages go to `<URL>/notify/<tag>`. An empty tag is `normal` |

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
