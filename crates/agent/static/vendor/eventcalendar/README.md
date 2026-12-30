# EventCalendar 5.24.4

The calendar on the console's Bookings tab (`calls.html`). Files copied
unchanged from the npm package `@event-calendar/build@5.24.4`
(<https://cdn.jsdelivr.net/npm/@event-calendar/build@5.24.4/dist/>); source and
license from <https://github.com/vkurko/calendar> (tag `v5.24.4`). License:
MIT, see `LICENSE`. The source maps are not included.

| File | SHA-256 |
|---|---|
| `event-calendar.min.js` | `fbf06635d8e198c8fc2db92769aecea7d10a4a213961599c6a9921fb87cc5eeb` |
| `event-calendar.min.css` | `80d350fbd06347109904c8405029f4705cf89dbd4836e95a5b804bfce06bfe32` |
| `LICENSE` | `ad1dc2692cd08200e412cd21f1c9c2c7ae877ff52628ce19233672b9a5d5e4cf` |

- Both files are compiled into Bageo and served at
  `/calls/vendor/eventcalendar/<file>`, fetched only when the tab is opened.
  The console's script policy names the script by its hash; the page runs it as
  text.
- The script has no tracking and calls no other site. It can fetch events from
  an address given to it; the console gives it none.
- The calendar's own toolbar is not used, and the page sets its colours.

To update: replace the files from a new release, update this table and
`EVENTCALENDAR_JS_SHA256` / `EVENTCALENDAR_CSS_SHA256` in
`crates/agent/src/calls_http.rs`.
