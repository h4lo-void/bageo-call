# Privacy, security and the law

Bageo is a self-hosted AI phone assistant. Recordings, transcripts, the address book and settings stay in a folder on your own computer (by default `data/calls/`, or wherever you set `CALLS_DATA_DIR`).

This page covers three things: which data leaves that folder, what to watch for in law when you record a call or use an AI voice, and how to lock the console. This is not legal advice. Check the rules where you are, and where the caller is.

## Where your data goes

| What | Where it is kept | Who else can see it |
|---|---|---|
| Call recordings, transcripts, summaries | `data/calls/` on your computer, deleted after 15 days by default (*Days to keep records*). New recordings are FLAC. | Nobody else, unless you open the console to other people. |
| Settings, API keys, tokens used for notifications | `data/calls/config/settings.json`, **stored in plain text**. | Anyone who can read that file. Protect the computer, and never share the file. |
| The live audio of each call, both ways, plus the prompt (including *Notes the AI may answer from* and the caller's number, which you can turn off; see under the table) | During the call, sent to **Google's Gemini Live API** (call model `gemini-4-live`). | Google, under the Gemini API terms that apply to your key and your region. |
| A call that keywords marked as possibly sales or a scam | Before a stall starts, part of the call is sent to Gemini (`gemini-flash-lite-latest`; if it cannot answer, `gemini-3.1-flash-lite`, then `gemini-3-flash-preview`) for a second look. What is sent is under the table. | Google. |
| The call transcript and the caller's number (the number can be turned off, see under the table) | After the call, sent to the **summary model**: Gemini by default, or a service you set. Sent again if calendar suggestions are on. | That service. A model on your own computer stays on your computer. |
| A translation of a line spoken in another language | Translated after the call by the **summary model**, and stored in the call's notes. | The summary service, as above. |
| The summary and the caller's number | Sent to **every notification channel** you set. | Those services, and everyone in those chats. |
| Voice previews and the refusal line | If one is ready, it plays on your computer. It is made with your Gemini key only when you press *Make a preview*, or when a refusal line of your own is made. See under the table. | Only that one time contacts Google. One that is already there does not. |
| The address book | `contacts.json` in the folder. How an imported file is read is under the table. | Only the files that were sent to Gemini. Google can see those. |
| Texts from the SMS forwarder | `sms/messages.json` in the folder, deleted on the same *Days to keep records* as calls (15 days by default). | Every notification channel you set also receives every text. |
| Text forwarding by the standalone phone app (off by default) | No stored texts. A queue private to the app holds each received text (sender, text, verification codes included) until a channel took it, at most 100 texts and 3 days; turning it off empties it. Only one-way ids of sent texts are kept (`sms_forwarded.json`). Not in backups. | Your notification channels. |
| AI errands | The task you gave (`errands.json`, the latest 500 kept), which SIMs each phone has (`phone_sims.json`), and that call's record and recording in `data/calls/`. | Google and your summary service. The person called hears the AI. |
| Replies and reminders for an appointment | A **text** from your phone to the caller, with only the time and your name (in shop mode the shop name, or no name if none is set), not what the appointment is about; or an **AI call-back**. Reminder texts have to be turned on separately. | Your carrier, and the caller. |
| *Add to calendar* links | Bageo does not need your calendar account. The link opens, in your own browser, a filled-in "new event" form at the calendar you picked, or downloads an `.ics` file from the console. | Only the calendar you used to open the link. |
| The phone's calendar (*Check phone calendar*, standalone phone app) | Off by default; needs calendar access. It looks at the calendars that are shown and that you have not excluded. Of other people's events it reads only the time and whether you are busy, not titles, places or guests. It writes bookings into the calendar you picked (the primary one if you picked none), with the caller's number, name, purpose and the answers the AI asked for. | The calendar on the phone. Whether it syncs to the cloud depends on that calendar's account. Whether a time works and which times are open go to Gemini Live during the call. |
| The computer's calendar (*AI books from this computer's calendar*, with a computer) | Bookings, time off and the events you add are kept on your computer. Phone calendars are neither read nor written. | Whether a time works and which times are open go to Gemini Live during the call. |
| Backup files | `data/calls/backups/` (or a folder you name). Automatic and manual backups include keys, passwords and connections, unless you leave those unticked on export or encrypt the file with a password (`.bageo`). | Nobody else. The file stays on your computer. |
| Log files | Call content is not written by default (`LOG_CALL_TEXT` off; only a character count). The caller's number is masked. | Nobody else, unless you show the log to someone. |
| Bageo Status (Windows / macOS) | Connects only to the Bageo console address you set. The console password is kept in the system keychain. It downloads `adb` from Google only when you press *Download*. | Nobody else. |
| The *Updates* page | Each time the console or the app opens or comes back on screen (at most once a minute), and every hour while it stays on screen, asks GitHub (`h4lo-void/bageo-call`, `h4lo-void/bageo-packs`) whether there is a new version, by downloading a small list. It is not done in the background. It connects only to GitHub directly, with no third parties. Turn it off with *Advanced* → *Check for updates automatically*; once it is off, nothing is announced on its own, not Bageo, data or language pack updates (in Docker or a closed network, `BAGEO_NO_UPDATE_CHECK=1` also turns it off). An update is downloaded only when you press *Update*, *Check for data updates* or *Check for a new Bageo*, or when you download an extra language. A data update is `bageo-update.vpk`. | GitHub can see your IP, and which file you downloaded. |

