# API reference

This page is for people writing programs that drive Bageo. The version is `version` from `GET /health`.

The console is at `http://192.168.1.20:8787/calls/`. The port is `AGENT_PORT`, `8787` by default. When `AGENT_HOST` is not set, Bageo also listens on port 80 if it can (`http://bageo.local/`). Every path below is on that same Bageo. Ignore JSON fields you do not recognize.

How a call moves through Bageo is in [Architecture](ARCHITECTURE.md). Letting another AI tool use Bageo is in [MCP](MCP.md).

## Time

| Where | Format |
|---|---|
| `started_at` and `ended_at` on a call record | UTC, RFC 3339, for example `2026-11-14T07:02:11Z` |
| `start` and `end` on an appointment | Local time, `YYYY-MM-DDTHH:MM` |
| `scheduled_at` on an AI errand | Local time with an offset, for example `2026-11-15T19:00:00+08:00` |

## How to call

When the console has a password, `/calls/api/…` needs that password. Any of these three works:

- Header `Authorization: Bearer <password>`
- Header `X-Calls-Token: <password>`
- Query parameter `?token=<password>`

`POST /calls/api/login` sets a sign-in cookie: `bageo_session` on plain HTTP (`Path=/calls`), or `__Host-bageo_session` on HTTPS (`Secure`, `Path=/`). It lasts 30 days. Changing something with the cookie also needs `X-Bageo-Console: 1`. The cookie is not enough for changing the password, keys, where notifications go, `backup_dir`, testing a channel that is not saved, or whose address, target or token differs from the saved one (`POST /calls/api/notify/test`), exporting a backup that includes keys, `POST /calls/api/backup/file-ticket`, or `POST /calls/api/logout-all`, or deleting data (`DELETE /calls/api/call/{id}`, `POST /calls/api/calls/clear`, `DELETE /calls/api/sms/{id}`, `DELETE /calls/api/sms/thread`, `POST /calls/api/sms/clear`, `POST /calls/api/backup/delete`). Those requests must also carry the password itself, or they get 403 `current_password`.

With no password set, other devices cannot open the console (the API returns 403 `need_password`). On the computer running Bageo, it asks you to set the first password (403 `set_password`).

A `POST` or `PUT` that changes data must use `Content-Type: application/json` (except an import whose body is the file itself). That stops another page on the same network from submitting a form as you.

Behind a reverse proxy, forward the browser's `Host` as it is, or send `X-Forwarded-Host`. Otherwise a sign-in cookie that tries to change something keeps being asked for the password again. The proxy should send `X-Forwarded-For`; add `X-Forwarded-Proto` when the outside connection is HTTPS.

```bash
curl -s -H "Authorization: Bearer your-password" \
  http://192.168.1.20:8787/calls/api/list
```

Every response carries `X-Bageo-Source: h4lo-void/bageo-call`.

## Errors

Errors are usually `{ok: false, code, error}`. Read `code`. Two exceptions: switching the phone mode returns `{ok, mode, error_code}`; an AI errand puts the same code in both `error` and `code`.

| HTTP | When | Common `code` values |
|---|---|---|
| 400 | Not JSON, missing `Content-Type: application/json`, or a field is wrong | `bad_request`, `invalid_id`, `missing_field`, `no_key`, `unknown_voice`, `unknown_background`, errand codes |
| 401 | No password, or the wrong password | `unauthorized`. The body is `{"error":"unauthorized","code":"unauthorized","hint":"pass ?token= or Authorization: Bearer"}` |
| 403 | No password set yet, cookie only, or the setup code is wrong | `set_password`, `need_password`, `current_password`, `wrong_setup_code` |
| 404 | That item is not there | `not_found`, `task_not_found`, `contact_not_found`, `no_audio`, `no_calendar`, `background_missing` |
| 409 | Conflicts with the current state | `contact_exists`, `call_in_progress`, `sms_not_retryable`, `device_online`, `not_made` |
| 413, 415 | The import is too large or not recognized | `file_too_large`, `too_many_rows`, `unsupported_file` |
| 500 | Bageo could not write its own file | `save_failed`, `contacts_save_failed`, `import_failed` |
| 502 | A notification or Gemini failed | `auth_failed`, `network_error`, `ai_failed`, `preview_failed` |

## Health

| Method | Path | What it does |
|---|---|---|
| GET | `/health` | Without a password it returns only `ok`, `version`, and `build`. When a password is set, the full body requires the password, including from this computer. When no password is set yet, only the console inside the phone app can see the full body. |
| GET | `/calls/api/health` | The full body the console reads. It needs the password too. |

The full body has many fields, including leftovers from older paths. Ignore fields you do not recognize. Do not treat them as current features.

