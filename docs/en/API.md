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

`POST /calls/api/login` sets a sign-in cookie: `bageo_session` on plain HTTP (`Path=/calls`), or `__Host-bageo_session` on HTTPS (`Secure`, `Path=/`). It lasts 30 days. Changing something with the cookie also needs `X-Bageo-Console: 1`. The cookie is not enough for changing the password, keys, where notifications go, `backup_dir`, exporting a backup that includes keys, `POST /calls/api/backup/file-ticket`, or `POST /calls/api/logout-all`, or deleting data (`DELETE /calls/api/call/{id}`, `POST /calls/api/calls/clear`, `DELETE /calls/api/sms/{id}`, `DELETE /calls/api/sms/thread`, `POST /calls/api/sms/clear`, `POST /calls/api/backup/delete`). Those requests must also carry the password itself, or they get 403 `current_password`.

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

Fields you will see often on an appointment: `start`, `end` (local time), `title`, `caller_name`, `status` (`pending`, `confirmed`, `declined`), `reply` (`sms`, `call`, `none`), `sms`, `call`, `call_lang`, `tag`.

`sms`: `sent`, or why it was not sent (`offline`, `old_app`, `timeout`, `no_number`, and others). `call`: `queued`, `dialing`, `answered`, `no_answer`, or why it was not placed (`no_phone`, `not_callable`, and others).

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/tasks` | `{ok, tasks}`, newest first. Each may include `calendar_links`, `reply` (whether this caller can take a text or a call-back), and `contact_name`. |
| POST | `/calls/api/tasks/{id}/confirm` | **Accept**. Body empty, `{}`, or `{"reply":"sms"\|"call"\|"none"}`. Returns `{ok, task, message}`. |
| POST | `/calls/api/tasks/{id}/ignore` | **Decline**. The body and the response match Accept. |
| GET | `/calls/api/tasks/{id}/event.ics` | Downloads the calendar file for this item. No appointment returns 404 `no_calendar`. The `?k=` in a notification can open only this file. |
| POST | `/calls/api/appointments/{id}/retry-sms` | Body empty, `{}`, or `{"serial"}` to use another phone. Already sent, or not sendable, returns 409 `sms_not_retryable`. |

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
| `answers` | Optional | Answers to the questions asked before dialing. An errand on the old path keeps only the keys it always took (and `note`); other keys are dropped. On the checklist path the keys are all item codes. A value the owner gives only for this call (`address`, `birth_date`, and a medical `id_number`) is kept on that errand only. It is not saved in settings, and it is not put in `note`, the summary, the notification, or the log. On the checklist path, such a value longer than 80 graphemes returns `answer_too_long`. The tail is not cut off. The old path cuts `address` at 80 characters, as it always did. |
| `legacy` | Optional | `true` uses the original errand, decided before any kind is guessed. A task that clearly books a table, even with `spec` sent too, gets no checklist. A client that omits the field is unchanged. |
| `spec` | Optional | `place.action`, such as `restaurant.book`. When the hidden setting `errand_checklist` turns no kind on, this field is not read and the errand goes the old way. `null` or an empty string counts as not sent. Spaces around it are trimmed before the length is counted. A value that is not a string, longer than 64 characters after trimming, or not a known kind returns `bad_spec`. A complaint or an account matter (closing an account and resetting a password among them) gets no checklist and goes the old way, with no error. When the task's words clearly name another kind of place or another action (`clinic.book` sent for "book a table at the restaurant", `restaurant.book` for "ask the restaurant's opening hours"), the response is `spec_mismatch`. When the words name no action, or two, this field stands. Cancel or reschedule without a reference (`reference_no`, `booking_ref`) or a time marked as the one already booked ("was booked for 7pm", "原本訂明晚七點", "7時に予約していた") returns `need_reference`. A new time alone, or a time the owner only wanted ("originally wanted 7pm"), does not count. An original time in the answers must read as a day or a time, and a reference as one: `unknown` and the like do not count. Without this field, a cancel or reschedule read from the task with no original booking is not an error; it goes the old way. |
| `follow_up_of` | Optional | Call again, following an earlier errand. Not found returns `not_found`. |

Other common errors: `no_number`, `bad_number`, `no_phone`, `sim_unknown`, `line_taken`, `line_reserved`, `bad_spec`, `spec_mismatch`, `need_reference`, `model_unreachable`. Emergency numbers, short codes, and premium-rate numbers are not dialed.

When the kind cannot be read because the model cannot be reached (the connection fails, the request times out, or the service returns an HTTP error, including 429 and 5xx, or a body that is not JSON), the response is `model_unreachable` (HTTP 503): no errand is created and nothing is dialed. Try again in a moment. A reply that arrives but cannot be classified (blocked, no candidate, empty text, or text with no JSON), a reply that names no open kind, or an account or complaint task, still goes the old way. The model is not called when the checklist is off, or when no Gemini key is set.

`checklist`, when present:

| Field | Meaning |
|---|---|
| `spec` | `place.action`, such as `restaurant.book`. |
| `sure` | `false` for cancel or reschedule, so the owner confirms the kind. `true` when the model picked another kind on the open list. |
| `label` | Kind label in the owner's language, such as `Restaurant・Table`. |
| `choices` | `{spec, label}` the owner can switch to. |
| `confirm` | Labels of what the other side must accept. |
| `give` | `{item, label, value}` the owner already gave, except values given only for this call. |
| `warn` | At most two reminder lines. |
| `popup` | `{item, label}` the owner may fill for this call only (`address`, `birth_date`, and a medical `id_number`). Empty by default. Not counted in `missing`. |
| `time_choices` | Present only when a time had no morning or evening. An array of `{item: string, candidates: string[], date: string, tz: string\|null}`, for example `[{"item":"time","candidates":["07:00","19:00"],"date":"2026-12-21","tz":"Asia/Taipei"}]`. The card shows both so the owner can pick. Sent back with only the time picked (`answers.time` `"19:00"`), it stays on the day the task names; a whole date moves it. |

| Method | Path | What it does |
|---|---|---|
| GET | `/calls/api/errands` | The errand list. The latest 500 are kept. At most 50 are still open (including ones set for a time). |
| POST | `/calls/api/errands` | Adds one. See the table above. |
| POST | `/calls/api/errands/preflight` | Checks what is still missing before dialing. It does not dial. Body `{task, lang, number}`, and optional `spec` for the kind the card shows (picked by the owner, or kept when the language changes). Without `spec` the kind is read from the task. With `spec` the card is that spec, not a new guess; the rules are the same as `spec` on create (`bad_spec`). A complaint or an account matter still gets no checklist. This request does not read `answers`. Do not send an address, a birthday, or an id number. `task` is required (`no_task`, `task_too_long`). Omit `lang` and the notification language is used. `number` is used for local habits. Returns `{ok, kind, type, missing, optional, note, remind, region, ladder, source, ms, unverified}`. Each item in `missing` and `optional` is `{key, question}`. When the hidden setting `errand_checklist` names this kind, the same response also has `checklist` (below). Each item in `missing` and `optional` is then `{key, item, type, question}`: `key` and `question` as before, `item` the item code, `type` the value type (such as `datetime`, `party`, `phone`, `text`). `missing` has at most 5: the spec's required items in order, then what the region needs. The rest, the spec's optional items and the region's additions are in `optional` (more options the owner may skip). Choices the owner may make ahead (a waiting list, a substitute, a backup, a budget) are listed there too, for the owner to add or skip; a deposit only when the region usually asks for one or the task mentions it. What to decide on the other side's own offer or an extra fee is asked during the call. An item with no question in that language is left out, never shown as its code. A detail given only for this errand (address, birthday, ID number) is only in `popup`, and not asked when the spec has none. With the original booking's number or time known, the other one moves to `optional`. For an ask it is the question or the whole sentence. When that setting is empty or `off`, the kind is unknown, or the spec is not in the list, `checklist` is absent and the other fields are unchanged. If the kind cannot be read because the model cannot be reached, the response is HTTP 503 `model_unreachable` and nothing else is returned. |
| GET | `/calls/api/errands/lines` | Phones and SIMs you can pick. |
| DELETE | `/calls/api/errands/{id}` | Deletes the record. |
| POST | `/calls/api/errands/{id}/cancel` | Cancels one that has not finished. |
| POST | `/calls/api/errands/{id}/schedule` | Changes the time to dial. Body `{scheduled_at}`. You can also send `serial` and `sub_id` to change the phone and SIM, and `abroad_ok`. An errand that is not scheduled returns `not_scheduled`. |
| POST | `/calls/api/errands/{id}/retry` | Calls again. |
| GET | `/calls/api/errands/{id}/live` | Live content during the call. `?after=` is the sequence number of the last line you already have; only later lines come back. Returns `{status, lines, question, watching}`. |
| POST | `/calls/api/errands/{id}/say` | Body `{"text"}`, at most 300 characters. It goes to the AI as typed, and the AI says it in the call's language in its own words. Nothing is sent to a translation service. |

Common `call_code` values: `dialing`, `queued`, `answered`, `no_answer`, `phone_busy` (the phone is busy; it waits at most 10 minutes), `number_busy` (an earlier call to the same number is still ahead; it waits at most 25 minutes), `wrong_sim`, `cancelled`, `redial_wait`, `scheduled`, `time_passed` (an errand on a checklist whose booked time was already over when it was to dial: not dialed, and the result is "needs your decision"; a time with no morning or evening counts only once both readings are over; the time is read on the clock of the place's zone, and when that zone is not known, on the westernmost clock of the number's country).

On a checklist, the result (`outcome`) comes from what the other side confirmed. The summary model checks a `done` once more; if it finds no clear yes with no conditions, the result becomes `need_owner`. If that check gets no answer, the result stays as it was, and `details` says it was not checked. Your address, birth date, ID number and phone number are masked in every text of the result. `result` then also has `checklist_lines` and `warnings`, each left out when empty. Each line is `{item, label, value, status, state}`. `status` is one of `confirmed`, `heard`, `unconfirmed`, `missing`, `decide`, `not_talked`, `declined`, or `refused`. A value given only for this call is masked. `warnings` are `code:item` (`ai_number`, `ai_answered`, `ai_out_of_range`, `role_swap`) and never hold a value. For such an errand, the MCP tool `list_errands` adds `checklist`, a list of `{item, status}`. During the call, `checklist.items` on the errand has each item's `id`, `role`, `need` and `state`. A value given only for this call is `{"set": true}` and its words are empty. The console counts confirmed items from that for the progress line, and does not show those values.

During the call the AI can ask you (`ask_owner`). The question shows in the console only while you have that errand's live view open (a read in the last 6 seconds). A chat that takes commands also receives it. It waits only if one of those two was reached, at most 40 seconds, and at most 5 times on one call. If neither was reached, it counts as not asked, and the AI must not pick an answer itself. A call lasts at most 10 minutes, and starts wrapping up at 9 minutes 30 seconds. 70 seconds with nobody speaking counts as no answer. A voice menu can wait up to another 90 seconds.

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
