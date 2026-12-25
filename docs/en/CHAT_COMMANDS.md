# Chat commands: run Bageo from Telegram, Discord, Slack or Matrix

When you are not in front of the console, you can run Bageo from the chat that receives notifications:

- Look up the call log.
- Have the AI place a call.
- Deal with things waiting for you.
- Answer a question the AI asks you during a call.
- Switch a phone to AI answering or to a normal phone.

Telegram, Discord, Slack and Matrix are supported. Other notification channels cannot chat, but they can use [one-tap buttons and command links](#other-notification-channels).

## Turn it on

Chat commands are **off** by default. Each chat is turned on by itself. Set up that chat app's notification channel first, then turn commands on.

The place is the same for each: in the console, *Settings* → *Notifications* → that channel.

1. Tick *Take commands from this chat*.
2. Under *Who may give commands*, enter your user ID. A group, a channel, or a chat with other people must have this filled in. If it is empty, nobody can give commands. A private chat with the bot can be left empty.
3. Press *Save changes*, then send `/help` to the bot.

What each app needs first is below.

### Telegram

1. Set up the Telegram notification channel first ([Notifications → Telegram](NOTIFICATIONS.md#telegram)).
2. You can ask **@userinfobot** for a user ID.

In a group, the bot pays attention only to commands (`/calls` or `/calls@your-bot`) and to replies to its own messages.

If the bot was set with environment variables when Bageo started, *Commands from chat* under *Settings* → *Advanced* has one more switch: *Allow commands in the env chat*. Who may give commands is set with `TELEGRAM_CONTROL_USERS`, several IDs separated by commas. `TELEGRAM_CONTROL=true` can stand in for the switch.

### Discord

1. Open <https://discord.com/developers/applications>, press New Application, then open Bot.
2. On the Bot page, press Reset Token and copy the token.
3. On the same page, turn on **Message Content Intent**. If it is off, the bot cannot read what you type.
4. Invite the bot: under OAuth2 → URL Generator, tick bot, then tick View Channels, Send Messages and Read Message History. Open the URL it makes, and pick your server.
5. For a private channel, the bot also needs read and write permission in that channel.
6. Set up the Discord notification channel ([Notifications → Discord](NOTIFICATIONS.md#discord)), and fill in *Bot token* and *Channel ID*.
7. To find a channel ID: under User Settings → Advanced, turn on Developer Mode, then right-click the channel and choose Copy Channel ID.
8. To find a user ID: with Developer Mode on, right-click your own name and choose Copy User ID.

### Slack

Only Slack can take commands. Mattermost cannot.

1. At <https://api.slack.com/apps>, create an app (Create New App → From scratch).
2. Turn on Socket Mode, and create an app-level token with the `connections:write` scope. It starts with `xapp-`. Copy it.
3. Turn on Event Subscriptions. Under Subscribe to bot events, add `message.channels` and `message.im`.
4. Turn on Interactivity & Shortcuts, and turn Interactivity on, or the buttons will not press.
5. Under OAuth & Permissions, in Bot Token Scopes, add `chat:write`, `channels:history` and `im:history`.
6. Press Install to Workspace, and copy the bot token (it starts with `xoxb-`).
7. Add the app to the channel you will use: in the channel, open Integrations → Add apps.
8. Set up the Slack notification channel ([Notifications → Slack / Mattermost](NOTIFICATIONS.md#slack--mattermost)), and fill in *Bot token*, *App token (commands)* and *Channel ID*.
9. To find a channel ID: open the channel details. It is at the bottom, and starts with `C`.
10. To find a member ID: the profile → ⋮ → Copy member ID.

Slack treats a message that starts with `/` as one of its own commands, so write it as `@your-bot /help`.

### Matrix

Only an unencrypted room works. A private chat in Element is encrypted by default. Open a separate room.

1. Create a Matrix account just for the bot.
2. Sign in to Element with it, and copy the token: All settings → Help & About → Advanced → Access Token. Keep it like a password.
3. With your own account, create a new room and turn off Enable end-to-end encryption. You cannot turn it off after the room exists.
4. Invite the bot account into the room, then join with the bot account.
5. Under Room settings → Advanced, find the room ID (it starts with `!`). A room alias (`#name:example.org`) works too.
6. Set up the Matrix notification channel ([Notifications → Matrix](NOTIFICATIONS.md#matrix)), and fill in *Homeserver URL*, *Access token* and *Room ID*.
7. Under *Who may give commands*, enter your Matrix ID, for example `@lee:example.org` (it is on your Element profile). A room with only you and the bot can be left empty.

Element also treats a message that starts with `/` as one of its own commands, so write it as `@your-bot /help`.

Matrix has no buttons. To confirm, reply **1** or **2**.

## Commands

In a Discord or Slack channel, and in a Matrix room with more than two people, the bot pays attention only to a command that starts with `/`, a message that mentions it, and a reply to its own message.

A number such as `1` or `#2` means an item on the last list this chat showed (`/calls`, `/tasks`, `/errands`, `/status`).

| Command | What it does |
|---|---|
| `/help` | Lists the commands |
| `/status` | The Bageo version, each phone's state, and calls in progress |
| `/calls [count] [today\|yesterday\|YYYY-MM-DD] [missed\|scam] [keyword or number]` | Recent calls, one per line. 5 by default, 20 at most |
| `/call <#>` | One call: the summary, the start of the transcript (600 characters at most), and a link to the console |
| `/tasks` | Things waiting for you |
| `/confirm <#>` · `/ignore <#>` | Accept or ignore a to-do, the same as pressing the button in the console |
| `/errand [date time] <number or contact> <what to do>` | Have the AI call for you, for example `/errand 555-0100 book a table for two at 7 tonight`. Put quotes around a name that has a space. A date and time in front (for example `12/1 08:00`) schedules it for then |
| `/errands` | AI errands and their results |
| `/cancel [#]` | Stop an AI errand (no number = the one in progress) |
| `/say [#] <text>` | Tell the AI one line during a call |
| `/answer <text>` | Answer a question the AI asked you |
| `/mode <phone> ai\|normal` | Switch a phone's mode (`ai` = the AI answers, `normal` = a normal phone). The phone is a name, or a number from `/status` |
| `/contacts <name>` | Find a contact |
| `/block <number> [name or reason]` | Add to the blacklist |
| `/stall <number> [name or note]` | Add to the stall list |
| `/white <number> [name or note]` | Add to the whitelist |
| `/unblock <number>` | Remove from the blacklist or the stall list, and answer normally again |

You can also type in plain words, without remembering a command, for example:

- "Call 555-0100 and book a table for two at 7 tonight"
- "Who called yesterday"
- "Add 555-0100 to the blacklist"

Plain text is sent to Gemini and turned into one of the commands above. It uses the Gemini API key under *Settings* → *Basics*. With no key, the bot asks you to send `/help` and use a command.

## What waits for your OK

These come back first as a summary, with *Go ahead* / *Drop* buttons (you can also reply **1** / **2**). Nothing happens until you press:

- Placing a call.
- Switching a phone's mode.
- Accepting or ignoring a to-do.
- Plain text that was read as "something for the AI to say on a call" or "an answer to the AI's question". Typing `/say`, or replying to that question, is sent at once.

Rules for a confirmation:

- It waits **2 minutes**. After that it is void.
- Only the person who gave the command, in the same chat, can confirm it, and only once.
- A new request replaces the old one. A to-do already handled in the console or on a card is not changed.
- The checks before a call are the same as in the console: emergency numbers, short codes and premium-rate numbers are never dialed, a SIM for that number's country is required, and so on.

## Questions the AI asks you during a call

When an AI errand is unsure and needs you to decide, it asks you first, then goes on with the call. The question goes to every chat that has commands on. The options the AI lists become buttons.

- Within 40 seconds, tap a button or reply to that message.
- The console can answer too. The first answer counts.
- It counts only if you are looking at the live view of that errand (the *Errands* page). The console being open on another page does not count.
- On the phone app, a question notice the phone actually shows also counts. You then have 40 seconds, and tapping the notice opens that question. If notifications are off, it does not count. The computer-linked app has no such notice.
- If no chat with commands on can be reached, you are not looking at that errand, and the phone did not show the notice, the AI does not wait it out. It notes what is still undecided and wraps up.
- The question goes to chats with commands on, to the console, and, on the phone app, to the phone's own notice. It does not go out through an ordinary notification channel.

The result of an AI errand is still sent as an ordinary notification.

## Safety

- Off by default, with a switch for each chat.
- A message from another chat, or from someone else, gets **no reply at all** (it is only written to the log). Other people have no way to tell the bot is there.
- Each chat has two caps, under *Commands from chat* in *Settings* → *Advanced*:
  - *AI calls per chat per hour*: 5 by default, 30 at most. 0 means you can ask only from the console.
  - *Messages per chat per minute*: 20 by default. Over that, it stays quiet until the minute ends.
- Number checks, SIM rules and the queue for an errand are the same as when you create one in the console.
- A reply does not include a key or a password. The transcript is only a short piece.
- Only the sentence you yourself sent is treated as a command. Call transcripts, summaries and what the other person said are not given to the model that reads your messages, so something said on the phone does not become a command.
- In a group, a channel, or a chat with other people, only someone listed under *Who may give commands* can use it. If the list is empty, nobody can. A private chat with the bot does not need a list: a private chat on Telegram, Slack or Discord, or a Matrix room with only you and the bot.
- The same list applies to buttons on a to-do card.

### Setting names

| Console | Settings field | Environment variable | Default |
|---|---|---|---|
| The channel's *Take commands from this chat* | `control` | — | off |
| The channel's *Who may give commands* | `control_users` | — | a group with nobody listed means nobody; a private chat does not need it |
| *Allow commands in the env chat* | `telegram_control` | `TELEGRAM_CONTROL` | off |
| (only the Telegram bot set by environment variables) | `telegram_control_users` | `TELEGRAM_CONTROL_USERS` | a group with nobody listed means nobody |
| *AI calls per chat per hour* | `control_errands_per_hour` | `CONTROL_ERRANDS_PER_HOUR` | 5 (0 to 30) |
| *Messages per chat per minute* | `control_commands_per_minute` | `CONTROL_COMMANDS_PER_MINUTE` | 20 (1 to 120) |

## Other notification channels

A notification channel that cannot chat can still be used:

- **One-tap buttons.** After you fill in *Address in notifications* under *Settings* → *Notifications*, the summary of each call and an appointment notification include buttons or links (*Block*, *Stall*, *Whitelist*, *Accept*, *Decline*, *Cancel booking*). Each link works once, and expires after 7 days. How each channel shows them is in [Notifications](NOTIFICATIONS.md).
- **A command link.** A tool such as Home Assistant, n8n or an Apple Shortcut can send a text command straight to Bageo. How is in the [API](API.md#notifications).

An AI tool (Claude, ChatGPT and others) can use the same actions through MCP. See [MCP](MCP.md).

## How well tested

Discord, Slack and Matrix have been tested only against a simulated server. They have not been tried on a real account.

## For developers

Commands, checks, confirmation and the caps are in `crates/agent/src/control/`. To connect a new chat app, write a thin adapter: turn a message into `control::Inbound` and hand it to `Controller::handle`, or call `POST /calls/api/control/inbound` directly.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
