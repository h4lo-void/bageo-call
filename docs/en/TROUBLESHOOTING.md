# Troubleshooting

Start with *Is everything ready?* on the *System* page. It says which piece is missing. The card at the top of the phone app says whether it is connected, and whether it is a normal phone or the AI is answering.

To see what Bageo is doing: on Windows, `start.cmd -Console`. On Linux, `./start.sh --console`, or `journalctl --user -u bageo -f` when it runs as a background service. The Windows and macOS installers do not open that window in ordinary use. The icon is **Bageo Status**. For more, set `RUST_LOG=agent=debug` in `.env` and start again. To see what was said on a call, also set `LOG_CALL_TEXT=1`, and turn it off when you are done looking. *System → About* has the version. Finer detail is under *Technical details (for troubleshooting)*.

## Bageo will not start

| What you see | How to fix it |
|---|---|
| `cannot listen on 0.0.0.0:8787` or `127.0.0.1:8787` | That port is already taken. Close the other Bageo, or set `AGENT_PORT=8790` in `.env`. |
| The program cannot be found | You started from source without [Rust](https://rustup.rs) installed. Install it and run again, or install from [Releases](https://github.com/h4lo-void/bageo-call/releases) instead. |
| Linux background service | Logs: `journalctl --user -u bageo`. Remove it with `./start.sh --remove-service`. |
| Windows: script execution is disabled | Open the Bageo shortcut, or run `start.cmd`. Do not run `start.ps1` directly. |
| macOS: the developer cannot be verified | Release files are not notarised by Apple. In Finder, right-click Bageo and choose Open. |
| The console asks for a password | Enter the password you set. If you have not set one yet, set it first on the computer that runs Bageo. |

## The phone does not show up

If you use Wi-Fi rather than USB, see [Phone setup → Wi-Fi](PHONE.md#wi-fi).

| What you see | How to fix it |
|---|---|
| adb cannot be found | Click the Bageo Status icon and press *Download*, or install Android platform-tools yourself. |
| `no permissions` in `adb devices` | Linux. Add a udev rule, join the `plugdev` group, then log in again. Debian/Ubuntu: `sudo apt install android-sdk-platform-tools-common`, then `sudo usermod -aG plugdev $USER`. Fedora/Arch: install `android-udev`, or add a udev rule, and join `plugdev` or `adbusers`. |
| No phone is listed | Try a cable that carries data, and turn on USB debugging. On Windows, install the phone's USB driver if it needs one. |
| `unauthorized`, or *Waiting for permission: unlock the phone and accept the “Allow USB debugging?” prompt.* | Unlock the phone and tap Allow on "Allow USB debugging?". If the prompt does not appear: Developer options → Revoke USB debugging authorisations, then plug the cable in again. |
| *The Bageo app is not installed on this phone.* | The root module is not installed, or the phone has not been restarted. See [Phone setup](PHONE.md). |
| Plugged in, but not connected to Bageo | Open the Bageo app, check that the setup steps are done, then tap *Advanced → Test connection*. |
| It connects, drops, and repeats | Two copies of `adb` on the computer are restarting each other. In `.env`, set `ADB_BIN` to the full path of one of them, and close the other tool. |

## The call is not answered, or the sound is wrong

| What happens | How to fix it |
|---|---|
| The phone keeps ringing and nobody answers | It is a normal phone now, or the phone is not connected to Bageo. Under *System → Phones*, switch it back so the AI answers. |
| It answers, you hear the refusal line, then it hangs up | When the AI cannot start, the built-in line plays, not the line you wrote. The cause is no key, an invalid key, the allowance used up, no network, or *AI answers calls* being off. Check the allowance in Google AI Studio, or replace the key with a valid one, and turn *AI answers calls* on. |
| *Live model* still shows the old 3.8 name | You do not need to change it. `gemini-3.8-live` and `gemini-3.8-live-extended-thinking` are no longer offered. A saved name is changed to `gemini-4-live` automatically. |
| The other person hears nothing, but the transcript has the AI's lines | This phone cannot play sound into the call. See [Which phones work](PHONE.md#which-phones-work). |
| The transcript has none of the other person's lines | The same cause: the phone is not handing the call audio over. See the row above. |
| The AI talks to itself | Under *Settings → Advanced → How it answers*, turn off *Let the caller interrupt*. |
| The first line is slow | Under *Settings → Advanced → How it answers*, turn on *Get the AI ready while the phone rings*, and keep *Ring before answering* at 3 seconds or more. |
| It answers in the wrong language | Check *Language* and *Languages for each SIM*. How to choose Cantonese is in the [feature overview](FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation). Do not write "always answer in Chinese" in the prompt. |
| Someone else calls during a call, and they say you are busy | Only one call is answered at a time. The second is refused. The notification is *Came in during another call, turned away as busy*. |

If the other person switches to another supported language mid-call, the AI following them is on purpose. If you do not want that, turn off *Reply in the caller's language*.

When the line goes quiet, Bageo follows fixed times (nothing to set):

| Situation | What happens |
|---|---|
| The other person never speaks | It wraps up and hangs up after about 25 seconds. |
| The call goes quiet part way through | After 15 seconds it asks if they are still there, twice at most. Another 25 seconds of quiet ends the call. |
| The other person said "wait a moment" | It asks only after 45 seconds, and ends only after 90. |
| The answer is a voice menu | The AI does not respond. If the menu stops and the line is quiet for 4 seconds, it hangs up. At the latest, 20 seconds after the menu is recognised. |

## Previews and the blocked-call announcement

How to pick a voice, and how to preview it, is in the [feature overview](FEATURES.md#voices).

| What happens | How to fix it |
|---|---|
| *Preview* makes no sound | If one is ready, it plays at once, with no network. If it is not, press *Make a preview*. That uses your Gemini key once. Fill in the key and press *Save changes* first. If it cannot be made, check the key and try again. Once made, it is kept. |
| Your own refusal line is not played | That line is used only for the blacklist and for refusing a hidden number. If it is empty, could not be made, or there is no key, the built-in line is used. When the AI cannot answer, the built-in line plays too. If it was not made, press *Try again*. |
| You want to change the line played on a refusal | Type one line under *What the announcement says*, 200 characters at most. Leave it empty and the built-in line is used, shared by every SIM. |
| The voice you want is not in the menu | The menu lists only a few recommended for the place. Use the search box for other voices. There is no pack to download. |

## Sales and scam calls

With *Keep them talking* on, a sales or scam call is stalled. If the wrong person was stalled: press *It was not* on that call, or save them as a contact. Contacts, the whitelist, and numbers marked *It was not* are not stalled.

Before the `*`, apart from a leading 0, there must be at least 3 digits, for example `0800*`. A shorter one does not block.

## Appointments and texts

| What you see | How to fix it |
|---|---|
| The text did not go out: the phone is not connected | Wait until the phone connects, then press *Send the text again*. |
| The phone app is too old | Update the module on that phone. See [Phone setup](PHONE.md). |
| The phone has no signal, is in airplane mode, or the carrier did not accept it | Sort that out on the phone, then press *Send the text again*. |
| A landline, a toll-free number or a hidden number has no *Text* | Those numbers cannot receive a text. You can have the AI call back instead, or choose not to tell them. See [Summary & calendar](SETTINGS.md#summary--calendar). |
| The console says to open or update Bageo on the phone | Open Bageo on the phone and check it is connected to the computer; update an old version. Until then the AI only takes a note and waits for you. |
| It asks you to allow calendar access | With a computer: in Bageo on the phone, *Advanced → App permissions → Calendar → Allow*. Standalone: press *Allow*. |
| *Read only* | Allow writing to the calendar on the phone (with a computer: *Advanced → App permissions → Calendar → Allow* in Bageo); in the standalone phone app you can also pick a writable one under *Add bookings to*. Until then every time waits for your yes. |
| *No calendar to check. Show one in your calendar app* | Show a calendar in the phone's calendar app. |
| *This time is taken. Press again to book anyway.* | Press again if you want it anyway. |
| You have appointments after upgrading and want to go back to 2.7.6 or older | Restore the backup you made before upgrading; do not just install the older app. If you switch back and then change a to-do, the new data on appointments is lost. |

If texts wait for unlock because Bageo could not find where the phone receives them: there is no place to attach, so they are not forwarded while locked. They go out from the inbox after unlock.

## AI errands

| What the console shows | How to fix it |
|---|---|
| *No phone has a SIM that can call this country's numbers.* | Write a number abroad as `+` plus the country code, or pick the number to dial from. A number with no `+` is treated as a home number. |
| *Place an international call?* | This SIM and the number are not in the same country. Continue only if you mean to call. Cancel and it does not call. |
| *The AI can't call this number (emergency, special or premium-rate number).* | Emergency numbers, short codes and premium-rate numbers are not dialed. Call it yourself. |
| *No AI phone is available right now (none connected, or all in normal phone mode).* | The phone is not connected, or they are all normal phones. Under *System → Phones*, switch one back so the AI answers. |
| The question the AI asked does not appear on the screen | You see it while that errand is open, or, on the phone app, by tapping the question notice. It waits 40 seconds from when it reached you. If it was not answered, the result is *Your decision needed*, with the options. |

## Notifications

| What happens | How to fix it |
|---|---|
| *Send test* shows an error | That text is the notification service's reply. Check the token, chat ID or URL against [Notifications](NOTIFICATIONS.md). |
| The test works, but nothing arrives after a call | Turn on *Send notifications*, and check that the channel has not been turned off. |
| There is no summary, only the first few lines the other person said | There is no summary service. Set a Gemini key (that is the default), or under *Summary & calendar* use another service. |
| A link in a notification does not open | See [Using the console from other devices](SETTINGS.md#using-the-console-from-other-devices). |

## Common questions

**`bageo.local` will not open?** The device has to be on the same Wi-Fi as Bageo. Opening it from another device needs a console password set first. On Windows, allow the firewall on private networks. If port 80 is taken, open `http://bageo.local:8787/` instead. *System → About* shows the addresses that work now. Some older phones cannot open `.local`. Use the IP address shown there.

**Can an iPhone, or an Android phone that is not rooted, be used?** No.

**Can a phone that is not in the guide be used?** Other rooted Android phones can be tried. We have not tested every one. After you install, call it from another phone, talk to the AI for a stretch, and look at the result in the console and the app. See [Which phones work](PHONE.md#which-phones-work).

**Can I still use this phone myself?** You can switch it to a [normal phone](PHONE.md#normal-phone-mode) for a while, then switch it back. If you want the SIM to stay in your main phone, see the [README FAQ](../../README.md#faq).

**What does it cost?** For the program itself, see the [license in the README](../../README.md#license). Calls use your Gemini key. The allowance and the bill are set by Google. See [Getting started](GETTING_STARTED.md#1-what-you-need). On top of that, the phone line and the electricity.

**Can it run without Google, fully offline?** No. Calls go through Gemini Live. See the [roadmap](ROADMAP.md).

**Can it place calls or send texts?** Yes. An AI errand handles something for you. After you decide an appointment, a text or an AI call-back can tell the other person. Texts you receive can be answered on the *SMS* page.

**Where are the recordings?** In the calls folder on this computer. They are deleted automatically after *Days to keep records*. See the [settings reference](SETTINGS.md).

**Will the other person know this is an AI?** *AI assistant* says so in the first line, and admits it if asked. *As me* speaks as you. See [Privacy, security and the law](PRIVACY_AND_LEGAL.md).

## Reporting a problem

Open an issue, and include: the system, the phone model and Android version, the Bageo version (the bottom of the *System* page), what you did, what you expected, and the relevant lines from the terminal. Take out phone numbers and keys first. Do not paste `settings.json`.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
