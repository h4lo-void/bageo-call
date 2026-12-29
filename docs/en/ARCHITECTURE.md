# How Bageo works

Bageo lets an AI answer and place calls on your real phone number. This page follows one call: the phone rings, the program on your computer, Gemini Live, and back to the phone. Read it before you change the program, or before you put something else in the phone's place.

Routes and fields are in the [API](API.md). How the prompt is built is in [Prompts](PROMPTS.md).

## The whole picture

There is no database, no message queue, and no cloud service of this project's own.

1. **A rooted Android phone**, with your SIM in it. It answers, dials and carries the audio. It does not decide.
2. **The Bageo program:** one Rust program on your computer. When to answer, how to talk to Gemini, the summary, contacts, to-dos, AI errands and notifications all live here.
3. **The console:** a web page built into the program, with nine languages built in.

```mermaid
flowchart LR
    subgraph phone["Rooted Android phone"]
        app["Bageo app"]
    end
    subgraph pc["Your computer"]
        agent["Bageo program"]
        data[("data/calls")]
        ui["Console"]
    end
    other(["Caller, or the person called"]) <-- "mobile network" --> app
    app <-- "WebSocket<br/>JSON + 16 kHz PCM" --> agent
    agent <-- "audio and tool calls" --> gemini[("Gemini Live<br/>gemini-4-live")]
    agent --> data
    ui <--> agent
    agent -- "notifications you set" --> notify["Notification services"]
```

## The pieces

| Piece | Where | Role |
|---|---|---|
| Phone app | [`android/`](../../android) | Answers or dials, takes the other person's audio, plays the AI's audio into the call, reports the SIM, and sends a text when told. Detail is in the [phone architecture](../../android/ARCHITECTURE.md). |
| Root module | `android/magisk/pixelcallai_uplink` | Installs the app as a privileged system app, sets the phone up at boot, and runs the switch between AI answering and a normal phone. |
| Bageo program | [`crates/agent`](../../crates/agent) | Calls, Gemini, recordings, summaries, the console and the API. |
| Console | `crates/agent/static/calls.html` | The layout. The words are in `static/i18n/`, not written into the HTML. |
| Bageo Status | [`desktop/`](../../desktop) | Optional. A desktop tray program that starts Bageo in the background and shows its state. |
| SMS forwarder | [`tools/sms_forward`](../../tools/sms_forward) | Optional. A separate script that forwards the phone's texts to Bageo. |

### Who does what in the program

