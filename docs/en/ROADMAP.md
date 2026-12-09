# Roadmap

This is not a full to-do list. Below are only two things that show up in the program and are not done yet. There is no schedule, and neither is a promise. What already works is in the [feature overview](FEATURES.md).

## Not yet

**Calls cannot be switched to a voice model that runs entirely on your own computer.** Calls go through Gemini Live. The default model is `gemini-4-live`, and it needs a network connection and your key. If `WHISPER_URL` is set, it is used only to transcribe recordings that are already saved. If it is not set, Bageo uses the call's own transcript. The summary can use another service. See [Summary & calendar](SETTINGS.md#summary--calendar).

**Release files are not notarised by Apple, and they are not signed for Windows.** The release process does not include either step. The first time macOS says it cannot verify the developer, right-click Bageo in Finder and choose Open. See [Troubleshooting](TROUBLESHOOTING.md).

Pull requests are welcome. See [CONTRIBUTING.md](../../CONTRIBUTING.md).

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
