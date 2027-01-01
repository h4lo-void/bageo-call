<p align="center">
  <img src="docs/images/banner.en.svg" width="900" alt="Bageo: your number, answered by AI.">
</p>

<p align="center">
  <strong>English</strong> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.de.md">Deutsch</a> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.7"><img src="https://img.shields.io/badge/release-v2.7.7-brightgreen.svg" alt="Release v2.7.7"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="License: AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/commercial-dual%20license-gold.svg" alt="Commercial license available"></a>
</p>

Bageo answers calls on your own number, and can place calls for you. Self-hosted and open source. You need a rooted Android phone with your SIM in it, and your own Gemini key. The name comes from the crested myna (八哥, bāgē), a bird that picks up how the people around it talk.

## Screenshots

<table>
  <tr>
    <td align="center"><img src="docs/images/readme/en-quick-card.webp" width="200" alt="Call card showing the pizza driver’s message and the option to take over"><br>Peek from the status bar</td>
    <td align="center"><img src="docs/images/readme/en-live-call.webp" width="200" alt="The driver says the pizza is at the door. The AI will let Lee know."><br>Follow the call live</td>
    <td align="center"><img src="docs/images/readme/en-incoming-ring.webp" width="200" alt="Incoming call with a note from the driver’s last call"><br>Decline, let AI answer, or pick up</td>
    <td align="center"><img src="docs/images/readme/en-notifications.webp" width="200" alt="Notification settings for calls, scam alerts and summaries"><br>Choose how to get notified</td>
  </tr>
</table>

<p align="center">
  <img src="docs/images/readme/en-live-call-landscape.webp" width="800" alt="Call controls beside the live transcript of the pizza delivery call"><br>
  Follow the call in landscape
</p>

## What it does

- **Answers calls.** It lets the phone ring once, then picks up in the answer style you chose. It hangs up when the other person says goodbye.
- **Screens sales and scam calls.** With "Keep them talking" on, the AI keeps asking, gives nothing out, and agrees to nothing.
- **Places calls for you.** Write down what needs doing, with any second choice you'd take, such as "7 pm, or 8 if 7 is full". It agrees only to what you wrote, never to a deposit or an extra charge, and does not ask you during the call. If it can't be done, the result says why.
- **Answers in the caller's language.** Only languages the voice model officially supports. For how many, and how to choose Cantonese, see [Features](docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation).

How to set up each one: [Features](docs/en/FEATURES.md).

## How to install

Two ways. Install only one phone module. Installing one removes the other at the next reboot. Do not unzip the zip, and do not install the `base.apk` inside it as a normal app.