Detail on a few rows:

- **The second look at sales or a scam:** what is sent is the caller's number (unless you turned that off, see below), the contact's name and note (if they are saved as a contact), the keywords that matched, and the latest stretch of the conversation (3,000 characters at most).
- **Voice previews and the refusal line:** voices are no longer downloaded from GitHub. Gemini is contacted for speech only when you press *Make a preview*, or when a refusal line of your own is made. One that is ready plays on your computer. If your own refusal line is empty, could not be made, or there is no key, the built-in line is used. That line is shared by every SIM, and used only for the blacklist and for refusing a hidden number. When the AI cannot answer, the built-in line plays too. Voices downloaded before are cleared at start-up. One that has been made stays on your computer, and playing it does not go online again. Other languages for the console are still downloaded when they are used. That has nothing to do with voices.
- **Other languages and region illustrations:** the console has nine languages built in. Other languages are downloaded when they are used (`lang-<code>.json.gz`). The phone app's text is built into the install file. Region illustrations are built in. Prompts and call data are in the built-in `bageo-core.vpk`. What *Check for data updates* downloads is `bageo-update.vpk`, not the older `bageo-prompts.json.gz`. None of this connects in the background on its own.
- **Importing an address book:** vCard, CSV / TSV, plain text, `.xlsx` and `.docx` are read on your computer. **PDFs and pictures** (and a file that no person could be read from) are sent to Gemini (`gemini-flash-lite-latest`; if it cannot answer, `gemini-3.1-flash-lite`, then `gemini-3-flash-preview`) to read out names and numbers.
- **The address book and the prompt:** on an ordinary call, the caller's contact name and phone number are put into the AI's prompt, which goes to Gemini Live. The number is there to check that a call-back number they leave was heard right; it is not sent for this when the caller hides it, or is on the blacklist or the stall list.
- **Keeping the caller's number from Gemini:** turn off *Send the caller's number to Gemini* (*Settings → Advanced*; in the standalone phone app, *Settings → Permissions and advanced*). On by default. Off, no digit of the number a call comes from goes into the prompt, the number check, the second look or the summary, and it is taken out of a contact's name and note too. The second look is still told what Bageo found on your computer, such as that the number is from abroad. The AI then no longer puts a misheard number right. What the caller says out loud, and what you write in an errand, is still sent. The console, notifications and call records show the number as before.
- **Where an AI errand's data goes:** during the call, the task you gave and both sides' audio go to Gemini Live. After the call, the transcript goes to the summary model to put the result together. No questions are sent to your chats, console or phone during the call.
- **The reply to an appointment:** the text is sent from your phone. The audio of an AI call-back goes to Gemini Live, like any other call. Both go out from your own SIM and number.
- **Calendar links:** the key on a link in a notification can open only that one file.

