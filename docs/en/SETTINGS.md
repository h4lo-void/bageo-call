# Settings

The Settings page in the console is where you set how Bageo answers, where notices go, and how backup and updates work. Every item has a default. Install it, fill in the key, and it can be used; adjust the rest later.

After a change, press **Save changes** at the bottom of the page. Nothing takes effect until you do. To drop the changes you just made, press **Discard**.

The Settings page is divided into these sections, in order. The row of sections at the top of the page jumps straight to one:

1. Basics
2. How it answers
3. Errands
4. Sales & scam calls
5. About you
6. Blocked-call announcement
7. Notifications
8. Summary & calendar
9. Backup & restore
10. Check for updates
11. Advanced

Other console tabs: Calls, SMS, Errands, Contacts (Blacklist, Whitelist, Stall list), and System (phone mode, and more).

## I want to…

| I want to | Where |
|---|---|
| Have the AI answer in my name, in my way of speaking | [Basics](#basics), [About you](#about-you) |
| Change the AI's voice, and hear it first | Voice, under [Basics](#basics) |
| Answer in English, or in another language | Language and Region, under [Basics](#basics) |
| Have an important person's call reach my phone | [Forward to your phone](#forward-to-your-phone) |
| Keep a sales or scam caller talking | [Sales & scam calls](#sales--scam-calls) |
| Never answer one number | Contacts. The announcement played when it is refused is under [Blocked-call announcement](#blocked-call-announcement) |
| Send notices to Telegram, LINE, and others | [Notifications](#notifications) |
| Run Bageo from a chat | [Chat commands](CHAT_COMMANDS.md) |
| Back up, move to another computer, or restore | [Backup & restore](#backup--restore) |
| Update Bageo or the local data | [Check for updates](#check-for-updates) |
| Open the console from a phone or another computer | [Using the console from other devices](#using-the-console-from-other-devices) |

## Basics

A few things the AI needs before it starts answering for you.

| Setting | What it does |
|---|---|
| Language | The language the AI speaks with callers. The list has only languages Google officially supports for live calls. |
| Region | The AI follows that region's way of speaking and everyday habits. The default is Decide from the phone number. |
| Your name | How callers address you. The AI uses this name when it talks about you. |
| Answer style | **AI assistant**: it says it is your AI assistant, takes a message, and passes it on. **As me**: it answers as if it were you, and does not agree to anything on your behalf. |
| Gemini API key | The AI voice needs this key. The settings page has a link to get one. How to get it is in [Getting started](GETTING_STARTED.md). |
| Voice | The AI's voice. The default is Charon. The menu lists a few that fit the region first; use the search box for others. One that already exists: press Preview. One that does not: press Make a preview. |
| AI answers calls | Off: a call is picked up and ended at once. To let the phone ring as usual, use Switch to normal phone on the System page or in the phone app. |

### Language and region

- Language lists only languages Google officially supports. A dialect that is not on that list is not switched to on its own. When a caller speaks one of those, the AI answers in the region's main language.
- When Language is **Traditional Chinese**, Region gains **Hong Kong / Macau (Cantonese)** at the end of the list. The AI prefers Cantonese only when that is selected, or a Cantonese voice is selected. Hong Kong or Macau alone still speaks Mandarin. If you pick a voice in another language, the call follows that voice's language.
- A few local ways of speaking are brought in naturally for the region: Egypt (Arabic, in Egyptian colloquial), Switzerland (German: the opening is standard German, and it can follow Swiss German), and Indonesia (the opening is Indonesian, and it can follow Javanese). The voice menus for those regions also add voices labeled Egyptian Arabic, Swiss German, and Javanese.
- The voice menus for Hong Kong, Macau, China, and Malaysia include voices labeled Cantonese. Singapore does not.
- Some languages do not yet support stalling a sales or scam call, call-scenario hints, or short-reply judgment. The settings page reminds you when one of those is selected. A preview that does not exist yet is made once with your Gemini key when you press Make a preview.

### Voice preview

- One that already exists plays as soon as you press Preview. It does not connect.
- One that does not: press Make a preview. Bageo makes it once with your own Gemini key, keeps it, and the next Preview plays it at once. Gemini is not contacted unless you press Make a preview.
- The preview speaks a few sample lines in the language selected above.
- The preview next to a background sound works the same way: one that exists plays at once; otherwise press Make a preview.
- There is no pack to download. Voices downloaded before are removed at startup. Other languages for the interface can still be downloaded.

## How it answers

| Setting | Default | What it does |
|---|---|---|
| Talk style | The middle (the 3rd of 5 steps) | A slider from Casual to Formal. Not applied when your own prompt is in use. |
| Ring before answering | 3 seconds | Rings a little before answering, like a person would. 0 to 8 seconds. 0 = at once. |
| Longest normal call | 5 minutes | 3 to 30 minutes. Near the limit, the AI wraps up politely and hangs up. |
| Answer hidden numbers | On | On: a call with no caller ID is handed to the AI like any other. Off: the blocked-call announcement is played, then the call ends. Your sentence is used only after it has been made; otherwise the built-in sentence is used. |
| Reply in the caller's language | On | The first clear sentence in another language switches it. The reply already being spoken stays in the original language; the next one switches. After that, it takes two sentences in a row. A quick "hello", or words that are not clear, does not switch. |
| Background sound | Off | Adds a little room sound behind the AI's voice (Office, Home, Street, Hospital, and others). The volume can be Quiet, Medium, or Loud, and there is a preview beside it. |
| Your own sounds | — | You can upload your own MP3, WAV, or FLAC, from 10 seconds to 10 minutes, within 20 MB, at most 10. Backups do not include these sounds. |
| Shop mode (standalone phone app) | Off | The AI answers like shop staff and treats callers as customers; you can give a *Shop name*. The same card has *Opening line*. Leave it blank to use the default for the current setup, and press *Preview* beside it. If the assistant line does not say it is an AI, a note appears; you can still save. Answered calls, texts and call-backs never give your name. AI errands still give your name. Scam protection and stalling of sales calls are off while it is on, including with your own prompt; the *Stall list* still talks. With your own prompt, a blank opening still uses the shop's default; texts and call-backs still use the shop name. |

### Forward to your phone

Choose whose calls can be put through to you, and when. This does not replace calling the police or an ambulance.

| Setting | What it does |
|---|---|
| Turn on forwarding | Off by default. |
| Transfer | **Don't answer: send to your phone**: the phone rings as usual. **AI answers, puts you through if urgent**: if it is urgent, the caller is asked to hold and your phone is called; once you pick up, you talk to them directly. If you do not pick up, the AI says you will call back as soon as you can. |
| Your own phone number | When it is urgent, the phone calls this number to reach you. With AI answers, puts you through if urgent and no number filled in, you only get a notice. |
| Who can be forwarded | **Whitelist**, **Other contacts**, **Numbers not in your contacts** (includes hidden numbers; a stranger saying it is urgent may be a scam, so turn this on only if you need it). People on the Blacklist or the Stall list are never forwarded. |

Before using Don't answer: send to your phone, switch the phone to Normal phone, then dial `**67*your number#` to turn on forward-when-busy. If that is not on, the caller reaches voicemail.

## Errands

What the AI goes by when it calls someone for you. In the phone app, this page also has the notice for its results.

| Setting | What it does |
|---|---|
| AI calls: call as | **Your assistant** or **You in person**. Each errand can still pick its own. |
| Booking name | The name given when a place asks who the booking is for. Blank means none is given. Example: Lee. |
| Callback number | The number left when a place asks for a callback. Example: `0912345678`. |
| Different name or number by SIM region (optional) | Not needed if all your SIMs are from one region. To use another name or number for the SIMs of one region, press **Add**, choose the SIM region and fill it in. A blank field uses the one above. SIMs from the same region share one entry. |

## Sales & scam calls

What the AI does when the caller is clearly selling something or running a scam.

| Setting | What it does |
|---|---|
| Keep them talking | The AI acts interested and keeps asking for details, to waste their time. It gives out nothing and agrees to nothing. Off: it declines politely and hangs up. |
| Check every call for sales and scams | On: a new script it has not heard before can still be caught, and a bit more quota is used. Off: only calls that use common sales or scam wording are checked. |
| Longest such call | 30 minutes by default, from 3 to 360 minutes (6 hours). The longer the call, the more of your Gemini quota it uses. |

## About you

A few short answers help the AI sound like you on the phone. All of them can be left empty.

| Setting | What it does |
|---|---|
| Who calls this phone most? | Family and friends, People from work, or Both. |
| Your work or day, in one line | At most 120 characters. |
| Things you often say, Things you never say | Press Enter or add a comma to add one. The AI uses a phrase of yours now and then, and avoids the ones you never say. |
| What to ask for in a message | The caller's name, a callback number, what it is about, and how urgent. |
| Where should parcels and deliveries go? | At most 80 characters. |
| Anything else the AI should know | At most 300 characters. |
| Other names callers use for you | An English name, a nickname, one per line, at most 10. When the AI hears one, it knows they are asking for you. |
| Status note | Turn on Use this note on calls first, or it is not used. Write how things are right now, for example where a parcel should go. The AI mentions it only when it fits the call. At most 400 characters. |
| Notes the AI may answer from | Things a caller might ask, one per line. The AI must not make up anything that is not written here. At most 6000 characters. |

## Blocked-call announcement

The announcement played when a Blacklist call or a hidden number is refused. The Blacklist is managed in Contacts. When the AI cannot answer, your sentence is not played; the built-in sentence still is.

- The default voice is the same as the AI's voice. You can pick another under Announcement voice. The language is the same as Language under Basics. After you pick one, press Save changes. A voice name you picked before is still there.
- What the announcement says can be a sentence you type, at most 200 characters, shared by every SIM. Leave it empty for the built-in sentence.
- When you have written one, it is made into speech with your Gemini key. If that cannot be done, or there is no key, the built-in sentence is still used. Once it is made, it stays on this computer, and playing it does not connect again.
- To hear it first, press Preview the announcement. One that exists plays at once; otherwise press Make a preview. If it was not made, press Try again.
- How a Blacklist number is refused (hang up while it rings, or answer, play "not available", then hang up) is chosen in Contacts.

## Notifications

You are notified when a call comes in, and a summary is sent after it ends.

| Setting | What it does |
|---|---|
| Send notifications | Off: no channel receives a message. |
| Channels | Press Add channel, pick a service, fill in the details, and press Send test to confirm. How to fill in each service is in [Notifications](NOTIFICATIONS.md). |
| Address in notifications | Links in notices use this address. When you open them from outside home, enter an address that can be reached from there. Empty = automatic. |
| All phone notifications (standalone phone app) | On by default. Off: no other notification appears on the phone; important callers and urgent calls still ring, and your notification channels (such as Telegram) are unchanged. |

On the phone-only app, *Do Not Disturb while AI answers* keeps the phone quiet while the AI answers. Turning it off during a call, or while a mode switch has not finished, still lets important callers and urgent calls ring, and Do Not Disturb turns off after the call or the switch ends. While it is on, an ordinary call the AI does not answer rings and vibrates, unless you had set silent, vibrate, or Do Not Disturb before AI answering. If none was saved, it rings. The phone then returns to the quiet state. Sales calls, blacklist numbers, and calls already judged a scam do not ring because of this.

A Telegram, Discord, Slack, or Matrix channel can turn on **Take commands from this chat**. See [Chat commands](CHAT_COMMANDS.md).

### Forward received texts (standalone phone app)

*Settings → Permissions and advanced → Forward received texts*. Off by default; the phone app forwards nothing until you turn it on and allow it to receive texts. Each text the phone receives, **verification codes included**, then goes to your notification channels (the ones under *Notifications*, with *Also send notifications to chats* on). The app keeps no copy: a text waits in its private queue only until a channel took it (at most 100 texts, 3 days), and turning the switch off empties the queue. With no channel set up, nothing is forwarded or kept. After a restart, texts that arrive before the first unlock are forwarded right away only when the [SMS hook](../../android/README.md#optional-sms-hook) is active; otherwise they follow once the phone is unlocked.

## Summary & calendar

After each call the AI writes a short summary. There is normally nothing else to set.

| Setting | What it does |
|---|---|
| Summary service | Uses your Gemini key by default. To use another service, choose Another service, then fill in the API address, the model, and the API key. Any service that speaks the OpenAI format works, for example `https://api.openai.com/v1`. |
| Suggest calendar events | When a date was agreed on the call (a delivery, an appointment), the summary includes an Add to calendar link. |
| Booking calls | **Off**, **Take a note and ask me** or **AI books from this computer's calendar** (see below). With the note, when the caller wants to set a time the AI takes it down without agreeing. You then press Accept or Decline under To do on the Calls page, or in the notice. In the standalone phone app the third choice is *Check phone calendar*. |
| Text the caller | After you decide, the phone that took the call texts them (mobile numbers only). Off: the AI calls them back instead. |
| Default reply | **Automatic (by number)**: a text to a mobile, an AI call-back to a landline. You can also choose Always a text, or Always an AI call-back. A number that cannot be called back (abroad, a toll-free number, and the like) and a hidden number are not told. |

**Standalone phone app: check the phone calendar.** Under *Settings → Appointments & calendar*, set *Booking calls* to *Check phone calendar* and allow calendar access.

**With a computer: AI books from this computer's calendar.** Pick it on the console under *Settings → Summary & calendar*. The AI looks only at the bookings, holds, time off and hours on the computer, shared by all connected phones. A booking is recorded on the computer; with a phone offline you can still accept, move or cancel on the console, and only a text or call-back needs the phone. The table below applies to both, except rows marked standalone phone app.

| Setting | What it does |
|---|---|
| When free | **Hold until I accept** (default), **Book right away**, or **Book contacts right away** (contacts and whitelisted numbers are booked, others are held). |
| Days, Hours, Second time range | Default Monday to Friday, 09:00–15:00. |
| Length, Gap between | Default 1 hour and no gap. Length 5 minutes to 8 hours, gap up to 2 hours. |
| Earliest notice, Book up to | With the first off, at least 30 minutes ahead. The second defaults to 30 days, 1 to 180. |
| Hold for | Default 48 hours, 30 minutes to 7 days, at most until the time itself. |
| Remind me before (standalone phone app) | Off by default. Adds a reminder to the calendar event. |
| Add bookings to, Check these (standalone phone app) | With none picked, the primary calendar. Shown calendars are checked by default, and the one written to always is. Of other events only busy or free is used. |
| Callers can cancel or change | Off by default. Needs a clear yes from the caller; anything uncertain is left to you. |
| Cancel ahead | Shown only while the row above is on. No limit by default, up to 30 days. A cancel or change asked later than this is not done; you decide. The AI only says that it is passed on to you (answering as you, that it has been noted), and promises no reply. Your own cancel and time off are not held to it, nor is a booking the caller made in the last 10 minutes. A booking the caller has just moved is judged by the time it had before. It does not apply after going back to an older version. |
| What to ask | Name, Phone, Party size, What it's for, Please note, or your own. Nothing by default. |
| How to tell the caller | Automatic (by number), Text, AI phone call, or Don't tell them. |
| Text callers a reminder, How long before | Off by default; may cost money. Default 24 hours before (1 hour to 7 days); one that would fall between 9 pm and 8 am goes at 8 pm the evening before. |

To stop using bookings, turn off *Bookings*: on the computer console under *Settings → Summary & calendar*, in the standalone phone app under *Settings → Permissions & advanced*. The *Bookings* tab is hidden and the AI takes no appointments and does not check the calendar. Bookings already made and your rules are kept.

## Backup & restore

A backup file holds keys and passwords. Keep it where only you can get it.

| Setting | What it does |
|---|---|
| Automatic backup | Don't back up automatically, Every day, Every week, or Every month. The default is every week. Press Choose items to decide what is saved. |
| Save backups to | Empty uses the default location. To change it, enter the full path of a folder. Set a Windows network folder (such as `\\nas\backups`) on the computer running Bageo, in the console at `http://localhost:8787`. You can press Open folder. |
| Back up now | Saves one now, and you pick which items this run includes. |
| Export settings, Import settings | For moving to another computer. |
| Backup files | Lists the backups you already have. One of them can be restored. |

Items you can pick: Settings; Keys, passwords and connections; Contacts, Blacklist and Whitelist; Your own number notes and scam numbers; SIM card details; AI errands. Those six are backed up by default. Call records and recordings, Texts, and To do items have to be ticked yourself.

Before a restore, Bageo saves the current settings to a separate file. How many automatic backups to keep, and whether backup files are encrypted, are under [Advanced](#advanced).

## Check for updates

Files are downloaded straight from GitHub. Local data is not updated on its own. It connects only when you press the button.

| Item | What it does |
|---|---|
| Bageo | Shows the current version. Press **Check for a new Bageo** to see whether a newer one exists. |
| Local data | Press **Check for data updates**. One update file is downloaded, with ways of speaking, everyday habits, and scam data for each place. The next call is the first to use it. To go back, press **Restore the built-in version**. |
| Other languages | Press **Manage languages** to download console and notification text for other languages. |

The Linux archive can update itself too: press **Update** next to the new Bageo. Bageo closes and comes back as the new version. This needs a program folder Bageo can write to; if it can't, the page says to download the new version instead.

The version from before stays in `.bageo-update/old` in the program folder. If the new version can't run on this computer, it isn't installed. If it can't be put in place or doesn't start, the version from before comes back by itself. If the new version starts and then stops on its own, Bageo doesn't switch back: copy the files from `.bageo-update/old` back into the program folder.

## Advanced

Most people never need the settings here.

### Basics

| Setting | What it does |
|---|---|
| Language of notifications and summaries | The notices and summaries you read use this language. It does not change the language the AI speaks to callers. The default is the same as Language. |
| If asked, don't say it's an AI | Applies only when As me is selected. Off: asked whether it is you, or whether it is AI, it says plainly that it is an AI speaking for you. |
| Languages for each SIM | Press Add a SIM region. Pick a region and a main language for each SIM, and add up to two more languages. A call to that SIM starts in the main language. A number from abroad is judged by its country code, and uses the extra language when that region is one of them. The phone app needs to be 1.0 or newer. |
| Receive texts from the phone | On by default. Off: texts the phone receives are not stored, and you are not notified. A text Bageo sends for you (for example an appointment reply) still goes out. |
| Send the caller's number to Gemini | On by default. The AI uses it to check the call-back number a caller leaves. Off: no digit of it goes to Gemini or the summary service, and a misheard digit is not corrected. You still see the number everywhere. In the standalone phone app it is under *Settings → Permissions and advanced*. |

### How it answers

| Setting | What it does |
|---|---|
| Live model | The model the AI talks with. The default is `gemini-4-live`, and it rarely needs changing. `gemini-3.8-live` and `gemini-3.8-live-extended-thinking` from older settings have been removed and are switched to the default automatically. |
| Thinking level | Low, Medium, or High. Only a model with "thinking" in its name uses this. The default `gemini-4-live` does not. |
| Backup Gemini keys | One key per line. When the main key reaches its limit or fails, the call switches to the next key at once and keeps going. |
| Get the AI ready while the phone rings | Recommended on: the AI speaks the moment it picks up. Off: the caller waits 1 to 3 seconds. |
| Let the caller interrupt | The AI stops and listens when the caller talks over it. Some phones cannot do this; Bageo decides by itself. |
| Let Gemini tell when they finish | Recommended on. Off: loudness alone decides instead. |
| Your own prompt | Filled in, it replaces the talk style and local habits. Each answer style keeps its own. Write the name as `{owner}`. Empty uses the built-in prompt. Press Show the built-in prompt to read it. |

### Commands from chat

A chat has to have commands turned on in a channel under Notifications first. See [Chat commands](CHAT_COMMANDS.md). This section only sets the limits:

- **AI calls per chat per hour**: 5 by default, at most 30. 0 = an AI errand cannot be started from a chat.
- **Messages per chat per minute**: 20 by default. Past that, that chat gets no more replies for the rest of the minute.

### Backup & restore

- **Automatic backups to keep**: 10 by default, from 1 to 100.
- **Encrypt backup files**: protects the copy you keep on an external drive, in the cloud, or in a network folder.
- **Backup password**: if you forget the password, those backups cannot be opened, and Bageo cannot recover them either.

### Records, network and password

| Setting | What it does |
|---|---|
| Days to keep records | 15 by default, from 1 to 365. Calls and recordings, texts, and AI errands are deleted automatically once they are older than that. To do items are deleted on the same count; one with an appointment goes only when both its time and its last change are older than that, confirmed or not. When you delete call records yourself, appointments to come and ones waiting for you stay, without what was said on the call. |
| Network name | Devices on the same network can open the console at `http://name.local`. The default is `bageo`. Only letters, numbers, and a hyphen (-) are allowed. Empty = off. |
| Console password | Required to open the console. The same browser does not ask again for 30 days. It can be changed here. It cannot be removed. |
| Log out on this device, Log out everywhere | Changing the password logs out every device. |
| Phones can also connect over Wi-Fi | On: after a phone has been connected by USB once, it can keep using Wi-Fi with the cable unplugged. Off: a phone can connect only by USB. |
| Pair phones again | Use this if a phone was lost, or someone else used it. |

### Let other AI tools connect (MCP)

Lets an AI tool such as Claude or ChatGPT look up your calls and to-dos. Leave it off if you do not need it. How to use it is in [MCP](MCP.md).

| Setting | What it does |
|---|---|
| Turn on MCP | It works only when this is on and the Token below is set. The address is the console address plus `/mcp`. |
| Token | Enter this Token in the AI tool (as a Bearer token). At least 24 characters. A shorter one is easy to guess. |
| May it ask the AI to place calls? | **No (look up only)** (the default), **Yes, but ask me in a chat first** (needs a chat that takes commands), or **Yes, call right away**. |
| Most AI calls per hour | All AI tools together, from 0 to 30, 3 by default. |
| Allowed websites | Only for an AI tool that runs in a web page: one address per line, for example `https://app.example`. Otherwise leave it empty. |

## Settings at startup

The items below are set with environment variables when Bageo starts. They are not in the console. Most people do not need to touch them. With Docker, only variables listed under `environment:` in `docker-compose.yml` are passed in. To use another, add a line yourself.

| Variable | Default | What it does |
|---|---|---|
| `AGENT_HOST` | Not set | Not set: Bageo lets devices on the same network open the console by itself. `127.0.0.1`: this computer only. `0.0.0.0`: every network interface is open, and then `CALLS_UI_TOKEN` and `DEVICE_TOKEN` must be set. |
| `AGENT_PORT` | `8787` | The port for the console and for the phone connection. |
| `CONSOLE_PORT_80` | On | When `AGENT_HOST` is not set, the console also opens port 80, so the address does not need `:8787`. Set `off` and it does not. |
| `CALLS_UI_TOKEN` | Empty | The console password. It can also be set under Advanced in the console. See Console password above. |
| `DEVICE_TOKEN` | Empty | The password a phone must present to connect to Bageo. Set it when a phone leaves USB and connects over Wi-Fi, or from another computer. |
| `PUBLIC_URL` | Automatic | The same as Address in notifications in the console. If the console has one filled in, that one wins. |
| `MDNS_NAME` | `bageo` | The same as Network name in the console. `off`, `0`, `none`, `false`, or empty all turn it off. |
| `PHONE_WIFI_PORT` | `AGENT_PORT` + 1 | The port a phone uses to connect over Wi-Fi. `0` = off. |
| `CALLS_DATA_DIR` | `data/calls` (`/data/calls` in a container) | The folder for call records, recordings, and settings, relative to where Bageo was started. Settings changed in the console are stored in `config/settings.json` inside it. |
| `CALLS_RETENTION_DAYS` | `15` | The default for how many days records are kept. Days to keep records in the console can change it. |
| `TZ` | This computer's time zone | Times in notices, and "today", use this zone, for example `Asia/Taipei`. Set it only when the zone is not the computer's. |
| `USB_BRIDGE` | `on` | Set `off` and Bageo does not touch `adb` (phones use only Wi-Fi, or another computer handles USB). |
| `ADB_BIN`, `ADB_SERIALS` | Automatic, every phone | When more than one `adb` is installed, set the path. To handle only some phones, list their serials separated by commas. |
| `USB_BRIDGE_INTERVAL_SEC` | `15` | How often the USB connection is checked, from 5 to 300 seconds. |

The default place for settings and data is `data/calls` in the folder Bageo was started from, with settings in `config/settings.json` inside it. `CALLS_DATA_DIR` can move that place.

## Using the console from other devices

When `AGENT_HOST` is not set (the default for an installed copy), a phone or computer on the same Wi-Fi opens the console at `http://bageo.local/`.

1. First open the console on the computer running Bageo, and set a console password. Until a password is set, another device only sees a page telling you to set the password on that computer first.
2. On the phone or the other computer, open `http://bageo.local/` and enter the password.
3. If it does not open, go to About on the System page and look at Console address. That shows the addresses that work right now, and a QR code. Scanning it with the phone's camera opens the console. Some older Android phones cannot open a `.local` address. Use the IP address listed there instead.

The first time on Windows, an "Allow access" window appears. Choose private networks. If you picked the wrong one, go to Windows Security → Firewall & network protection → Allow an app through firewall, and tick Private for Bageo (`agent.exe`). If other devices still cannot open it, see [Troubleshooting](TROUBLESHOOTING.md).

Opening the console from another device does not need `AGENT_HOST`. Set it before startup only when Bageo should wait for connections on every network interface on purpose (Docker, or a computer with no screen):

```ini
AGENT_HOST=0.0.0.0
CALLS_UI_TOKEN=choose-a-long-random-string
```

When `AGENT_HOST` is set (including Docker), a console password still has to be set first. On a computer with no screen, set it with `CALLS_UI_TOKEN`. `AGENT_HOST` can also be this computer's address on the local network (for example `192.168.1.20`). After that, a phone no longer uses the separate pairing port. It connects to the console's port. A phone that is not plugged in by USB connects with a pairing code, or you set `DEVICE_TOKEN` as well.

This connection is unencrypted HTTP. That is fine on a home network you trust. It is not suitable for the open internet. To connect from outside, use a VPN, or a reverse proxy that has HTTPS. Do not forward the port directly. With a reverse proxy, set the console password first, then put the outside address in Address in notifications under Notifications.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
