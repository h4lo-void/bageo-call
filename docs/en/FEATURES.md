# Feature overview

What Bageo can do now. To install it first, go back to the [README](../../README.md).

## Answering calls

- **It rings a little, then answers.** *Ring before answering* under *Settings → How it answers* is 3 seconds by default. 0 answers at once. The longest is 8 seconds. *Get the AI ready while the phone rings* is under *Settings → Advanced → How it answers*. Leave it on.
- **Two answer styles.** *Answer style* under *Settings → Basics*: *AI assistant* says it is your AI assistant. *As me* speaks as you, and does not agree to anything for you.
- **The caller can cut in.** *Let the caller interrupt* is under *Settings → Advanced → How it answers*. Some phones cannot do this. Bageo decides that itself.
- **It does not hang up lightly.** It hangs up when the caller says goodbye. A normal call wraps up politely at *Longest normal call*. The default is 5 minutes. You can set 3 to 30.
- **Live model.** Under *Settings → Advanced → How it answers*. The default is `gemini-4-live`. You rarely need to change it. An old name is changed over automatically. See [Troubleshooting](TROUBLESHOOTING.md).
- **It says only what you wrote down.** *Notes the AI may answer from* and *Status note*, under *Settings → About you*. Anything not written there, the AI must not make up.
- **Background sound.** Under *How it answers* you can put a sound behind the AI's voice. There are 12, at three volumes: *Home*, *Office*, *Street*, *Hospital*, *Ambulance passing*, *Typhoon*, *Thunderstorm*, *Construction site*, *Metro / subway*, *Night market*, *Firecrackers / festival* and *Driving*. You can also *Upload a sound*.
- **Blacklist and hidden numbers.** The blacklist is managed under *Contacts*. A call can be hung up while it is still ringing, or the blocked-call announcement can play and then the call hangs up. Either way it is not handed to the AI. Your own line plays only after it has been made. If you wrote nothing, it could not be made, or there is no key, the built-in line plays. A `*` at the end blocks numbers with the same start, for example `0800*` (the leading 0 does not count; at least 3 digits). With *Answer hidden numbers* off, the same line plays and the call hangs up.
- **Shop mode.** Standalone phone app only, under *Settings → How it talks*; off by default. The AI answers like shop staff and treats callers as customers; you can give a shop name. The same card has *Opening line*: leave it blank for the default, and press *Preview* to hear it. Answered calls, texts and call-backs never give your name (texts use the shop name, or no name if none is set). AI errands still give your name. Scam protection and stalling of sales calls are off while it is on, including with your own prompt; numbers on the *Stall list* are still kept talking. With your own prompt, a blank opening still uses the shop's default; texts and call-backs still use the shop name.

## Voices

- The voice menu lists only a few recommended for the place. Find others with the search box. There is no pack to download. Anything downloaded before is cleared at start-up. *Other languages* in the console can still be downloaded. That has nothing to do with voices.
- If a preview is already there, *Preview* plays it at once, with no network.
- If it is not there yet, *Make a preview* makes it once with your Gemini key, and keeps it. Until you press that, it does not contact Gemini.
- *What the announcement says* is a line you type, 200 characters at most. Leave it empty and the built-in line is used. The line is shared by every SIM. It is used only for the blacklist and for refusing a hidden number.
- If your own line cannot be made, or there is no key, the built-in line is still used. When the AI cannot answer, the built-in line plays too, not the line you wrote.
- Which voice plays for a refusal is *Announcement voice*. After you choose it, press *Save changes*.
- To hear the refusal line first, press *Preview the announcement*. If one is ready, it plays at once. If not, press *Make a preview*. If it was not made, press *Try again*.

## Nine languages, two SIMs, transcripts with a translation

The phone app has 72 languages built in. The console has 9 built in (English, 繁體中文, 简体中文, 日本語, 한국어, Español, Français, Deutsch, Português), and you can switch them in the page header. Another 63 can be downloaded under *Other languages* in *Settings → Updates*. After a download, the console or a notification can use that language too. Notifications and summaries you receive use *Language of notifications and summaries*. That does not change the language the AI speaks to the caller.

