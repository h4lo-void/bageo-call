# Notices

Copyright (C) 2026 **h4lo-void** (<https://github.com/h4lo-void>).

Bageo is dual-licensed under the **GNU Affero General Public License v3.0 only**
(`AGPL-3.0-only`, verbatim text in [`LICENSE`](LICENSE)) together with the
Section 7 additional terms in [`LICENSING.md`](LICENSING.md), or a separate
written **Commercial License** from **h4lo-void** (see
[`COMMERCIAL_LICENSE.md`](COMMERCIAL_LICENSE.md)). General disclaimers and usage
notices are in [`LEGAL.md`](LEGAL.md).

The parts listed below come under other terms or from other projects.

## Files under other terms

- `crates/agent/data/opencc/*.txt` (`STCharacters.txt`, `STPhrases.txt`,
  `TSCharacters.txt`, `TSPhrases.txt`, `TWVariants.txt`,
  `TWVariantsPhrases.txt`, `TWVariantsRevPhrases.txt`) — unmodified Chinese
  conversion dictionary files from **OpenCC (Open Chinese Convert)** version
  `ver.1.4.2` (<https://github.com/BYVoid/OpenCC/tree/ver.1.4.2>), Copyright
  2010–2026 Carbo Kuo (`BYVoid`) and OpenCC contributors, licensed under the
  **Apache License, Version 2.0** (full text in
  [`LICENSES/Apache-2.0.txt`](LICENSES/Apache-2.0.txt)).
- `android/gradlew`, `android/gradlew.bat`, and
  `android/gradle/wrapper/gradle-wrapper.jar` — **Gradle Wrapper**, Copyright
  Gradle Inc., licensed under the **Apache License, Version 2.0** (full text in
  [`LICENSES/Apache-2.0.txt`](LICENSES/Apache-2.0.txt)).
- `android/magisk/pixelcallai_uplink/META-INF/com/google/android/update-binary`
  — module installer script, `GPL-3.0-only` (Copyright 2022–2024 Andrew
  Gunnerson; see the header of the file). It is a standalone installer script
  run by the root manager when the module zip is flashed; it is not linked into
  the Android app or the Bageo program.
- `assets/ambience_*.wav` — built from CC0 (public-domain) recordings from
  Freesound plus sounds synthesised for this project. Sources are listed in
  [`assets/README.md`](assets/README.md).
- `assets/voices/*/*.wav` — 1,080 prerecorded voice preview and
  "cannot be reached" announcement clips generated for this project with
  `agent make-voice-samples` (see [`assets/README.md`](assets/README.md)).

## Third-party software

The Bageo program is built from Rust crates listed in `Cargo.lock`, and the
**Bageo Status** desktop tray app (`desktop/`) is built with Tauri 2 and Rust
crates listed in `desktop/Cargo.lock`, each distributed under its own
open-source license. The Android app uses AndroidX Core (`Apache-2.0`),
Java-WebSocket (`MIT`), kotlinx.coroutines (`Apache-2.0`) and compile-only
Xposed API stubs (`Apache-2.0`). Bageo Status and the start scripts can download
Android SDK Platform-Tools (`adb`) from Google on request; `adb` is distributed
under Google's own terms and is not part of this repository.

The phone app's page uses **Beer CSS** 5.0.3 (<https://github.com/beercss/beercss>,
Copyright (c) 2021 Beer css!, `MIT`), copied unchanged with its license into
`crates/agent/static/vendor/beercss/`.

The console's Bookings tab uses **EventCalendar** 5.24.4
(<https://github.com/vkurko/calendar>, Copyright (c) 2021 vkurko, `MIT`), copied
unchanged with its license into `crates/agent/static/vendor/eventcalendar/`.

Background sounds the owner uploads are decoded with **Symphonia**
(<https://github.com/pdeljanov/Symphonia>, `MPL-2.0`, used unmodified; its source
is at that address and on crates.io).

The way the Android app adapts to each phone's call audio device (chip-family
settings with a generic fallback, checking what the telephony output lists,
and a stereo track as a fallback) was informed by **gsm2sip**
(<https://github.com/pulpoff/gsm2sip>), Copyright (c) 2026 pulpoff, licensed
under the `MIT` license. No gsm2sip code is included. The playback-position
checks follow approaches from AOSP `libaudioclient` and AndroidX Media3
`AudioTrackPositionTracker`, and reading the device's capabilities before
applying per-chip choices follows Oboe `QuirksManager` (all `Apache-2.0`); no
code from them is included either.

The phone module's root audio helper (`android/roothelper/`) talks to the sound
driver directly, one build per CPU type, as gsm2sip's `tinymix` and `tinypcm`
tools do, and looks for the call-related entries gsm2sip's `check-device.sh`
checks. Its PCM opening steps and start thresholds follow gsm2sip's
`tools/tinypcm` (MIT, Copyright (c) 2026 pulpoff). It is this project's own code; it
includes no gsm2sip code or binaries.
Its one Rust dependency, `libc` (`MIT OR Apache-2.0`), is listed in
`android/roothelper/Cargo.lock`.

## Separate projects by the same author

**cretula** (<https://github.com/cretula/cretula>, crate `cretula` on
crates.io) is another independent project by h4lo-void, with its own
repository, versions and license. It is not part of Bageo. Bageo uses version
`0.1.0` (pinned as `=0.1.0`) only for its read-only data pack format and
reader; the build step of the Bageo program also uses its pack builder. cretula
is licensed under `AGPL-3.0-only`, or under a commercial license from its
copyright holder; its own
[`LICENSE`](https://github.com/cretula/cretula/blob/main/LICENSE) and
[`LICENSING.md`](https://github.com/cretula/cretula/blob/main/LICENSING.md)
govern. The Bageo Commercial License does not include cretula; a commercial
license for it, where needed, is obtained separately from the same copyright
holder. The data inside Bageo's built-in data packs is Bageo's own.

## Trademarks & third-party services

The names **Bageo**, **八哥** and **bageo-call**, together with the project's
visual marks, are reserved identifiers of this project; the open-source license
grants no trademark rights (AGPL-3.0 Section 7(e); see
[`LICENSING.md`](LICENSING.md)).

Bageo talks only to services you choose and configure with your own keys:
Google Gemini for the live voice, optionally another model for summaries, and
the notification services you add. Their terms and prices are strictly between
you and them. This project is not affiliated with or endorsed by Google LLC or
any of those services. "Pixel", "Android" and "Gemini" are trademarks of
Google LLC and are used here solely to identify compatible hardware and APIs.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