| Module | In charge of |
|---|---|
| `lib.rs` | Start-up, the phones' WebSocket, the incoming-call state machine, and connecting Gemini while the phone is still ringing. |
| `gemini_live.rs` | One Live connection per call. The default model is `gemini-4-live`. Audio, interrupting, hang-up, sales detection, and waiting for the other side to answer on an errand. |
| `prompts.rs`, `prompt_book.rs`, `locale.rs` | Builds the prompt from the language and the answer style. The wording is read from the data pack, not written into the program. |
| `core_pack.rs`, `update_pack.rs`, `pack_update.rs` | The built-in `bageo-core.vpk`. `bageo-update.vpk` is downloaded only when you press *Check for data updates*. |
| `closing.rs` | On this computer, judges whether the other person is about to hang up. |
| `scenario.rs`, `stall_review.rs`, `scam_db.rs` | What the call is about, the second look before a stall, and the scam word list. |
| `appointments.rs`, `tasks.rs` | Appointments, to-dos, and the text or AI call-back after you accept. |
| `booking.rs`, `phone_calendar.rs`, `closures.rs`, `reminders.rs` | Rules for open times, reading and writing the phone calendar, time off, reminder texts. |
| `errands.rs`, `callback.rs` | AI errands, `ask_owner`, and sending the dial and the text to the right phone. |
| `contacts.rs` | The address book. A number matches however it is written. |
| `summary.rs` | The summary and the translation after a call. Gemini by default. It can be changed to an OpenAI-compatible service. |
| `notify.rs` | 32 notification services. |
| `mcp.rs` | `POST /mcp`, and `POST /calls/api/control/inbound`. |
| `calls.rs`, `calls_http.rs` | The call log and the console API. |
| `backup.rs` | Backup, restore, and `.bageo` encryption. |
| `settings_store.rs` | Environment variables plus settings saved from the console. An old 3.8 model name is changed to `gemini-4-live`. |
| `lan.rs`, `phone_wifi.rs`, `usb_bridge.rs` | Checks on the local network, Wi-Fi pairing, and `adb reverse` for USB. |
| `extras.rs` | Extra language packs. Region illustrations are built into `bageo-art.json.gz`. |
| `region_voices.rs`, `voice_preview.rs` | The voice menu and previews. See [Voices](#voices). |

## An incoming call

```mermaid
sequenceDiagram
    participant C as Caller
    participant P as Phone app
    participant A as Bageo
    participant G as Gemini Live
    C->>P: ringing
    P->>A: incoming (number, SIM)
    A->>P: answer_plan
    A->>G: open the connection, prepare the opening
    P->>A: answered, media connection open
    loop the conversation
        P->>A: the other person's audio
        A->>G: the other person's audio
        G->>A: AI audio and transcript
        A->>P: AI audio, background sound optional
    end
    A->>P: hangup
    A->>A: recording, summary, to-dos, notification
```

1. **Waiting.** Each phone keeps one control WebSocket. Over USB that is `adb reverse` to `8765`. Wi-Fi is in the [API](API.md#on-the-phone).
2. **Ringing.** The app reports the number and the SIM. A blacklist number can be hung up while it is still ringing, or answered so a refusal line that was made earlier can play. Neither connects to Gemini. Other calls get `answer_plan`, and the phone rings a little before it answers. With *Get the AI ready while the phone rings* on, the Live connection and the opening line are prepared first.
3. **Answered.** The media connection sends the other person's PCM. Some phones report the SIM only now. If that means the opening language has to change, the line that was prepared is dropped, and the right language is used.
4. **The conversation.** The other person's audio goes to `gemini-4-live`. The AI's audio, mixed with the background sound, goes back to the phone. Hang-up, the blacklist and the sales review are not left to the model. Once a call is confirmed as sales or a scam, and *Keep them talking* is on, the connection is replaced with one that carries the stall prompt. On a Taiwan or Korea SIM, a call from abroad waits up to 7.5 seconds for the carrier's recorded notice. On a Hong Kong SIM, a call that shows `+852` waits up to 13 seconds, or 1.5 seconds of quiet.
5. **Hang-up.** When the other person says goodbye, or the line is quiet after the AI said goodbye, it sends `hangup`. If the AI never speaks, the call ends at once, so the other person is not left in silence, and a notification tells you.
6. **After.** The recording is saved as the whole call, the other person only, and the AI only. The transcript goes to the summary. An appointment the other person asked for becomes a to-do (one booked during the call is listed there too). A sales or scam call does not produce one. Lines in another language are translated in the background.

## An outgoing call

AI errands and appointment call-backs use the same outgoing path. The same number is called only once at a time. The script used for the dial applies only to the call this phone reports for that job. It is not applied to a call that comes in afterwards.

1. **Starting.** An errand comes from `POST /calls/api/errands` (*Errands*). A call-back comes from Accept or Decline on a to-do, and only if you chose an AI call-back.
2. **The number.** An errand does not call an emergency number, a short code, a premium-rate number, or a number written after an international prefix. A number abroad uses `+`. A call-back calls only the other person, and only a domestic number.
3. **The phone and the SIM.** An errand picks a phone that is in AI-answering mode and has a SIM for that country. A phone that has never reported a SIM does not take errands. A call-back uses the phone and SIM that took the original call.
4. **Waiting for a person.** Until the other person answers and speaks, Gemini receives only silence. The AI does not greet a ringback tone. 70 seconds with nobody speaking counts as no answer. A voice menu waits up to another 90 seconds.
5. **The conversation.** A call-back says your reply once, then wraps up. An errand decides nothing on its own (`AI_MAY_DECIDE` in `errands/universal.rs` is off). It calls `ask_owner` or `check_proposal` to ask you, and accepts only the offer you say yes to. The question appears in the console only if you have the live view of this errand open (a read in the last 6 seconds). A chat that takes commands also receives it. On the phone app, a question notice the phone actually shows also counts, and tapping it opens that question. It waits, 40 seconds at most from then, only if one of those was reached. If none was, it counts as not asked, and the AI cannot pick an answer itself. Text you type (`say`) is translated into this call's language first, then handed to the AI as an instruction, and it puts it in its own words. If that fails, the words go out as you typed them. An errand is 10 minutes at most, and starts wrapping up at 9 minutes 30 seconds.
6. **The queue.** If the phone is busy, it waits up to another 10 minutes (`phone_busy`). If the same number already has a call ahead, it waits up to 25 minutes (`number_busy`). Errands that have not finished, including ones set for a time, are 50 at most.
7. **After.** The errand's transcript and the task you gave it go to the summary model. If the AI agreed to something before you answered a question, the result is changed to one that needs your decision.

## When the AI has tools

On an ordinary call, the model cannot go online in the middle. Only with open-time booking on (*Check phone calendar* in the standalone phone app, *AI books from this computer's calendar* with a computer) can it ask, through a tool, whether a time works. With nothing to look up, it should not say "let me look that up".

Only two kinds of call get a tool:

- **Appointments** (only when it is on; Stall Mode does not get it): `propose_appointment` notes the time the other person wants. Without a calendar check, nothing counts until you press Accept. With the phone calendar there are also `check_availability`, and `manage_booking` when the caller may change an earlier appointment; your setting decides whether it can book right away.
- **AI errands:** `ask_owner` asks you. 5 times a call at most.

When to hang up, which numbers are not answered, which numbers may be dialed, and which SIM to use, are all decided by the program, not by the model.

## Languages

Calls use only languages the voice model officially supports. The list is in the program (`OFFICIAL_LANGS` in `crates/packs/src/data.rs`, checked against the [Gemini Live official page](https://firebase.google.com/docs/ai-logic/live-api/limits-and-specs)). Chinese on that list is Mandarin only.

These four are handled as the program does now:

| Language | When it is used |
|---|---|
| Cantonese | Cantonese is preferred when you picked a Cantonese voice, or the region is *Hong Kong / Macau (Cantonese)* (the language is Traditional Chinese). A Hong Kong or Macau number, or that region by itself, does not switch the call to Cantonese. Otherwise Mandarin is used. If the caller speaks a full sentence in Cantonese, the AI follows. If you pick a voice in another language, that voice is followed. |
| Egyptian Arabic | An Arabic call in Egypt opens in Egyptian colloquial Arabic. |
| Javanese | Indonesia still opens in Indonesian. The AI follows only when the other person speaks a full sentence in Javanese. The voice menu tags it *Javanese*. |
| Swiss German | A Swiss-German area uses a Swiss German voice, and the opening is still standard German. If the other person speaks the dialect, it can follow. |

Taiwanese and Hakka: whatever is understood is answered in Mandarin. They are not used to open or to answer.

The opening language follows the number and *Languages for each SIM*. If the phone does not say which SIM took the call, a `+` number from another country still opens in that country's language, or in that country's own way of answering. A local number, a hidden number, or one that starts with `00` stays on your language setting. The first clear sentence in another language switches the call. The reply already being spoken stays in the original language; the next one switches.

## Voices

The voice menu lists only a few recommended for the place. Find others with the search box. Previews are in `voice_preview.rs`.

There is no pack download, and no route for one. Files downloaded into the folder before are cleared at start-up (`lib.rs` calls `remove_downloaded_packs`). Preview samples that came with the program are kept. The console card that asks whether to download other languages is still there. A record in old settings that turned that question off is kept. The old option for a whole voice pack is not kept.

If a preview is already there, it plays at once, with no connection to Gemini. If it is not, it is made with your key only when you press *Make a preview* (the query `make=true`, and `make=1` is accepted too), and then kept on this computer. Without `make`, it does not go online.

A refusal can use a line you write (`reject_text`, 200 characters at most), shared by every SIM, and used only for the blacklist and for refusing a hidden number. If it is empty, could not be made, or there is no key, the built-in line is used. When the AI cannot answer, the built-in line plays too. The call does not contact Gemini just to make that line. A voice name chosen before is kept.

## Where the data lives

By default, `data/calls/` in the working directory. If `CALLS_DATA_DIR` is set, that is used. In a container, if `/data/calls` is already there, that is used.

```text
data/calls/
  config/settings.json          settings saved from the console (keys are plain text)
  index.json                    the call list
  2026-11-14/<id>.flac          recordings (older ones are .wav)
  2026-11-14/<id>_notes.json    summary, transcript, translations
  contacts.json                 contacts
  tasks/                        to-dos
  errands.json                  AI errands, the latest 500 kept
  phone_sims.json               SIMs each phone has reported
  phone-pairing.key             the Wi-Fi pairing key
  sms/messages.json             texts
  backups/                      backups (.zip / .bageo)
  packs/                        bageo-update.vpk from Check for data updates, and extra language packs
```

All of it is JSON and audio files. A write goes to a temporary file first, then the file is renamed. However long a call is, the whole of it is recorded. Recording stops if free disk space is under 512 MiB plus what this call has already written, or after 12 hours. The call itself goes on.

### The built-in data pack

Prompts and call data are in the built-in `bageo-core.vpk` (built at compile time from `data/prompts/`, `data/words/` and the call data). The format comes from another project, [cretula](https://github.com/cretula/cretula). Its license is separate from Bageo's.

*Check for data updates* downloads `bageo-update.vpk`: region data, call wording in other languages, the scam word list, and prompts that have changed. A locked prompt is not overwritten. Word lists and the simplified/traditional conversion tables are not in this pack. Each part is judged on its own: a part newer than the one in use is applied, and a part that is older or the same is skipped, so Bageo keeps the copy it has (built-in or downloaded before). The download is up to date only when no part is newer. The call already in progress keeps the copy it started with.

*Restore the built-in version* deletes the downloaded update and goes back to the built-in copy.

Region illustrations are built in (`bageo-art.json.gz`): a country with its own illustration shows that one, any other country shows its region's. The console's nine languages are built in. Other languages are `lang-<code>.json.gz`, downloaded when they are used.

## Design choices

- **Speech to speech.** The same model listens and speaks. It is not speech-to-text, a language model, and text-to-speech chained together.
- **Your SIM, your phone.** No SIP, and no cloud phone line. The phone protocol is in the [API](API.md#on-the-phone).
- **A risky path stays cautious.** Words that count as a scam no matter who says them still stall the call if the second look cannot answer. A phone whose SIM is unknown does not take errands. An appointment waits for you by default; it is booked on the call only if you set it to.

## Older paths still in the code

`/v1/turn` and `/v1/transfer` are still in the program. That was an older menu-style system, not the path that answers calls now. New integrations should not use them.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