Calls use only languages the voice model officially supports.

- **Cantonese.** If you picked a voice tagged *Cantonese*, or set the region to *Hong Kong / Macau (Cantonese)* (*Region* under *Settings → Basics*, or *Languages for each SIM* under *Settings → Advanced → Basics*), answering and errands prefer Cantonese. If you pick a voice in another language, that voice's language is used. Setting the region to Hong Kong or Macau alone, or a call from a Hong Kong or Macau number, still uses Mandarin. If the caller speaks Cantonese, the AI follows. Cantonese voices in the menu are tagged *Cantonese*.
- **Egyptian Arabic.** An Arabic call in Egypt opens in Egyptian colloquial Arabic. The voice is tagged *Egyptian Arabic*.
- **Javanese.** Indonesia still opens in Indonesian. If the caller speaks Javanese, the AI follows. The voice is tagged *Javanese*.
- **Swiss German.** A Swiss-German area opens in standard German. If the caller speaks Swiss German, the AI follows. The voice is tagged *Swiss German*.
- Languages with no official support, such as Taiwanese and Hakka, are not used to open or to answer. If the caller speaks one, the AI answers in the main language of that place.

*Languages for each SIM* is under *Settings → Advanced → Basics*. A call to that SIM starts in the main language. A number from abroad is judged by its country code, and uses a second language when the place matches one. If the phone does not say which SIM took the call, a `+` number from another country still opens in that country's language, or in that country's own way of answering. A local number, a hidden number, or one that starts with `00` stays on your language setting.

*Reply in the caller's language* is on by default. The first clear sentence in another language switches it. The reply already being spoken stays in the original language; the next one switches. After that, it takes two sentences in a row. One "hello" does not switch.

The transcript keeps the original words. To see a translation, press *Translate* at the top right of the conversation. Each line then has a rendering in your notification language underneath. If you do not press it, nothing is translated.

## Blocking sales and scam calls, plus Stall Mode

*Keep them talking* under *Settings → Sales & scam calls* is on by default. The AI sounds interested and keeps asking for details. It gives no information and agrees to nothing. Turn it off, and the AI declines politely and hangs up.

*Longest such call* is 30 minutes by default. You can set 3 to 360 (6 hours). A longer call uses more of your allowance. The same section has *Check every call for sales and scams*: with it on, a new pitch that has none of the usual words is checked too, and that uses a little more of the allowance.

Contacts, the whitelist, and numbers you mark *It was not* on the call page are not stalled. Someone on the stall list is stalled as soon as the call is answered, without waiting for a keyword. People on the blacklist and the stall list are not put through to you.

An ordinary bank check, a clinic, a courier or family should not be stalled. If the judgement is wrong, press *It was not* on that call.

