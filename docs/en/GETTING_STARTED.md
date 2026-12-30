# Getting started

From the download to the first call the AI answers on your number. The detail is in other documents. This page only says what to do.

1. [What you need](#1-what-you-need)
2. [Install Bageo and start it](#2-install-bageo-and-start-it)
3. [Fill in the basics](#3-fill-in-the-basics)
4. [Prepare the phone](#4-prepare-the-phone)
5. [Make the first test call](#5-make-the-first-test-call)
6. [Set up notifications](#6-set-up-notifications)
7. [Contacts, appointments and AI errands](#7-contacts-appointments-and-ai-errands)
8. [Leave it running](#8-leave-it-running)

## 1. What you need

| | |
|---|---|
| **A spare Android phone** | Rooted with Magisk or KernelSU, with a SIM that can take calls. Models that work are in [Which phones work](PHONE.md#which-phones-work). This guide does not teach rooting. Unlocking the bootloader wipes the phone. |
| **A computer, or the phone-only edition instead** | Windows, macOS or Linux, left on while you want calls answered. If you do not want a computer on: install `bageo-phone-standalone-<version>.zip`. See [Phone-only edition](#phone-only-edition) below. |
| **A Gemini API key** | Create one at <https://aistudio.google.com/apikey> and copy it. Calls, summaries and reading pictures in contacts all use this key. Google sets the allowance, and it can change. If you go over it, or switch to a paid plan, Google bills you. Bageo has no spending-cap setting of its own. To set a cap, set a budget in your Google account. |

## 2. Install Bageo and start it

Run only one Bageo on the computer. It talks to the phone and to Gemini, and it serves the console. You do not need a separate database.

### Download a release

1. On [Releases](https://github.com/h4lo-void/bageo-call/releases), download:

   | System | File |
   |---|---|
   | Windows | `bageo-call-<version>-windows-x64-setup.exe` |
   | macOS (Apple silicon) | `bageo-call-<version>-macos-arm64.dmg` |
   | macOS (Intel) | `bageo-call-<version>-macos-x64.dmg` |
   | Linux (x64) | `bageo-call-<version>-linux-x64.tar.gz` |
   | Linux (ARM64) | `bageo-call-<version>-linux-arm64.tar.gz` |

2. Install and start:
   - **Windows:** run the installer. It does not need an administrator. It installs to `%LOCALAPPDATA%\Programs\Bageo`. Then open Bageo. If Windows says it protected your PC, choose More info, then Run anyway.
   - **macOS:** open the `.dmg`, drag Bageo into Applications, then open it. Data is in `~/Library/Application Support/Bageo`. If it says the developer cannot be verified: in Finder, right-click Bageo and choose Open.
   - **Linux:** unpack, then run `./start.sh`. The ARM64 file is for a Raspberry Pi or an ARM NAS. To run in the background: `./start.sh --install-service`.
3. On Windows and macOS the icon stays in the system tray or the menu bar. It stops only when you choose *Quit Bageo* in the icon menu. See [Status in the system tray or menu bar](#status-in-the-system-tray-or-menu-bar).
4. The first time, set a console password. Before you open it from another device, set the password on the computer that runs Bageo. If you start it some way other than the icon, you also enter a setup code, in `console-setup-code.txt` in the data folder (the start-up log names the folder). After that, this computer uses <http://localhost:8787/>, and the same Wi-Fi uses <http://bageo.local/>. If Windows asks about the firewall, choose private networks. If you are upgrading from an older version and you use the [SMS forwarder](../../tools/sms_forward/README.md), put this password in `AGENT_TOKEN`, or forwarding stops.
5. A USB connection needs `adb`. If it is not installed, click the icon and press *Download*.

To see the text at start-up: on Windows, `start.cmd -Console`. On Linux, `./start.sh --console`. Leave that window open. Closing it stops Bageo.

### From source

```text
git clone https://github.com/h4lo-void/bageo-call.git
cd bageo-call
./start.sh
```

On Windows, use `.\start.cmd`. Install [Rust](https://rustup.rs) first. After you pull new code, add `--build` (PowerShell: `-Build`) to build again.

### With Docker

```text
cp .env.example .env
docker compose up -d --build
```

In `.env` you must set `CALLS_UI_TOKEN` (the console password) and `DEVICE_TOKEN` (for the phone connection). If you do not want to build it yourself: delete `build: .` from `docker-compose.yml`, change `image` to `bageo/bageo-call:latest` (or `ghcr.io/h4lo-void/bageo-call:latest`), then run `docker compose up -d`. amd64 and arm64 are both supported.

The console is at `http://<host>:8787/`. The phone is not plugged in over USB:

1. In the console, open *System*. Under *Pair a phone by IP address*, press *Get a pairing code*.
2. In the Bageo app on the phone, tap *Connect by IP address*, and enter the host IP (for example `192.168.1.20`) and the pairing code. The code is good for 10 minutes.

The phone and the host must be on the same network. Filling in an unencrypted `ws://…?token=` by hand is refused. For links in notifications to open, set `PUBLIC_URL` in `.env` (for example `http://192.168.1.20:8787`). `bageo.local` does not work inside the container. The rest is in the [settings reference](SETTINGS.md#records-network-and-password).

### Phone-only edition

The whole of Bageo runs on a rooted Android phone. You do not need a separate computer. With KernelSU or Magisk, install `bageo-phone-standalone-<version>.zip` (module ID `bageo_ai_call_agent`), then restart. Do not unpack it, and do not install `base.apk` as an ordinary app. Install only one of this and the computer edition's `bageo-phone-module-<version>.zip`. The steps are in [store/kernelsu/README.md](../../store/kernelsu/README.md).

### Where the data lives

| Where | What |
|---|---|
| `data/calls/` in the folder you started the program from | Calls, recordings, transcripts, contacts, to-dos, AI errands |
| Docker's `/data/calls` | The same |
| The macOS app's `~/Library/Application Support/Bageo` | Calls, recordings, settings |

Settings, including API keys, are changed in the console and stored on this computer. You can export them with *Backup & restore*. See the [settings reference](SETTINGS.md).

## 3. Fill in the basics

Open *Settings → Basics*.

1. **Language:** the language the AI speaks to callers. The console's own language is the switch in the page header.
2. **Your name:** what callers call you, for example "Sam".
3. **Answer style:** *AI assistant* says it is your AI assistant. *As me* speaks as you, and does not agree to anything for you. Before you choose *As me*, read [Privacy, security and the law](PRIVACY_AND_LEGAL.md).
4. **Gemini API key:** paste it and save.
5. **Region:** the place whose way of speaking and everyday habits the AI follows. Leave *Decide from the phone number* and it follows the phone's number. When the language is Traditional Chinese, the region list ends with *Hong Kong / Macau (Cantonese)*. How many languages there are, and how to choose Cantonese, is in the [feature overview](FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation).

*Live model* is under *Settings → Advanced → How it answers*. You rarely need to change it. An old name is changed over automatically. See [Troubleshooting](TROUBLESHOOTING.md). The voice menu lists only a few recommended for the place. Find others with the search box. If a preview is ready, press *Preview*. If it is not, press *Make a preview*. See the [feature overview](FEATURES.md#voices).

*About you* has *Other names callers use for you*. *Settings → Advanced → Basics* has *Language of notifications and summaries*. After you save, *Is everything ready?* on the *System* page lists what is still missing.

## 4. Prepare the phone

The full steps, and how to put the phone back, are in [Phone setup](PHONE.md).

1. Install `bageo-phone-module-<version>.zip` in Magisk or KernelSU, then restart. This is the one that works with a computer (module ID `pixelcallai_uplink`). The phone-only edition is a different file. Install only one of the two.
2. Open the Bageo app and finish *Setup steps*: permissions, the default phone app, call screening, Do Not Disturb, battery optimisation. The app itself does not need root.
3. Turn on USB debugging, plug in the computer, and tap Allow on "Allow USB debugging?".
4. When *System → Phones* shows *Ready for calls*, you are done.

You can unplug after that. On the same network, the phone switches to Wi-Fi. See [Phone setup → Wi-Fi](PHONE.md#wi-fi).

From here, this phone is for taking calls: it does not ring out loud, and during a call the microphone and speaker are muted. To answer yourself for a while, switch to a [normal phone](PHONE.md#normal-phone-mode) on *System → Phones* or in the app. You can switch back so the AI answers again at any time.

## 5. Make the first test call

From another phone, dial this one's number.

1. By default it rings for 3 seconds, then answers (*Ring before answering*. 0 answers at once. The longest is 8 seconds). During that time the AI gets its first line ready.
2. After it answers, talk to it, then say goodbye.
3. A few seconds later, *Calls* has the recording, the transcript and the summary for this call.

Call again, and pretend to be selling something. *Keep them talking* is on by default. If nobody answers, see [Troubleshooting](TROUBLESHOOTING.md). The *System* page usually says which piece is missing.

## 6. Set up notifications

Go to *Settings → Notifications*, pick a service, press *Add channel*, then *Send test*. You can add several. Each message goes to all of them. There are 32. How to fill in each service is in [Notifications](NOTIFICATIONS.md).

Links in notifications use `http://bageo.local/` by default. Before you tap one on a phone, set a console password. Fill in *Address in notifications* only if you use a VPN, a reverse proxy or Docker.

## 7. Contacts, appointments and AI errands

Answering calls does not need these. The full description is in the [feature overview](FEATURES.md).

- **Contacts:** *Contacts → Import*. Each person can be a contact, on the whitelist, on the blacklist, or on the stall list.
- **Appointments:** under *Settings → Summary & calendar*, change *Booking calls* to *Take a note and ask me*. If someone wants to set a time, the AI takes it down without agreeing. Under *To do*, press *Accept* or *Decline*. To have the AI check free times during the call, pick *AI books from this computer's calendar* instead. The standalone phone app can also *Check phone calendar* under *Settings → Appointments & calendar*; see [Settings](SETTINGS.md#summary--calendar).
- **AI errands:** open *Errands* and fill in *Who to call* and *What to take care of*. Choose the style and press *Start the call*. *Check before calling* shows what it will do. On an errand, the AI agrees only to what you wrote, second choices included. It turns down a deposit, an extra charge or anything else you did not write, and does not ask you during the call. If it can't be done, the result says why and what the other side offered. Change the task and call again. A number with no `+` is read in the country of the SIM this errand dials from. If that SIM is not known, it is your country.

## 8. Leave it running

Bageo answers only while it is running. Keep the phone on a charger.

- **Windows / macOS:** click the icon, open *Settings*, turn on *Start when I log in*, and keep the computer from sleeping.
- **Linux:** `./start.sh --install-service` runs it in the background and starts it when you log in. Run `loginctl enable-linger` once so it also starts at boot when you are not logged in. `./start.sh --remove-service` removes it. Logs: `journalctl --user -u bageo`. If you unpack a new version into another folder, run `./start.sh --install-service` again from there. If `adb devices` says `no permissions`, see [Troubleshooting](TROUBLESHOOTING.md).
- **Docker:** `restart: unless-stopped` in `docker-compose.yml` brings it back after a restart.

### Status in the system tray or menu bar

On Windows and macOS the icon is **Bageo Status**. Green means fine. Yellow means something needs a look. Red means it cannot reach Bageo, or no phone is connected. Click the icon to open the console. *Quit Bageo* in the menu stops the program and the icon.

*Settings* on the icon can take an address, the console password, *Start when I log in*, and whether an incoming call, a text or a call summary should pop up a notification. The call-summary notification is on by default.

## What next

- Make it talk like you: [Writing prompts](PROMPTS.md)
- Everything you can change: [Settings reference](SETTINGS.md)
- How it works inside: [Architecture](ARCHITECTURE.md)

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