**A computer and a phone.** Download from [Releases](https://github.com/h4lo-void/bageo-call/releases):

| System | File |
|---|---|
| Windows | `bageo-call-<version>-windows-x64-setup.exe` |
| macOS (Apple silicon) | `bageo-call-<version>-macos-arm64.dmg` |
| macOS (Intel) | `bageo-call-<version>-macos-x64.dmg` |
| Linux (x64) | `bageo-call-<version>-linux-x64.tar.gz` |
| Linux (ARM64) | `bageo-call-<version>-linux-arm64.tar.gz` |

On the phone, install `bageo-phone-module-<version>.zip` with KernelSU or Magisk (module ID `pixelcallai_uplink`). You can also use the image `bageo/bageo-call` or `ghcr.io/h4lo-void/bageo-call`, and pair the phone by IP. See [Getting started](docs/en/GETTING_STARTED.md#with-docker).

**Phone only.** All of Bageo runs on that rooted Android phone. You do not need another computer. Install `bageo-phone-standalone-<version>.zip` with KernelSU or Magisk the same way (module ID `bageo_ai_call_agent`; the manager shows Bageo AI Call Agent). [Full introduction](store/kernelsu/README.md).

## Quick start

If the phone is already rooted, these five steps go from the download to the first call. If you get stuck, see [Getting started](docs/en/GETTING_STARTED.md).

1. Install Bageo and open it. On Windows, click the "Bageo" shortcut. On macOS, drag Bageo into Applications, then open it. On Linux, unpack it and run `./start.sh`. To run it in the background: `./start.sh --install-service`. The console is at <http://localhost:8787/>. After you set a password, the same Wi-Fi can also open <http://bageo.local/>.
2. Under "Settings → Basics", fill in "Gemini API key", "Your name" and "Language". Get a key at [Google AI Studio](https://aistudio.google.com/apikey). For the quota, see [Getting started](docs/en/GETTING_STARTED.md#1-what-you-need).
3. Pick a voice. The menu lists only a few local suggestions. Use the search box for the rest. If a preview is ready, press "Preview". If not, press "Make a preview". See [Features](docs/en/FEATURES.md#voices).
4. Install the module above on the phone, reboot, open the Bageo app, finish the setup steps, then connect USB.
5. Call this number from another phone.

## Docs

| | |
|---|---|
| **Start** | [Getting started](docs/en/GETTING_STARTED.md) · [Phone setup](docs/en/PHONE.md) · [Troubleshooting](docs/en/TROUBLESHOOTING.md) |
| **Use** | [Features](docs/en/FEATURES.md) · [Chat commands](docs/en/CHAT_COMMANDS.md) · [Writing prompts](docs/en/PROMPTS.md) · [Settings reference](docs/en/SETTINGS.md) · [Notifications](docs/en/NOTIFICATIONS.md) |
| **Go deeper** | [Architecture](docs/en/ARCHITECTURE.md) · [API](docs/en/API.md) · [MCP](docs/en/MCP.md) · [Roadmap](docs/en/ROADMAP.md) · [Changelog](CHANGELOG.md) · [`android/` (English)](android/README.md) · [`tools/sms_forward/` (English)](tools/sms_forward/README.md) |
| **Legal** | [Privacy, safety and the law](docs/en/PRIVACY_AND_LEGAL.md) · [Legal disclaimer](LEGAL.md) · [Commercial license](COMMERCIAL_LICENSE.md) · [Licensing](LICENSING.md) |

## FAQ

**Can the SIM stay in my main phone?** Yes. Forward unanswered calls to the spare phone's number. Your main phone rings first, and only calls you miss go to the AI. Calls the AI places for you, and callbacks, then show the spare phone's number. That is your carrier's call forwarding, not a switch in the console.

**Do I have to root it? Will an iPhone work?** You have to. Android only lets a privileged system app send sound into a call. An iPhone will not. For phones that work, see [Which phones](docs/en/PHONE.md#which-phones-work).

**Can it run offline, without Google?** No. Calls go through Gemini Live. You need a network and a key. See the [Roadmap](docs/en/ROADMAP.md).

**Is it legal to let an AI answer the phone?** It depends on where you are, and where the other person is. "AI assistant" says it is an AI as soon as it speaks. "As me" speaks as you. Read [Privacy, safety and the law](docs/en/PRIVACY_AND_LEGAL.md) first.

More questions: [Troubleshooting](docs/en/TROUBLESHOOTING.md#common-questions).

## Use it responsibly

- Rules on recording calls, telling people it is an AI, and dialing out on its own differ by place. Check where you are, and where the other person is, before you start.
- The AI does not agree to a payment, a contract, a password or a verification code. Read the summaries, and the results of calls it placed.
- Calls it places for you are never emergency calls.
- Rooting can void the warranty. Use a spare phone.

## License

Dual-licensed (© 2026 h4lo-void; see [LICENSING.md](LICENSING.md)):

- Community use: [AGPL-3.0-only](LICENSE). If others use a modified version over a network or a phone line, you must publish the matching source.
- If you do not want to open the source under the AGPL: see [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md).

The software is provided as is, without warranty. The author does not run a service for you, and does not receive your calls. Read [LEGAL.md](LEGAL.md) before use. Third-party notices are in [NOTICE.md](NOTICE.md). [cretula](https://github.com/cretula/cretula), used to read the data packs, is a separate project by the same author, under its own license, and is not part of Bageo. This project is not affiliated with Google LLC. Pixel, Android and Gemini are trademarks of Google LLC.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