How it talks while stalling is in [Writing prompts](PROMPTS.md#sales-and-scam-calls-stall-mode).

## AI errands: it calls for you

Open *Errands*. Fill in *Who to call* and *What to take care of*, choose *Call as*, and press *Start the call*.

- **Live captions.** During the call you can see what both sides are saying. You can also type a line for the AI at any time. What you type is translated into this call's language first. If that fails, it is said as you typed it.
- **After the call.** The result can show *Original words*, *What the AI said*, *They asked, unanswered*, and *Next*. An older record is still there. Extra fields from the old way are not shown.
- **You decide, not the AI.** It asks, passes things on and collects offers. When the other side names a price or an offer, it asks you, or says it will pass it on. It accepts an offer only after you say yes to that one during the call. If you write "you can decide", the card tells you it will still ask first. A price limit you write is never told to the other side.
- **It asks you during the call.** If the other person brings up something you did not cover, a question appears, and it waits 40 seconds at most. You can tap an option or type. Words you type are translated into this call's language first. A choice you tap is not. If that fails, the words go out as you typed them. On the phone app, a notice the phone actually shows also counts, for 40 seconds from then, and tapping it opens that question. If you are not looking, the phone did not show it, or the time runs out with no answer, the AI does not pick an answer itself. It notes the options they offered, says it will check with you, and wraps up.
- **Your decision needed.** When the result is *Your decision needed*, pick one or write your own, then have the AI call again.
- **The right number.** A number with no `+` is read in the country of the SIM this errand dials from. If that SIM is not known, it is your country. For a number abroad, start with `+`. A phone in normal-phone mode cannot be used for an errand.
- **It does not dial at random.** Emergency numbers, short codes and high-rate numbers are not dialed.
- **A look before it dials.** *Check before calling* shows *What to do* and *Ask you*. You can *Call with these details*, or *Skip and call*. Change the number or the task and the earlier check does not count.
- **Redial until answered.** With this on, a call that did not get through (no answer, busy, voicemail) is redialed after 3 seconds, and stops once someone answers. *Keep redialing for* is 30 minutes by default. You can set 1 to 120.
- **A date and a time.** Under *When to call*, choose *At a set date and time*. It dials when that time comes, and you pick the number first. The time follows the time zone of the computer running Bageo.
- **A limit on the call.** Each call is 10 minutes at most, and starts wrapping up at 9 minutes 30 seconds. The same number is called only once at a time.

A chat can ask it to call too. See [Chat commands](CHAT_COMMANDS.md).

## Appointments

*Booking calls* under *Settings → Summary & calendar* is off by default. After you change it to *Take a note and ask me*, if the caller wants to set a time, the AI takes it down without agreeing and you decide. You can also pick *AI books from this computer's calendar*. In the standalone phone app, under *Settings → Appointments & calendar*, the choices are *Take a note and ask me* or *Check phone calendar*.

**Booking open times** is off by default. *Check phone calendar* in the standalone phone app needs calendar access. *AI books from this computer's calendar* goes by the computer; a phone calendar is optional: after *Advanced → App permissions → Calendar → Allow* in Bageo on the phone, the AI also avoids the phone's events and copies bookings there. During the call the AI checks whether a time works and offers other times if not, without saying what you are doing. *When free* has three choices:

- **Hold until I accept** (default): the time is held for the caller and written into your calendar only when you press *Accept*.
- **Book right away**: written into your calendar during the call, and you are told.
- **Book contacts right away**: contacts and whitelisted numbers are booked; everyone else is held.

In the standalone phone app, if the calendar cannot be read the AI takes a note and asks you; if it can only be read, not written, every time waits for your yes. With a computer, a phone without access changes nothing; when a phone that has access cannot be read, the time is held until you accept. Days, hours, length, gap, earliest notice and how far ahead can all be changed (default: Monday to Friday 09:00–15:00, 1 hour, within 30 days). An unanswered hold lasts 48 hours (at most until the time itself), and the caller is not told automatically when it ends.

**Cancelling and changing.** With *Callers can cancel or change* on (off by default), a caller whose number is shown and who has an appointment to come can do this. It is done only when they clearly say yes, also after the call if they hang up right after; anything uncertain is left to you. A caller who asks to move an appointment that cannot be found under their number does not get a second one: the new time waits for you, with what they said. If they want to cancel, or take back what they said, and the time has not passed, it is listed under *Needs you*. Press *Cancel booking* or *Keep*. Cancelled that way, the caller only hears that it is done, without an apology. *Cancel ahead* is no limit by default, up to 30 days. Asked later than that, a cancel or change is not done and waits for you. Whatever left it with you, if they keep it after all and the AI records that, the request is cleared and you are told once. Your own cancel and time off are not held to it. For 10 minutes after making a booking, a caller can ring again to cancel or change it whatever this says. Just after moving a booking themselves, they can also move it back or cancel it: the limit is counted from where it was before. It does not apply after going back to an older version.

**After the call.** Under *To do* on the *Calls* page, or on the *Bookings* tab, press *Accept* or *Decline*, then choose how to tell them: a text, an AI call-back, or nothing. The text goes out from the phone that took the call. The *Bookings* tab also cancels, moves and restores, and sets *Time off* (no new bookings on those days, optionally cancelling and telling callers). *Text callers a reminder* has to be turned on; it is sent from your number and may cost money.

For an appointment that is not in the phone's calendar, after you accept you can *Add to calendar*. The first time it asks *Which calendar should it go in?*: *Add to Google Calendar*, *Add to Outlook.com*, *Add to Microsoft 365*, *Add to Apple Calendar*, *Add to Yahoo Calendar*, or *Download .ics*. The choice is remembered. Later, press *Change* to pick another. Bageo does not need your calendar account.

**Things people ask.** Under Settings, You. Give *Note for the AI* to an AI you use, add a menu or notes, then *Import*. Check prices before you save. You can also *Add one* yourself.

When you change phones, include *Settings* and *To do items and bookings* in the backup. The question book, hours, address and time off are in *Settings*. Saved bookings are in *To do items and bookings*.

After an import or a restore, the new phone has a different calendar. In the standalone phone app, under Settings, *Appointments & calendar*, choose again which calendar to write to.

## Contacts

*Contacts* lets Bageo recognise who is calling. You can import vCard, CSV, Excel and Word, and also a PDF or a photo of a card (photos and PDFs are read by Gemini). Each entry is shown to you before it is saved.

Four lists:

| List | When they call |
|---|---|
| Contact | The AI knows who it is, and can see the note you wrote |
| Whitelist | Someone important. With *Turn on forwarding* on, the call can be sent to your phone |
| Blacklist | Refused at once, or the announcement plays and the call hangs up. It is not handed to the AI. Your own line is used only after it has been made; otherwise the built-in line is used |
| Stall list | Stalled as soon as the call is answered |

Forwarding is *Forward to your phone* under *Settings → How it answers*. You can choose *Don't answer: send to your phone* (first switch this phone to a normal phone, and dial `**67*your-number#`), or *AI answers, puts you through if urgent*. You tick who can be put through: the whitelist, other contacts, and numbers that are not in your contacts. The blacklist and the stall list are not forwarded.

## Normal phone / AI answering

On the *System* page or in the Bageo app, switch the spare phone to a normal phone, then back so the AI answers again. The buttons are *Switch to normal phone* and *Let the AI answer again*.

As a normal phone, calls ring as usual and you answer them yourself. The AI does not answer. A call you place yourself from this phone is not taken over by the AI either.

## Notifications, texts and backups

Under *Settings → Notifications* you can add a channel. All 32 are in the menu, including Telegram, Discord, LINE, Slack, email and a webhook. Each message goes to every channel you have turned on. The fields for each service are in [Notifications](NOTIFICATIONS.md).

Texts can be forwarded to the same channels, and you can reply on the *SMS* page in the console. See the [SMS forwarder](../../tools/sms_forward/README.md).

*Backup & restore* can back up on a schedule, or export settings, contacts and the call log by ticking what you want.

What leaves this computer is mainly these three: the call audio goes to Gemini, the transcript goes to the summary service, and the summary goes to the notification channels you set. See [Privacy, security and the law](PRIVACY_AND_LEGAL.md).

## Prompts and call data

The prompts for the AI, local ways of speaking, scam words and region data are built into `bageo-core.vpk`. You can update them without waiting for a new Bageo: under *Local data* in *Settings → Updates*, press *Check for data updates*. It downloads `bageo-update.vpk`, which applies from the next call. *Restore the built-in version* goes back to the built-in copy. Bageo does not download on its own in the background.

*Talk style* runs from *Casual and lively* to *Brisk and businesslike*, five steps. If you fill in *Your own prompt*, it replaces the talk style and local habits. The rules that protect you can be changed only by a new version of Bageo. How to write one is in [Writing prompts](PROMPTS.md).

## How well it is tested

Automated tests run in GitHub Actions CI. Phone models that have been tried on a real device are in [Which phones work](PHONE.md#which-phones-work). Reports from other phones and languages are in [CONTRIBUTING.md](../../CONTRIBUTING.md).

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