## Pages and sign-in

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/` | The console. |
| GET | `/calls/mobile`, `/calls/mobile/` | The phone console. |
| GET | `/calls/i18n/{file}` | Text files fetched only when the language changes. Languages beyond the nine built in are there only after they are downloaded. |
| GET | `/calls/manifest.webmanifest`, `/icon-192.png`, `/icon-512.png`, `/apple-touch-icon.png`, `/favicon.ico` | Icons and the manifest for adding the console to the home screen. |
| GET | `/` | The phone's WebSocket entry. A browser is sent on to `/calls/`. |
| GET | `/index` | Redirects to the console. |
| GET | `/favicon.ico` | The icon. |
| GET | `/calls/api/auth-status` | `{ok, password_set, authenticated, prompt_initial, language}`. `prompt_initial` is true when no password is set yet. |
| POST | `/calls/api/initial-password` | Sets the first password. Only from this computer. Body: `{"password","setup_code"}`. The setup code is in `console-setup-code.txt` in the data folder (Bageo Status reads it). Five wrong tries replace the code, at most three times an hour. When a password already exists, send that password too. A missing code returns `wrong_setup_code`. |
| POST | `/calls/api/login` | Body `{}`. Put the password in the header. Returns the sign-in cookie. |
| POST | `/calls/api/logout` | Signs out this session. |
| POST | `/calls/api/logout-all` | Signs out every session. Needs the password itself. |

A new password needs at least 8 characters, or the response is 400 `password_too_short`. The last password cannot be cleared, or the response is `password_required`.

## Calls

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/list` | The call list. Filters: `status`, `serial`, `caller`, `q`, `has_voicemail`, `has_transcript`. Pages with `limit` and `offset`. No `limit` means the whole list. Returns `{ok, calls, total, limit, offset, tasks_by_call, contacts_by_number}`. |
| GET | `/calls/api/stats` | `{ok, stats: {total, today, voicemails, blocked}}`. |
| GET | `/calls/api/live` | `{ok, count, calls, contacts_by_number, control_idle_clients, control_idle_serials, normal_mode_serials}`. `contacts_by_number` is the name when the caller is a contact. |
| GET | `/calls/api/call/{id}` | `{ok, call, notes, contact, calendar_link, calendar_links, scam_names}`. `notes` holds the call as said; the masked copy kept for models is not returned. Missing records return `not_found`. |
| DELETE | `/calls/api/call/{id}` | Deletes one finished record. A call still in progress returns 409 `call_in_progress`. Returns `{ok, id, tasks_deleted}`. |
| POST | `/calls/api/calls/clear` | Clears finished records. Returns `{ok, deleted, tasks_deleted}`. |
| GET | `/calls/api/export.csv` | Exports CSV. The query is the same as `list`. |
| GET | `/calls/api/call/{id}/event.ics` | The calendar file for this record. No event returns 404 `no_calendar`. |
| POST | `/calls/api/call/{id}/scam-feedback` | Body `{"verdict":"scam"\|"sales"\|"safe"}`. You can also send `typology`. A bad value returns `invalid_verdict` or `invalid_typology`. |
| POST | `/calls/api/call/{id}/label-dismiss` | Close this call's short scam / sales label. Body `{"tag":"scam"\|"sales"\|"stall_list"}`. A softer label stays closed; scam shows once more. No label now returns `not_live`. |
| GET | `/calls/api/call/{id}/translate` | Reads the lines still to translate. It does not send anything to a model. |
| POST | `/calls/api/call/{id}/translate` | Creates a transcript translation. An empty body or `{}` asks the summary service; an errand's call is never sent there and returns 409 `errand_no_service` (translate it on the phone, or read it as said). `{"lines":[{"i","text"}]}` keeps translations the phone made itself, an errand's too; they are not sent to a model. Nothing left to translate returns `source: "none"`; a failed service returns 503 `translate_unavailable`. |
| GET | `/calls/api/call/{id}/live` | Live content for this record. |
| POST | `/calls/api/call/{id}/live/translate` | Live translation by the summary service. Body `{"lines":[{"i","text"}]}`. An errand's call is not sent and returns 409 `errand_no_service`: the phone translates its lines itself or shows them as said. A failed service returns 503 `translate_unavailable`. |
| GET | `/calls/api/audio/{id}` | The whole recording. New ones are FLAC; older ones are WAV. Missing audio returns 404 `no_audio`. |
| GET | `/calls/api/audio/{id}/listen` | The track you listen to (the other person's volume is lowered while the AI is speaking). |
| GET | `/calls/api/audio/{id}/tts` | Only the AI's voice. |
| GET | `/calls/api/audio/{id}/remote` | Only the other person's voice. |
| GET | `/calls/api/audio/{id}/vm` | The voicemail segment. Missing audio returns 404. |

Fields you will use often on `call`: `id`, `serial`, `caller_id`, `started_at`, `ended_at`, `duration_ms`, `status` (`ringing`, `active`, `ended`), `events`, `summary`, `ended_by` (`remote`, `bageo`, `unknown`), `ended_why` (`wrap_up`, `time_limit`, `rejected`, `ai_fail`, and others), `sim_country`, `sim_sub_id`. A sales or scam judgment adds `scam`: `kind`, `typology`, `source`, `released`.

`notes` appears after the summary is written: `summary`, `dialogue`, `dialogue_translations` (one entry per transcript line), `dialogue_unheard` (words the other person did not hear; only the console shows these in gray), `calendar`, `appointment`.

## Settings

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/settings` | `{ok, settings, storage_path, console_url, console_ip_url, …}`. Keys are masked, and each has a `<name>_set` flag. |
| PUT | `/calls/api/settings` | Send a JSON object. Only the fields you send are changed. No restart is needed. A key you omit, or send as an empty string, keeps its old value; `"<field>_clear": true` clears it. `notify_channels` is replaced as a whole: a channel you leave out is deleted. |
| GET | `/calls/api/packs/regions` | The region list, for the settings page. |

Field names are in `crates/agent/src/settings_store.rs`. What each one does on screen is in [Settings](SETTINGS.md).

The call model is `gemini-4-live`. Saved values `gemini-3.8-live` and `gemini-3.8-live-extended-thinking` are changed to this automatically; sending an old name does the same. An empty `gemini_stall_model` keeps the same model while the AI keeps them talking.

## Voice

The voice menu lists only the few suggested for the region. Find the others with the search box. There is no pack to download. Voices downloaded before are removed at startup. Other console languages can still be downloaded. That is separate from voices.

A preview that already exists plays at once, with no network. One that does not exist yet is made only when the query includes `make=true` (also accepted as `make=1`), using your Gemini key once and then kept. No `make`, or `false` or `0`, does not contact Gemini.

A custom refusal sentence is used only for the Blacklist and for refusing a hidden number, and every SIM shares it. An empty `reject_text` means the built-in sentence. Saving strips invisible characters, and the limit is 200 characters. Empty, unable to be made, or no key: the built-in sentence is used. When the AI cannot answer, the built-in sentence is played too, not the one you wrote.

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/preview` | A preview, returned as an audio file. The query may include `voice` (or `none` to hear only the background), `ambience`, `level` (1 quiet, 2 medium, 3 loud), `lang`, `clip=reject` (the blocked-call announcement), `text` (the words to speak this time when `clip=reject`; omitted uses the saved sentence, and an empty one uses the built-in sentence), and `make` (`true` or `1` to make it). Other omitted fields use the saved settings. Not made yet returns 409 `not_made`. No key returns 400 `no_key`. An unknown voice returns 400 `unknown_voice`, an unknown background returns 400 `unknown_background`, a background file that did not load returns 404 `background_missing`, and a preview that could not be made returns 502 `preview_failed`. |
| GET | `/calls/api/reject-words` | Reads the saved custom refusal sentence. Local only: it does not connect, and it does not start making one. `status` in the response is `empty` (nothing written), `not_made` (not made yet), `making` (being made), `ready` (ready), `failed` (making failed), or `no_key` (no key). |
| POST | `/calls/api/reject-words` | Asks Bageo to make the saved custom refusal sentence. Needs `Content-Type: application/json`, or the response is 400 `bad_request`. It is queued only when there is text and a key, and nothing is already made or being made. The response is the same shape as GET. |

A call prefers Cantonese only when a Cantonese voice is selected, or the region is "Hong Kong / Macau (Cantonese)". Egyptian Arabic, Javanese, and Swiss German voices are labeled on the menu. How they are used is in [Architecture](ARCHITECTURE.md#languages).

Background-sound previews use the same route. The kinds are under [Background sound](#background-sound).

## Notifications

| Method | Path | What it does |
|---|---|---|
| POST | `/calls/api/notify/test` | Body `{"channel":{kind, url, token, target, id?}}`. 200 `{ok:true}`. An unknown channel is 400 `unknown_channel`. A send failure is 502, with a `code` such as `missing_field`, `auth_failed`, or `network_error`, and `field` names the field. |
| POST | `/calls/api/notify/send` | Body `{"title","body"}`. A blank `body` returns `empty_body`. If one channel accepts it, the response is `{ok:true}`. You can also send `"kind":"sms"` to store a text in the console. |
| GET | `/calls/api/notify/recent` | `?after=<id>`. Returns `{ok, last_id, events}`. Only the last few dozen events in memory are kept. |
| GET, POST | `/calls/api/quick-action` | A one-tap action from a notification. The query has `act` (`confirm`, `ignore`, `block`, `stall`, `white`), `target`, and `sig`. GET only shows what would be done; POST does it. The link works once, and expires in about 7 days. Opening it with the password can be repeated. |
| POST | `/calls/api/control/inbound` | Body `{"text","channel_id","sender_id","reply","token"}`. An empty `text` returns 400 `empty_text`. It needs the console password; when MCP is on, the MCP Token can do only what MCP allows. Returns `{ok, text, buttons, pushed}`. |

The JSON your own webhook receives is in [Notifications](NOTIFICATIONS.md).

The text-message routes are mounted only when Bageo handles texts (the phone app's own texts do not have these):

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/sms` | `{ok, total, retention_days, has_more, messages}`. Optional `q`, `before`, and `limit` (1–200, default 50). |
| POST | `/calls/api/sms/clear` | `{ok, removed}`. |
| POST | `/calls/api/sms/hook-status` | The body needs `serial` and `state` (`live`, `unlocked`, `off`). Missing fields, or an unknown `state`, return `bad_report`. |
| GET | `/calls/api/sms/threads` | Grouped by number. Returns `threads` and the `lines` that can send. |
| GET, DELETE | `/calls/api/sms/thread` | Query `number` or `key`. Delete returns `{ok, removed}`. |
| POST | `/calls/api/sms/thread/read` | Body `{"up_to":<id>}` or `{}`. Returns `{ok, marked}`. |
| POST | `/calls/api/sms/send` | Body requires `to`, `text` (1–500 characters), `serial`, and `sub_id`. A bad number is `bad_number`, a bad SIM is `bad_line`, and empty text is `bad_text`. |
| POST | `/calls/api/sms/{id}/retry` | Resends only `failed` or `timeout`. Anything else returns 409 `not_retryable`. |
| DELETE | `/calls/api/sms/{id}` | `{ok:true}`. Missing records return 404 `not_found`. |

The forwarder is documented in [tools/sms_forward](../../tools/sms_forward/README.md).

## Phones

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/devices` | Connected phones. `mode` is `ai` (AI answering) or `normal` (Normal phone). |
| DELETE | `/calls/api/devices/{serial}` | Removes an old phone that is offline. A phone still online, or in a call, is refused. |
| POST | `/calls/api/devices/{serial}/mode` | The body must be `{"mode":"ai"}` or `{"mode":"normal"}`. Returns `{ok, mode, error_code}`. Common `error_code` values: `bad_request`, `invalid_mode`, `offline`, `unsupported`, `in_call`, `busy`, `no_root`, `timeout`. A failure the phone reports itself (for example `save_failed` or `dialer_failed`) is passed through here as well. |
| POST | `/calls/api/devices/{serial}/audio-problem` | The body must be JSON (`{}` is fine). Success is `{ok, audio_fit:"problem"}`. 409 `offline` or `unsupported`. |
| POST | `/calls/api/devices/{serial}/audio-heard` | Marks the audio as recovered. |
| PUT | `/calls/api/devices/{serial}/sim-number` | Fills in this SIM's number by hand. |
| POST | `/calls/api/phone-pairing/renew` | Replaces the phone pairing key. |
| POST | `/calls/api/phone-pairing/code` | Creates a 6-digit pairing code. |
| GET | `/calls/api/phone-pairing/code` | Whether this code is still valid. |

The phone pairs itself (no console password) on these three routes. Both the console port and the Wi-Fi port (`PHONE_WIFI_PORT`, default `8788`) accept them:

| Method | Path | What it does |
|---|---|---|
| POST | `/api/phone-pairing/v2/start` | Body `{"pA":"<hex>"}`, a P-256 point. Success is `{ok, session, pB}`. TLS is required. Wi-Fi pairing off returns `phone_wifi_off`. |
| POST | `/api/phone-pairing/v2/finish` | Body `{"session","cA"}`. `token`, `link_key`, and `path` (`/ws`) are returned only on success. The phone must check `cB` first. |
| POST | `/api/phone-pairing/claim` | Pairing for an older app. |

Pairing failure codes: `too_many_tries` (429), `no_code`, `wrong_code`, `no_session` (403), `unavailable` (503), `tls_required`, `tls_unavailable`.

How to switch to Normal phone is in [Phone](PHONE.md).

## Appointments and tasks

Nothing counts until you accept. Only the first decision counts.

Fields you will see often on an appointment: `start`, `end` (local time), `title`, `caller_name`, `status` (`pending`, `booked`, `confirmed`, `declined`; `booked` was set during the call), `reply` (`sms`, `call`, `none`), `sms`, `call`, `call_lang`, `tag`.

`sms`: `sent`, or why it was not sent (`offline`, `old_app`, `timeout`, `no_number`, and others). `call`: `queued`, `dialing`, `answered`, `no_answer`, or why it was not placed (`no_phone`, `not_callable`, and others).

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/tasks` | `{ok, tasks}`, newest first. Each may include `calendar_links`, `reply` (whether this caller can take a text or a call-back), and `contact_name`. |
| POST | `/calls/api/tasks/{id}/confirm` | **Accept**. Body empty, `{}`, or `{"reply":"sms"\|"call"\|"none", "force":true}` (`force`: book although the time is taken). Returns `{ok, task, message}`; when the calendar step cannot be done, `{ok:false, code, message}`. |
| POST | `/calls/api/tasks/{id}/ignore` | **Decline**. The body and the response match Accept. |
| GET | `/calls/api/tasks/{id}/event.ics` | Downloads the calendar file for this item. No appointment returns 404 `no_calendar`. The `?k=` in a notification can open only this file. |
| POST | `/calls/api/appointments/{id}/retry-sms` | Body empty, `{}`, or `{"serial"}` to use another phone. Already sent, or not sendable, returns 409 `sms_not_retryable`. |
| GET | `/calls/api/bookings` | `{ok, calendar, next_free, bookings}`. `calendar`: `ok`, `readonly`, `off`, `offline`, `no_permission`, `no_calendar`, `error`. Each booking has `id`, `start`, `end`, `title`, `name`, `number`, `state`, and what can be done in `can`. With Bageo on a computer the bookings are in its own calendar: `calendar` is `ok` while calendar booking is on and `off` otherwise, whether or not a phone is connected; `event_id` is empty, `in_calendar` is `false`, and `can` never offers `write_calendar` or `open_calendar`. |
| POST | `/calls/api/appointments/{id}/{action}` | `action`: `cancel`, `restore`, `move`, `write-calendar`, `notify`. JSON body: `reply`, `force`, `start` (new time for `move`), `way` (for `notify`: `sms`, `call`, `none`). Returns `{ok, message, notice, booking}`; a change that did not happen returns `{ok:false, code, message, booking}`: `not_found` is 404, `bad_request` 400, and the rest (`conflict`, `already_decided`, `past`, `outside_rules`, `offline`, `no_permission`, `read_only`, `no_calendar`, `changed`, `gone`, `calendar_error`, `too_many`, `too_soon`) 409. |
| GET | `/calls/api/booking/closures` | Time off: `{ok, closures:[{id, from, to, pending}]}`; `pending` counts appointments still to be cancelled. |
| POST | `/calls/api/booking/closures` | `{"from","to","cancel"?}`, dates `YYYY-MM-DD`. `cancel:true` cancels what is booked on those days and tells the callers. Returns the list above; errors are 400 `bad_date`, `too_many`. |
| DELETE | `/calls/api/booking/closures` | `{"id"}` ends time off; what was cancelled stays cancelled. |
| GET | `/calls/api/booking/own` | Events you add yourself, only with Bageo on a computer (otherwise 404): `{ok, events:[{id, title, start, end, all_day}]}`. Times are this computer's local time, `YYYY-MM-DDTHH:MM`; `end` is not included. Events that ended more than 30 days ago are not listed. Callers cannot book these times, and the AI never gets the title. `unreadable` is normally `false`; `true` means part of the calendar on disk could not be read; a copy is kept in `config` with `.unreadable` in its name. Until you add, change or delete an event of your own, or confirm that you have checked (`/calls/api/booking/own/seen`), callers are not booked at once: their time is held for your approval. |
| POST | `/calls/api/booking/own` | `{"id"?,"title","start","end","all_day","force"?}`; without `id` it adds one, with `id` it changes that one. `all_day` covers whole days. Returns `{ok, event, events}`. Over a booking or a time kept for a caller it returns 409 `{ok:false, code:"conflict", with:[{start, end, name}]}`; `force:true` saves it and leaves the booking as it is. Errors: 400 `bad_time`, `too_long` (over 31 days), `too_many`, and 404 `not_found`. A title over 80 characters is cut. |
| DELETE | `/calls/api/booking/own` | `{"id"}`. Returns `{ok, events}`; no such event is 404 `not_found`. |
| POST | `/calls/api/booking/own/seen` | `{}`. Confirms that you have checked what could not be read, so callers can be booked at once again. Returns `{ok, unreadable: false, events}`, also when there was nothing to check. |

## AI errands

Body of `POST /calls/api/errands`:

| Field | Required | Meaning |
|---|---|---|
| `number` or `contact_id` | One of them | The number to call, or a contact id. |
| `task` | Required | What to do, at most 1,000 characters. Empty returns `no_task`; too long returns `task_too_long`. |
| `name` | Optional | Display name, at most 80 characters. |
| `identity` | Optional | `assistant` or `owner`. Any other value uses the one in settings. |
| `serial`, `sub_id` | Optional; required when a time is set | The phone and SIM to use. A set time with neither returns `need_line`. |
| `scheduled_at` | Optional | Call later, at most 60 days ahead. A bad format returns `bad_time`. |
| `redial` or `grab` | Optional | An errand that calls now does not redial by default. One set for a time has "Redial until answered" on by default. |
| `grab_min` | Optional | How many minutes "Redial until answered" should keep trying. A whole number from 1 to 120, default 30. Anything else returns `bad_grab_min`. An errand that calls now can set it too, with `redial:true`. MCP and chat use the name `grab_minutes`, and only together with a set time. |
| `abroad_ok` | Optional | An international call already confirmed. Not confirmed returns `sim_other_country`. |
| `answers` | Optional | Answers to the questions shown before dialing, sent with `brief`. |
| `brief` | Required | The summary from preflight, including the owner's edits. Creating an errand always sends it. |
| `follow_up_of` | Optional | Call again, following an earlier errand. Not found returns `not_found`. |

Other common errors: `no_number`, `bad_number`, `no_phone`, `sim_unknown`, `line_taken`, `line_reserved`, `model_unreachable`. Emergency numbers, short codes, and premium-rate numbers are not dialed.

When the check cannot reach the model (the connection fails, the request times out, or the service returns an HTTP error, including 429 and 5xx, or a body that is not JSON), the response is `model_unreachable` (HTTP 503): no errand is created and nothing is dialed. Try again in a moment. A scheduled call or a redial that meets this fails with the same code, and the owner is told.

The AI agrees to nothing on its own. `brief.allowed_actions` and `brief.authority.may` are dropped, and `brief.asks_first` is `true` when the request let the AI decide.

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/errands` | The errand list. The latest 500 are kept. At most 50 are still open (including ones set for a time). |
| POST | `/calls/api/errands` | Adds one. See the table above. |
| POST | `/calls/api/errands/preflight` | Checks before dialing. It does not dial. Body `{task, lang, number}`. This request does not read `answers`. `task` is required (`no_task`, `task_too_long`). Omit `lang` and the notification language is used. `number` is used for local habits. Returns `{ok, kind, type, missing, optional, note, remind, region, ladder, source, ms, unverified, actions, ai_may_decide, brief}`. `brief` is always present. If the check cannot reach the model, the response is HTTP 503 `model_unreachable` and nothing else is returned. |
| GET | `/calls/api/errands/lines` | Phones and SIMs you can pick. |
| DELETE | `/calls/api/errands/{id}` | Deletes the record. |
| POST | `/calls/api/errands/{id}/cancel` | Cancels one that has not finished. |
| POST | `/calls/api/errands/{id}/schedule` | Changes the time to dial. Body `{scheduled_at}`. You can also send `serial` and `sub_id` to change the phone and SIM, and `abroad_ok`. An errand that is not scheduled returns `not_scheduled`. |
| POST | `/calls/api/errands/{id}/retry` | Calls again. |
| GET | `/calls/api/errands/{id}/live` | Live content during the call. `?after=` is the sequence number of the last line you already have; only later lines come back. Returns `{status, lines, question, watching}`. |
| POST | `/calls/api/errands/{id}/say` | Body `{"text"}`, at most 300 characters. It goes to the AI as typed, and the AI says it in the call's language in its own words. Nothing is sent to a translation service. |

Common `call_code` values: `dialing`, `queued`, `answered`, `no_answer`, `phone_busy` (the phone is busy; it waits at most 10 minutes), `number_busy` (an earlier call to the same number is still ahead; it waits at most 25 minutes), `wrong_sim`, `cancelled`, `redial_wait`, `scheduled`, `time_passed`.

During the call the AI can ask you (`ask_owner`). The question shows in the console only while you have that errand's live view open (a read in the last 6 seconds). A chat that takes commands also receives it. On the phone app, a question notice the phone actually shows also counts, and tapping it opens that question. It waits only if one of those was reached, at most 40 seconds from then, and at most 5 times on one call. If none was reached, it counts as not asked, and the AI must not pick an answer itself. A call lasts at most 10 minutes, and starts wrapping up at 9 minutes 30 seconds. 70 seconds with nobody speaking counts as no answer. A voice menu can wait up to another 90 seconds.

### Testing errands from a script

`tools/errand_test/errand_test.py` makes an errand, waits until it is over and prints a summary, with no screen to tap. It needs Python 3 and nothing else. The errand really dials: use test numbers only.

Bageo on a computer goes through the API above, so set a console password first: without one the API refuses every request (`set_password` on that computer, `need_password` from another). Put the password in `BAGEO_PASSWORD` or a file given with `--password-file`:

```bash
python3 tools/errand_test/errand_test.py --url http://127.0.0.1:8787 \
  run --number "+1 202 555 0100" --task "Ask if they are open on Sunday"
```

The phone app has no console port. Add `--adb` (and `--device <serial>` with several phones), and the script goes through the app's errand test entry with `adb shell su -c 'content call …'`. The entry works only for root, so the phone needs root, and the shell must be allowed root in the root manager (KernelSU, for example). adb's shell without `su` is refused, because other apps can run as it too (Shizuku, for example). It also works only while USB or wireless debugging is on, and only after `enable`. It turns itself off after an hour (time the phone sleeps counts), when the app or the phone restarts, or with `disable`. Other apps cannot use it. Keep the Bageo app running, or the errand gets `no_phone`.

```bash
python3 tools/errand_test/errand_test.py --adb enable
python3 tools/errand_test/errand_test.py --adb run --number "+1 202 555 0100" --task "Ask if they are open on Sunday"
python3 tools/errand_test/errand_test.py --adb disable
```

| Command | What it does |
|---|---|
| `enable`, `disable`, `status` | Turns the phone app's entry on or off, or shows it. Phone app only. |
| `run` | Makes the errand, waits (`--timeout`, default 900 seconds) and prints the summary. When the time runs out it cancels the errand, unless `--keep`. |
| `create` | Makes the errand and prints the answer. Same options as `run`: `--number`, `--task`, `--name`, `--phone`, `--sub-id`, `--identity`, `--at`, `--redial`, `--abroad-ok`. |
| `list`, `show <id>` | All errands as JSON, or one as a summary. |
| `live <id>` | The call's lines and any question waiting. Reading it counts as watching, so `ask_owner` questions come to you; `run` and `list` do not. |
| `say <id> <text>` | Tells the AI something during the call. Add `--question <id>` to answer a question. |
| `cancel <id>` | Cancels the errand. |

Exit codes: 0 the errand ended (read the summary for how), 1 Bageo refused (the code is printed), 2 the time ran out, 3 Bageo could not be reached.

Without the script: `adb shell su -c 'content call --uri content://com.pixelcallai.streamer.errand-test --method <command> [--arg <arg>]'`. `create` takes the body of `POST /calls/api/errands` as JSON (or `b64:` and the JSON in base64). `live`, `cancel` and `say` take the errand id, or JSON with `id`. The answer is `Result: Bundle[{json={"status":200,"body":{…}}}]`, where `body` is what the API above returns. Refusals: `caller_not_allowed` (not root), `debugging_off`, `test_entry_off` (run `enable`), `unknown_action`, `bad_id`.

## Contacts

`kind`: `""` (an ordinary contact), `whitelist` (Whitelist), `blacklist` (Blacklist), `stall` (Stall list).

| Method | Path | What it does |
|---|---|---|
| GET, POST | `/calls/api/contacts` | The list, or add one. The POST body is `{name, phones, note, kind}`. A name or a number is required. An empty `kind` is an ordinary contact. A duplicate returns 409 `contact_exists`. |
| PUT, DELETE | `/calls/api/contacts/{id}` | Change or delete. Not found is `contact_not_found`. |
| POST | `/calls/api/contacts/block` | Puts this number on the Blacklist. |
| POST | `/calls/api/contacts/batch` | Changes several at once. |
| POST | `/calls/api/contacts/import` | The body is the file, with `X-Filename` as well. A preview comes back first; nothing is written until you confirm. |
| GET | `/calls/api/contacts/export.vcf` | Exports vCard. |

Import: vCard, CSV, TSV, and plain text are read on your computer. `.xlsx` and `.docx` are read locally first, and sent to Gemini only if that fails. PDF and images always go to Gemini, which needs a Gemini key; without one the response is `need_gemini_key`.

## Backup and restore

Twelve routes match "Backup & restore" in the console. Files stay on your computer. The schedule, folder, how many to keep, which items, and whether to encrypt are the settings `backup_schedule`, `backup_dir`, `backup_keep`, `backup_items`, `backup_encrypt`, and `backup_password`, changed with `PUT /calls/api/settings`. Every `POST` that changes data needs `Content-Type: application/json`, except `import` (the body is the file, with `X-Filename`).

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/backup` | The current backup state: whether a schedule is on, the folder, and the latest run. |
| POST | `/calls/api/backup/run` | Backs up once, now. |
| POST | `/calls/api/backup/export` | Exports the items you ticked. Including keys requires the password itself. With an export password the file is encrypted. Without one, keys or personal data (contacts, number notes, SIMs, errands, calls, or settings with the owner's name or notes) leave as a plain file only with `"allow_plain": true`, or it gets 400 `backup_password_missing`. With no item list and no export password, only the settings are exported. |
| POST | `/calls/api/backup/file-ticket` | Exchanges a download code. Requires the password itself. The URL does not contain the password. |
| GET | `/calls/api/backup/download/{ticket}` | Fetches the file with the download code. |
| POST | `/calls/api/backup/import` | After the upload, returns a preview: which items are inside, and whether notification destinations would change. |
| POST | `/calls/api/backup/restore` | Restores an uploaded file. |
| POST | `/calls/api/backup/apply` | Applies a restore you already previewed. |
| POST | `/calls/api/backup/discard` | Drops this preview. |
| POST | `/calls/api/backup/delete` | Deletes one backup. |
| POST | `/calls/api/backup/unlock` | Body includes the password, to open an encrypted file (`.bageo`). |
| POST | `/calls/api/backup/open-folder` | Opens the backup folder on this computer. |

With no console password set, a download is possible only on the computer running Bageo.

On Windows, a network path in `backup_dir` (such as `\\nas\backups`) can be set only on the computer running Bageo, in the console at `http://localhost:8787`. From another device it gets 400 `backup_dir_network`; so can that computer when the console is open at an address of your own, such as its computer name. Sending back the path already saved is fine.

Errands in a backup leave out the details given only for that errand (address, birthday, ID number); a restore cannot bring them back.

## Local data

Prompts and call data live in the built-in `bageo-core.vpk`. "Check for updates" in Settings does not connect by itself. "Check for data updates" is what downloads `bageo-update.vpk`. The index must be signed. The address is fixed in the program.

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/packs/update` | The data version in use, and the result of the last check. It does not connect. |
| POST | `/calls/api/packs/update` | Connects, checks, and installs a newer file. `result`: `updated`, `up_to_date`, `offline`, and others. The next call is the first to use it. |
| POST | `/calls/api/packs/restore` | "Restore the built-in version". Deletes the downloaded update. |
| POST | `/calls/api/packs/bageo-check` | Checks whether a newer Bageo exists. Check only; it does not install. This is the "Check for a new Bageo" button. |
| GET | `/calls/api/extras` | Extra languages you can download. |
| POST | `/calls/api/extras/download` | Downloads one language (`lang-<code>.json.gz`). |
| POST | `/calls/api/extras/delete` | Deletes a downloaded language pack. |
| GET | `/calls/extras/art/{file}` | Region illustrations: `art-<country>.json` is a country's own, `art-<region>.json` its region's. A country without its own gets 404 and the page uses its region's. All of them are built in. |
| GET | `/calls/i18n/desktop/{file}` | Text for the desktop helper. |

## Background sound

Twelve are built in: `office`, `home`, `street`, `hospital`, `ambulance`, `typhoon`, `storm`, `construction`, `mrt`, `nightmarket`, `firecrackers`, `car`. You can also upload your own.

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/ambience` | The list, including ones you uploaded. |
| POST | `/calls/api/ambience/upload` | Uploads a background sound. A bad format returns `amb_format`. |
| POST | `/calls/api/ambience/delete` | Deletes one you uploaded. |

Preview uses `preview` from [Voice](#voice). Set `ambience` to a kind or `user-<id>`, and `voice=none` to hear only the background. One that already exists plays at once; send `make=true` only when a new one should be made.

## On the phone

The phone talks to Bageo over a WebSocket. It does not decide.

| Method | Path | What it does |
|---|---|---|
| GET | `/ws` | Upgrades to a WebSocket. Over USB the phone connects to `ws://127.0.0.1:8765/`, forwarded by `adb reverse`. After Wi-Fi pairing it uses `PHONE_WIFI_PORT` (default `8788`). The [three pairing routes](#phones) are on that same port. |

A USB connection from this computer does not need `DEVICE_TOKEN`. Through a proxy, or from another device, it needs `DEVICE_TOKEN` or the pairing key. Wi-Fi requires TLS by default; plain `ws://` is accepted only when `PHONE_WIFI_ALLOW_PLAIN=true` is set.

One connection is the control connection (incoming calls, `answer_plan`, `place_call`, sending texts). During a call a second, media connection opens and sends 16 kHz PCM. Both sides ignore fields they do not recognize.

Message by message, see [android/README.md](../../android/README.md).

## Older paths

`POST /v1/turn`, `GET /v1/transfer`, and `POST /v1/transfer` are still mounted, and they need the console password. Those are the old menu paths, not how the AI answers calls now. Do not use them for a new integration.

## MCP

`POST /mcp` is a separate entry, off by default, with a Token separate from the console password. See [MCP](MCP.md).

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