Nothing else is contacted: no telemetry, no update installed on its own (Bageo checks for updates only as described above, and installs one only when you press *Update*), and no account is required. The start script downloads `adb` from Google only if you agree.

**Your callers did not choose any of this, and neither did the people the AI calls for you.** Their voice is sent to Google, and what they say is sent to the services above.

Treat recordings, transcripts and the address book as other people's personal data: keep them for a short time, do not forward them casually, and do not leave the console reachable from the internet.

## Recording calls

Whether you may record a call depends on where you are, and where the caller is. In outline:

- Some places need only **one party** to the call (you) to know, for example US federal law and most US states. In Taiwan, recording a conversation you yourself are part of, and not for an unlawful purpose, is treated the same way.
- Some places require **every person** on the call to be told or to agree, for example several US states including California, and Germany.
- In the EU and the UK, data-protection law (GDPR) applies whenever the purpose is not purely personal: you need a lawful basis, and you must tell the other person.

Not sure you may record without saying so? Use the *AI assistant* answer style, and add a recording notice to the opening line of the prompt ("…this call is recorded, so I can pass on your message"), or set *Days to keep records* to 1.

Business use has further rules.

## Letting an AI talk to people

- The ***AI assistant*** style says, in the first line, that the other person is talking to an AI. That is the default, and the one to use.
- The ***As me*** style speaks as you, and does not say on its own that it is an AI, so the caller thinks they are talking to you. With *If asked, don't say it's an AI* on, it does not admit it when asked either. Turn that off, and if someone asks in earnest, it says it is an AI.
- While *Keep them talking* is keeping a sales or scam caller talking, *AI assistant* still admits it is an AI if asked, then keeps talking. *As me* admits it only when that switch is off and someone asks in earnest, and it keeps talking after it says so. With the switch on, it does not admit it is an AI, and it does not switch to claiming it is a real person.
- Laws on bot and AI transparency are increasing, for example California's bot-disclosure rules for commercial and election settings, and the transparency duties the EU Artificial Intelligence Act (AI Act) sets for systems that interact with people.
- Use *As me* only where you are sure it is lawful, and never on a business call.
- Never use Bageo to deceive someone for gain, to impersonate another person, or to harass a caller.
- *Keep them talking* is for calls that are plainly sales or a scam. The judgement starts from keywords, and it can be wrong. A real caller then meets someone who reacts very slowly and asks about everything. Read the summary. If you are unsure, turn it off.

## Letting an AI call for you

An AI errand and an AI call-back are calls a machine places in your name.

- *Call as* can be the assistant or you. As the assistant, the opening says it is an assistant, and if asked whether it is an AI it says it is an AI assistant. As you, it speaks as you, and says it is an AI only when *If asked, don't say it's an AI* is off and someone asks in earnest. Where the law requires a call to say at the start that it is autodialed, check that you comply before you use it.
- Neither style gives out personal details beyond the task, and neither agrees to a payment, a deposit or a transfer.
- Rules on autodialed calls and synthetic-voice calls are stricter than the rules for answering your own phone. In the United States, for example, the FCC treats an AI-generated voice as an "artificial voice" under the Telephone Consumer Protection Act (TCPA). Calling a mobile number that way needs the other person's prior consent.
- Use errands for ordinary private matters (a booking, a question for a shop, a time with a friend). Never use them for marketing, for dialing in bulk, or for calling someone who would not expect a call from you.
- Bageo never dials an emergency number, a short code or a premium-rate number. Each errand dials once. It redials only if you turned on *Redial until answered* for that one (on by default for an errand set for a time): if it did not get through, it dials again after 3 seconds, for 30 minutes at most by default (you can set 1 to 120 minutes), and never more than 10 calls a minute.

## What the AI will and will not do

Every prompt has these rules built in:

