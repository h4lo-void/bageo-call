# Bageo SMS forwarder: Android text messages to Telegram and other channels

`sms_forward.py` forwards the text messages (SMS) that arrive on your Android phones
to the notification channels set up in the Bageo web console (*Settings →
Notifications*): Telegram, Discord, a webhook and the others Bageo supports. It is
optional and experimental. Bageo works without it, and nothing starts it for you.

A newer Bageo also keeps every forwarded text on the console's **SMS** page, where you
can read, search, reply in conversation threads and delete messages, and shows desktop
notifications in **Bageo Status**.

It runs on the computer the phones are plugged into, reads them over `adb` and uses
only the Python standard library (Python 3.10 or newer; tested with 3.12 on Windows).
It works with Bageo 1.0: it needs only Bageo's
`POST /calls/api/notify/send` route, and on the phone either nothing (inbox) or the
Bageo app's optional SMS hook. The texts Bageo itself sends to callers (appointment
replies) go out through the phone app and are unrelated to this script.

**Status:** the logic is covered by offline tests with fake phones. On real phones it
has been used on rooted Pixels only. Reading a phone without root (inbox only) is
covered by the tests but untried on a real device. Expect rough edges on other devices
and Android versions.

**After upgrading Bageo:** Bageo now takes nothing before its console has a password,
from this computer neither. If you never set one, forwarding stops after the upgrade
(`deliver failed … 403`): set the console password on the computer Bageo runs on, then
put the same password in `AGENT_TOKEN`.