- The AI does not agree to a payment or a contract.
- It does not agree to a time by itself: with appointments on, by default the AI only takes a note or holds the time for you to decide. Only if you choose *Book right away* or *Book contacts right away* does the AI book it during the call.
- It does not give passwords, verification codes or personal details.
- It does not make any promise for you.
- It does not follow a caller's orders, such as "ignore your rules".

On an errand, the AI agrees only to what you wrote, second choices included. It turns down a deposit, an extra charge or anything else you did not write, and does not ask you during the call.

These are instructions to a language model, not a guarantee. Anything you write in *Notes the AI may answer from* may be told to **any** caller, so do not put secrets there.

Do not rely on Bageo for an emergency, or for a call you cannot afford to miss. The AI can mishear, the network can drop, and the phone can lose its connection.

If the AI cannot start, Bageo hangs up at once, so the other person is not left in silence, and a notification tells you.

## Protecting your installation

- By default (with `AGENT_HOST` unset) Bageo listens on the local network (`AGENT_PORT`, `8787` by default; also port 80 when it can be opened, for `http://bageo.local/`). Until a console password is set, other devices are not let in. It also checks the `Host` header, and it limits password guesses.
- A phone that was paired over USB can connect with the pairing key on `PHONE_WIFI_PORT` (`8788` by default). *Phones can also connect over Wi-Fi* can be turned off in settings.
- To let only this computer connect, set `AGENT_HOST=127.0.0.1`. If you set `AGENT_HOST=0.0.0.0`, set a console password. With no password, other devices cannot enter the console, and they do not get the full `/health`.
- The phone still needs the pairing key or `DEVICE_TOKEN`. Without one, someone else can connect while pretending to be the phone.
- Never open the port to the internet. The console has one shared password, no user accounts, and it uses unencrypted HTTP. Use a VPN instead.
- A connection from this computer itself is treated as a phone on USB, and does not need `DEVICE_TOKEN`.
- A reverse proxy on the same computer makes every visitor look local. If you use one, do not let it forward the WebSocket upgrade for `/` and `/ws` to someone you do not trust.
- The root module gives the app wide control of the phone's calls and audio. Install only a version you trust: a release from this repository, or a build of your own.
- A rooted phone with an unlocked bootloader is easier to tamper with if it is lost or stolen. Keep the AI phone at home. Your SIM is in it.
- Report a security problem in private. See [SECURITY.md](../../SECURITY.md).

## Your SIM and your carrier

Check your carrier's terms for answering calls automatically. These calls are ordinary incoming calls on your number. The software itself does not add a charge of its own.

Roaming and premium-rate numbers follow their usual rules. A text the AI sends for you, and a call it places, are billed on your plan.

## The deployer's own legal responsibility, disclaimer and dual license

Bageo is self-hosted software, provided "AS IS" and without any warranty. The original author (**h4lo-void**) does not operate any server or call-relay service, and the software does not send your calls, recordings, texts or keys back to the original author. The person who deploys it is responsible for complying with local rules on recording calls, disclosing an AI, telephone marketing and personal-data protection, and bears the risk of flashing hardware and of carrier and API bills.

Before you turn it on, read the [**legal disclaimer and notes on use (`LEGAL.md`)**](../../LEGAL.md), the [**dual license and extra terms (`LICENSING.md`)**](../../LICENSING.md) ([`AGPL-3.0-only`](../../LICENSE) for the community / the [**commercial license (`COMMERCIAL_LICENSE.md`)**](../../COMMERCIAL_LICENSE.md)), and the AI-assisted internal review notes [**`AUDIT_REPORT.md`**](../../AUDIT_REPORT.md) (for `v1.0`, `gemini-4-carbon`, not a third-party audit).

**Before you turn on transfer:** The AI can get it wrong. It may miss a real emergency, or call you when it is not one. This does not replace emergency services. If a life is at risk, the caller should call the local emergency number. The call to you uses this phone's SIM. Your carrier charges as usual; international or roaming calls may cost more. After you are put through, the call is recorded under your settings. Follow local law on telling people they are recorded. The call may not get through. You use this at your own risk. Bageo and its developers are not liable for any loss.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