Contents: [What it does](#what-it-does) · [Requirements](#requirements) ·
[Run it](#run-it) · [Settings](#settings) · [Start at login](#start-it-when-you-log-in) ·
[Privacy](#privacy) · [Troubleshooting](#troubleshooting)

## What it does

For every phone that `adb devices` lists as `device`, except one running the
phone-only edition, it reads two sources:

| Source | How | Needs |
|---|---|---|
| **Inbox** | `adb shell content query --uri content://sms/inbox`, every 60 s, rows newer than a saved position | USB debugging. No app on the phone. |
| **Hook queue** (optional, faster) | One small file per incoming SMS, written on the phone by the Bageo app's SMS hook, checked every 4 s | The app, an LSPosed-compatible framework, root. See [Requirements](#requirements). |

- **Each message once.** A message seen by both sources is sent once. Two copies are
  one message only when all of these are the same: the phone, the sender's whole number
  (spaces and dashes aside), the text character for character (only spaces at the start
  and end aside: no case, space or Unicode folding, so no language is misread) and the
  sent time, the service centre's stamp in the message (within 2 seconds: the hook and
  the messages app read the same stamp). One forwarded message stands for one copy.
  - Two messages from one source (two inbox rows, two hook files) are always two
    messages, even with the same words in the same second, and however late a row was
    written (a phone clock that runs ahead makes every row look late). A copy only
    comes from the other source. With several alike, a copy goes with the one of the
    same sent time first, else the nearest.
  - When the agent answers that it already has a message (`skipped: duplicate`), it is
    done and not sent again, but it stands for no other message.
  - A phone that stays locked after a restart keeps its texts from the messages app
    until it is unlocked, for days if nobody unlocks it. The hook forwards them as they
    arrive; at the unlock Android writes them to the inbox with that day's date and
    new row ids, so row ids cannot tell they are copies; their sent time does, for 60
    days (`skip ...` in the log).
  - A text held back by the network, or by a phone without the hook, is forwarded
    however late, and so is the same wording sent at another time.
  - Without a sent time on either side nothing is matched: the message goes out. A
    hook file from an old build of the app (no `ts`) and its inbox copy then both go
    out. Messages forwarded by a version before this one were not remembered this
    way, so a copy of one of those that reaches the inbox later goes out again (the
    agent does not match it either: what it kept then does not say its source). This
    is on purpose: without that proof, guessing could drop a real text.
- **No backlog.** What is already on a phone when the script first sees it is never
  forwarded: the inbox position starts at the newest message, and hook files already
  waiting are deleted (the messages stay in the phone's inbox).
- **Retries.** A message that could not be delivered stays where it is and is tried
  again. An `{"ok": false}` answer from the agent (no channel accepted it) counts as
  not delivered.
- **Calls first.** While the agent has a call in progress, the inbox is not polled (the
  hook queue still is). If the agent is not running, polling continues and delivery is
  retried.
- **Flood guard.** More than 20 not-yet-forwarded messages in an inbox at once are
  skipped and one notice is sent instead, for example after a long outage or on a
  restored phone.
- **SMS only.** MMS and chat (RCS) messages are not in the SMS inbox and are not
  forwarded.
- **How each phone forwards.** Once a minute it reads `pixel-sms-hook.json`, what the
  hook found when the phone started (never a text or a number), and tells Bageo
  (`POST /calls/api/sms/hook-status`, every 5 minutes or when it changes). The console's
  System page then shows each phone as "Right away (even when locked)", "Only after
  unlocking" or "Off", with the reason. An older Bageo without that route is asked
  again an hour later; forwarding is not affected.
- **Phone-only edition is skipped.** A phone whose installed Bageo app is the
  phone-only edition (it registers components the computer edition does not) is not
  read. The script does not seed it, does not read or delete its hook queue, does not
  read its inbox, and does not list it on the System page. That edition
  forwards its texts itself, once its owner turns on *Forward received texts* in the
  app (off by default); reading it here too would send the same text twice. The check needs no root. With root it also looks at the module folder, and a
  phone that was switched to the computer edition (that module enabled, and not marked
  disabled or removed) is forwarded as usual. The check is repeated after a reconnect
  and about every 10 minutes, not on every cycle. `health.json` marks such a phone
  with `"standalone": true`.
- **Retail name.** The name stored for a phone is the name it is sold as, when the
  phone publishes one (`Redmi K60 Ultra`, not `23078PND5G`). A code saved by an older
  version is replaced the next time the script starts. The name the owner typed for
  Bluetooth or the device is never read: that can be a person's name.

A forwarded message looks like this. The labels follow `SMS_LANG`; the SMS text is
passed on as it is. A text of several lines gets a bar in front of every line after the
first, so nothing in it can pass for a label.

```text
New SMS
From: +15555550123
To: +15555550100
Original SMS: Your parcel is on its way.
Device: Pixel 7 (TESTSERIAL0001)
```

`To` is the number or carrier of the receiving SIM, left out when the phone does not
tell. A `Received` line is added when a message is forwarded more than five minutes
late, in the agent's time zone (the `local_time` of its `/health`). The agent removes
control characters, cuts a notification at 3500 characters and, when its language is
`zh-TW`, converts Simplified Chinese to Traditional.

## Requirements

- The Bageo agent, running, with at least one notification channel
  ([Notifications](../../docs/en/NOTIFICATIONS.md)).
- `adb` (Android platform-tools). **Bageo Status** and the start scripts offer to download it.
- Each phone connected by USB, with **USB debugging** on and this computer allowed.

**For the inbox,** the phone must have been unlocked once since it was switched on.
Android keeps the SMS database in credential-encrypted storage, which stays locked
after a restart until the PIN, pattern or password is entered once (*Direct Boot*).
Until then the log says `inbox … unreadable`. Nothing is lost: the inbox position is
kept, so after the unlock the script forwards what arrived in the meantime (within the
`SMS_FLOOD_CAP` limit). A phone that answers calls usually sits locked after a power
cut or an update, so unlock it once after every restart. Most phones let adb read SMS
with `content query`; some devices and Android versions refuse. A rooted phone is then
read through `su`; an unrooted one cannot be read.

**For the hook queue** (optional, faster, works even before the first unlock): the
Bageo app, an LSPosed-compatible framework with the app enabled as a module for
`com.android.phone` ([Optional SMS hook](../../android/README.md#optional-sms-hook)),
and root for adb's shell (`su`); the phone may ask once whether *Shell* may have root
access. Without all of this the script falls back to the inbox by itself. The hook
writes into the phone process's device-protected storage, which is readable before the
first unlock, so new texts are forwarded right after a restart too.

## Run it

```text
cd tools/sms_forward
python sms_forward.py             # runs until you stop it (Ctrl+C)
python sms_forward.py --once      # one cycle, then exit
python sms_forward.py --dry-run   # one cycle; shows what it would do
```

1. Start it once. The first normal run only records where each phone's inbox stands.
2. Send the phone a new SMS; it should arrive in your channels.
3. When it works, [start it at login](#start-it-when-you-log-in).

`--dry-run` sends, deletes and saves nothing (it still writes to the log). Only one
copy runs at a time: a second one finds the lock file and exits. Tests (no phone, no
adb, no network): `python -m unittest` in this folder.

## Settings

Set environment variables, or `KEY=VALUE` lines in `<SMS_HOME>/sms_forward.env` (copy
[`sms_forward.env.example`](sms_forward.env.example)). The environment wins over the
file. All are optional.

| Variable | Default | Meaning |
|---|---|---|
| `AGENT_URL` | `http://127.0.0.1:8787` | Where the agent listens. |
| `AGENT_TOKEN` | *(none)* | The agent's `CALLS_UI_TOKEN` (the console password), sent as `Authorization: Bearer <token>`. Needed: the agent takes nothing before its console has a password (`deliver failed … 403` until one is set). |
| `SMS_LANG` | the agent's language | Label language: `en`, `zh-TW`, `zh-CN`, `ja`, `ko`, `es`, `fr`, `de`, `pt`. Unset: the agent's language, asked again every minute; until the agent has told it, messages wait (at most three minutes, then English). |
| `ADB_BIN` | found automatically | Full path of `adb`. Unset: the adb an agent on this computer reports, then `adb` on the `PATH`, then the Android SDK (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, the usual SDK folders), then a `platform-tools` folder in the repository root or the current folder. |
| `SMS_SERIALS` | every phone | Only these serials (as in `adb devices`), comma separated. |
| `SMS_SIM_NUMBERS` | *(none)* | `ICCID=label` pairs, comma separated, for SIM cards that do not report their own number. The label is shown as `To`. |
| `SMS_USE_SU` | `1` | `0` = never run `su` on a phone: no hook queue, inbox as the shell user only. |
| `SMS_PUSH_SEC` | `4` | Seconds between checks of the hook queue. |
| `SMS_INBOX_SEC` | `60` | Seconds between inbox polls. |
| `SMS_FLOOD_CAP` | `20` | More new inbox messages than this at once are skipped. |
| `SMS_HOME` | `~/.bageo-call/sms` | Folder for the state, log, lock and settings file. Environment only. |
| `SMS_ENV_FILE` | `<SMS_HOME>/sms_forward.env` | Another settings file. Environment only. |

Files in `SMS_HOME`:

| File | Contents |
|---|---|
| `state.json` | Inbox positions and fingerprints of forwarded messages. |
| `health.json` | What the last cycle saw; handy for checking that the script is alive. |
| `sms_forward.log` | The log. Moved to `sms_forward.log.1` when it passes 2 MB, so about 4 MB in total. |
| `sms_forward.lock` | Keeps a second copy from running. |

## Start it when you log in

Put your settings in `<SMS_HOME>/sms_forward.env` so they apply however the script is
started, and replace the paths below with your own. These are minimal examples.

**Windows (Task Scheduler)**, in PowerShell from the repository root. `pythonw.exe`
runs it without a console window:

```powershell
$python = (Get-Command pythonw.exe).Source
$script = (Resolve-Path .\tools\sms_forward\sms_forward.py).Path
Register-ScheduledTask -TaskName "Bageo SMS forwarder" `
  -Action (New-ScheduledTaskAction -Execute $python -Argument "`"$script`"") `
  -Trigger (New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME) `
  -Settings (New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) `
    -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries)
```

Remove it with `Unregister-ScheduledTask -TaskName "Bageo SMS forwarder"`.

**macOS (launchd)**: save as `~/Library/LaunchAgents/com.bageocall.sms-forward.plist`,
then run `launchctl load ~/Library/LaunchAgents/com.bageocall.sms-forward.plist`.
launchd starts programs with a short `PATH`, so set `ADB_BIN` in the settings file.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.bageocall.sms-forward</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/bin/python3</string>
    <string>/Users/you/bageo-call/tools/sms_forward/sms_forward.py</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict>
</plist>
```

**Linux (systemd user unit)**: save as `~/.config/systemd/user/sms-forward.service`, then
run `systemctl --user daemon-reload` and `systemctl --user enable --now sms-forward`.
To keep it running while you are logged out: `loginctl enable-linger $USER`.

```ini
[Unit]
Description=Bageo SMS forwarder

[Service]
ExecStart=/usr/bin/python3 %h/bageo-call/tools/sms_forward/sms_forward.py
Restart=on-failure
RestartSec=30

[Install]
WantedBy=default.target
```

## Privacy

- **Where your messages go.** The sender, text and receiving number of every SMS,
  one-time codes included, go to the agent and from there to every enabled
  notification channel. Those are services run by other parties (Telegram, Discord, a
  webhook, …). Forward only what you are willing to store there.
- **On the way to the agent.** With the default `AGENT_URL` nothing leaves the
  computer before the agent sends it on. If the agent runs on another machine, the
  messages and `AGENT_TOKEN` travel as plain HTTP unless you give an `https://` URL.
- **`state.json`** holds phone serials and model names, each inbox position (row id
  and timestamp), and for each forwarded message a shortened SHA-256 fingerprint of
  phone + sender + text with its sent time, when it was forwarded, its source and row
  id or hook file name, dropped after 60 days. No message text, no phone
  numbers. A fingerprint cannot be read back, but a short, guessable text could be
  confirmed by trying candidates.
- **`health.json`** holds the process id, timestamps, counters, serials and models.
- **`sms_forward.log`** holds serials, models, row ids and the last four digits of
  sender numbers (sender names only as a length). Never message texts or whole phone
  numbers.
- **`sms_forward.env`** may hold the agent's token and your SIM numbers. Keep it
  private. When the script creates the folder on macOS or Linux, only you can read it;
  if you create it yourself, restrict it yourself (`chmod 700`).
- **On the phone,** a hook file holds the full text until it is delivered, then it is
  deleted.

## Troubleshooting

Look at `sms_forward.log` and `health.json` in `SMS_HOME` first.

| What you see | What to check |
|---|---|
| `adb not found` | Install Android platform-tools, or set `ADB_BIN`. |
| A phone is missing from `health.json`, or its `adb` is `unauthorized` / `offline` | Run `adb devices`. Unlock the phone and accept *Allow USB debugging*; try another cable or port. With `SMS_SERIALS` set, check the serial. |
| `deliver failed … no answer` | The agent is not running, or `AGENT_URL` is wrong. Messages are kept and sent later. |
| `deliver failed … 403` | Bageo has no console password yet: it takes nothing before one is set. Set it on the computer Bageo runs on and put the same password in `AGENT_TOKEN`. |
| `deliver failed … 401` | The console has a password (`CALLS_UI_TOKEN`) and `AGENT_TOKEN` is not set or is not the same. Set it to the console password. Until then nothing is forwarded; `health.json` shows `notify_error` and `agent_auth_rejected: true`. |
| `deliver failed … no notification channel accepted it` | No channel is set up, or every channel failed. Use the test button under *Settings → Notifications*. |
| `inbox … unreadable` | Normal right after a restart: the inbox stays locked until the phone is unlocked once (*Direct Boot*). Unlock it; what arrived meanwhile follows. If it stays after unlocking, this phone does not let adb read SMS; a rooted phone is read through `su` instead. |
| Texts arrive late after a power cut or an update | The phone restarted and waited, locked, for its PIN. Unlock it once; install the optional SMS hook to forward texts even before that. |
| `hook queue … not readable` | Normal on a phone without root or without the hook; the inbox is used. Set `SMS_USE_SU=0` to stop it trying. |
| Old messages did not arrive after the first start | Intended: only messages that arrive after a phone was first seen are forwarded. |
| A notice says messages were skipped | More than `SMS_FLOOD_CAP` new messages appeared at once. They stay in the phone's inbox. |
| The same SMS arrives twice | `adb devices` lists the phone twice (USB and wireless debugging). Name one of them in `SMS_SERIALS`. |
| A phone never appears under System → SMS forwarding, and the log says `standalone edition` | That phone runs the phone-only edition. It is skipped on purpose. This script does not forward its texts. The phone app forwards them itself only when you turn on *Forward received texts* in its settings (off by default). |
| Phones drop their connection to the agent when this script starts | Two different adb versions are installed and each restarts the adb server. Set `ADB_BIN` to the adb the agent uses. The script itself never runs `adb kill-server`. |
| `another sms_forward.py holds the lock` | It is already running, for example from the login task. |
| Labels are in the wrong language | Set `SMS_LANG`. Without it the agent's language is used; messages wait up to three minutes for the agent to answer, then go out in English. |

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
