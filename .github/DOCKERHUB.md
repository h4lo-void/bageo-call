![Bageo: your number, answered by AI.](https://cdn.jsdelivr.net/gh/h4lo-void/bageo-call@v2.7.6/docs/images/banner.en.svg)

**An AI phone assistant for the number you already have.** It answers calls, and can place calls for you. You run it yourself: a spare rooted Android phone with your SIM, this container on a computer or NAS that stays on, and your own Gemini key.

[GitHub](https://github.com/h4lo-void/bageo-call) · [Releases](https://github.com/h4lo-void/bageo-call/releases) · [Getting started](https://github.com/h4lo-void/bageo-call/blob/main/docs/en/GETTING_STARTED.md) · [Features](https://github.com/h4lo-void/bageo-call/blob/main/docs/en/FEATURES.md) · [繁體中文](#繁體中文)

## What it does

- **Answers calls.** It lets the phone ring once (3 seconds by default), then picks up in the answer style you chose. It hangs up when the other person says goodbye. You get a summary after every call.
- **Screens sales and scam calls.** With "Keep them talking" on, the AI keeps asking, gives nothing out, and agrees to nothing. "Longest such call" is 30 minutes by default (3 to 360).
- **Places calls for you.** Write what needs doing, with any second choice you'd take. It agrees only to what you wrote, never to a deposit or an extra charge. If it can't be done, the result says why.
- **Answers in the caller's language.** Only languages the voice model officially supports. The console has 9 built in. The phone app has 72. [How many, and Cantonese](https://github.com/h4lo-void/bageo-call/blob/main/docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation).
- **32 notification services.** Telegram, LINE, Discord, email, and more. You can add up to 30 channels. Each message goes to every channel that is on.
- **Passes urgent calls to you.** You choose who can be forwarded to your phone ("Settings" → "How it answers" → "Forward to your phone").
- **Takes appointments.** A caller who wants a time lands under "To do". You accept or decline, and Bageo texts or calls them back. Off by default: set "Appointments" under "Settings" → "Summary & calendar".
- **Your data stays on your disk.** Recordings, transcripts and settings are plain files in this container's volume. Backups can run on a schedule, and can be encrypted. There is no account with us.

![Live call screen with the transcript](https://cdn.jsdelivr.net/gh/h4lo-void/bageo-call@v2.7.6/docs/images/readme/en-live-call.webp)

![A scammer calls and Bageo keeps them talking without giving out any details.](https://cdn.jsdelivr.net/gh/h4lo-void/bageo-call@v2.7.6/docs/images/scene-stall.en.svg)

![An AI errand: Bageo places the call, and checks with you before it agrees.](https://cdn.jsdelivr.net/gh/h4lo-void/bageo-call@v2.7.6/docs/images/scene-errand.en.svg)

## Why Bageo

| | AI phone services on SIP trunks or virtual numbers | Bageo |
|---|---|---|
| **Number** | A number from the service, or your calls forwarded to it | The number you already have. Outgoing calls show it too. |
| **Cost** | A subscription or a per-minute rate | No platform fee. You pay Google for Gemini and your carrier for the SIM. |
| **Your data** | On the service's servers | Plain files on your own disk |
| **The catch** | Sign up and go | You need a spare rooted Android phone and a computer that stays on |

## How it works

![How Bageo works: the caller reaches your spare phone; the phone passes the call audio over Wi-Fi to Bageo, which talks to Gemini Live. Recordings stay on your disk and notifications go to your chat apps.](https://cdn.jsdelivr.net/gh/h4lo-void/bageo-call@v2.7.6/docs/images/how-it-works.en.svg)

The phone carries the call. Everything else runs in this container.

**Install only one phone module.** Installing one removes the other at the next reboot. Do not unzip the zip, and do not install the `base.apk` inside it as a normal app. [How to install](https://github.com/h4lo-void/bageo-call#how-to-install).

| Install file | Use it when |
|---|---|
| `bageo-phone-module-<version>.zip` | This container, a computer, or a NAS. Module ID `pixelcallai_uplink`. The manager shows **Bageo Uplink (for Bageo on a computer)**. |
| `bageo-phone-standalone-<version>.zip` | No computer. All of Bageo runs on that phone. Module ID `bageo_ai_call_agent`. The manager shows **Bageo AI Call Agent**. |

## What you need

1. **A spare Android phone** with your SIM, Android 10 or newer, rooted with Magisk or KernelSU. Tried on a real device: Google Pixel (7, 7a, 8, 9) and the MediaTek Redmi K60 Ultra. Other rooted phones have not been tested. Phones with a Samsung Exynos chip mostly do not work.
2. **A Gemini API key** from [Google AI Studio](https://aistudio.google.com/apikey). Google bills per use.
3. **A computer or NAS that stays on** and runs Docker, on the same network as the phone.

## Quick start

```bash
docker run -d --name bageo-call --restart unless-stopped \
  -p 8787:8787 \
  -e CALLS_UI_TOKEN=choose-a-console-password \
  -e DEVICE_TOKEN=choose-a-phone-password \
  -e PUBLIC_URL=http://192.168.1.20:8787 \
  -e TZ=Asia/Taipei \
  -v calls_data:/data/calls \
  bageo/bageo-call:latest
```

`TZ=Asia/Taipei` is an example. On a Linux host, leave `TZ` unset and mount `/etc/localtime` read-only if you want the host's zone. `CALLS_RETENTION_DAYS` defaults to 15 when unset. The same image is also `ghcr.io/h4lo-void/bageo-call:latest`.

1. Open `http://<this host>:8787/` and type the `CALLS_UI_TOKEN` value as the password.
2. Open "Settings" → "Basics". Fill in "Gemini API key", "Your name" and "Language".
3. Pair the phone by IP address. A container cannot see USB.
   1. Open "System". Under "Pair a phone by IP address", press "Get a pairing code". The code is good for 10 minutes, and works once.
   2. In the Bageo app, tap "Connect by IP address". Enter this host's address and the code, for example `192.168.1.20:8787`.
   3. Only port 8787 is needed. If you publish another host port (`-p 9000:8787`), type that port in the app. The phone and this host must be on the same network.
4. Call this number from another phone.

Pairing with a code keeps the connection encrypted. An unencrypted `ws://<this host>:8787/ws?token=<DEVICE_TOKEN>` typed by hand is refused. `-e PHONE_WIFI_ALLOW_PLAIN=true` allows it again, but then anyone on your network can read that password and connect as your phone.

Or with Docker Compose. This snippet uses the ready-made image. In the repo, delete `build:` from `docker-compose.yml`, set `image` to `bageo/bageo-call:latest` (or `ghcr.io/h4lo-void/bageo-call:latest`), then run `docker compose up -d`.

```yaml
services:
  agent:
    image: bageo/bageo-call:latest
    container_name: bageo-call
    restart: unless-stopped
    ports:
      - "8787:8787"
    environment:
      CALLS_UI_TOKEN: choose-a-console-password
      DEVICE_TOKEN: choose-a-phone-password
      PUBLIC_URL: http://192.168.1.20:8787
      TZ: Asia/Taipei
    volumes:
      - calls_data:/data/calls

volumes:
  calls_data:
```

## Settings for the container

| | What it does |
|---|---|
| `CALLS_UI_TOKEN` | The console password. Required. |
| `DEVICE_TOKEN` | Password for a phone that connects without a pairing code, over encrypted `wss://` only. Required. |
| `PUBLIC_URL` | Address used in notification links, for example `http://192.168.1.20:8787`. A container does not fill one in. "Address in notifications" in the console wins if you set it. |
| `TZ` | Time zone for notification times and "today", for example `Asia/Taipei`. Unset means the host's zone. |
| `CALLS_RETENTION_DAYS` | How many days records are kept. Default `15`. |
| `/data/calls` | Volume for settings, call records, recordings and backups. |
| `8787` | Port of the web console and of the phone connection. |

Everything else is set in the web console. Full list: [Settings reference](https://github.com/h4lo-void/bageo-call/blob/main/docs/en/SETTINGS.md).

## Tags

| Tag | Meaning |
|---|---|
| `latest` | The newest release |
| `2.7.6` | Exactly this version. Each release is tagged `X.Y.Z` the same way. |

Every tag has `linux/amd64` and `linux/arm64`. The same images are on `ghcr.io/h4lo-void/bageo-call`.

## Good to know

- A container cannot see a phone on USB, so the phone pairs by IP address and then stays on Wi-Fi.
- `http://bageo.local/` does not work inside a container. Use the host's IP address.
- Windows, macOS and Linux all have a download on [Releases](https://github.com/h4lo-void/bageo-call/releases). On a desktop, that download is easier, and USB works too.
- Recording calls, and letting an AI talk for you, is regulated differently from place to place. Read [Use it responsibly](https://github.com/h4lo-void/bageo-call#use-it-responsibly) before you start.

## License

[AGPL-3.0-only](https://github.com/h4lo-void/bageo-call/blob/main/LICENSE). A [commercial license](https://github.com/h4lo-void/bageo-call/blob/main/COMMERCIAL_LICENSE.md) is also available.

## 繁體中文

![Bageo：你的門號，由 AI 接聽。](https://cdn.jsdelivr.net/gh/h4lo-void/bageo-call@v2.7.6/docs/images/banner.zh-TW.svg)

**用你原本的門號，讓 AI 接電話，也可以替你打。** 自己架設、開放原始碼：一支已 root、插著你 SIM 卡的備用 Android 手機，這個容器跑在一直開著的電腦或 NAS 上，再加上你自己的 Gemini 金鑰。

- **接電話。** 響一下再接（預設 3 秒），用你選的身分講話。對方說再見才掛。每通都有摘要。
- **擋推銷和詐騙。** 「陪他聊、拖時間」開著時，AI 會一直問、不給資料、不答應任何事。「這類電話最長」預設 30 分鐘。
- **AI 代打。** 寫清楚要辦的事，能接受的備案也寫上。它只答應你寫的，訂金和加錢都不答應。沒辦成，結果會寫原因。
- **照對方的語言回。** 只用語音模型官方支援的語言。控制台內建 9 種，手機 App 內建 72 種。
- **32 種通知管道。** 掛斷後送摘要。最多可加 30 個管道。
- **急事轉給你。** 誰可以轉接由你決定（「設定」→「接聽方式」→「轉接到你的手機」）。
- **幫你收預約。** 想約時間的來電會進「待處理事項」，由你按「同意」或「不同意」，Bageo 再傳簡訊或回電告訴對方。預設關閉，在「設定」→「摘要與行事曆」的「行程預約」打開。
- **資料在你的磁碟上。** 沒有帳號。

![通話中的畫面，有逐字稿。](https://cdn.jsdelivr.net/gh/h4lo-void/bageo-call@v2.7.6/docs/images/readme/zh-TW-live-call.webp)

這個容器要配電腦連動版模組 `bageo-phone-module-<版本>.zip`（模組 ID `pixelcallai_uplink`，管理器顯示 **Bageo Uplink (for Bageo on a computer)**）。

不想用電腦：裝手機獨立版 `bageo-phone-standalone-<版本>.zip`（模組 ID `bageo_ai_call_agent`，管理器顯示 **Bageo AI Call Agent**）。兩個模組只裝一個。裝了其中一個，另一個會在下次重新開機時移除。不要解壓縮，也不要把裡面的 `base.apk` 當一般 App 安裝。見 [怎麼裝](https://github.com/h4lo-void/bageo-call/blob/main/README.zh-TW.md#怎麼裝)。

實測過：Google Pixel（7、7a、8、9）和聯發科的 Redmi K60 Ultra。其他已 root 的手機沒測過。需要 Android 10 或更新，並用 Magisk 或 KernelSU root。

```bash
docker run -d --name bageo-call --restart unless-stopped \
  -p 8787:8787 \
  -e CALLS_UI_TOKEN=自己設的控制台密碼 \
  -e DEVICE_TOKEN=自己設的手機連線密碼 \
  -e PUBLIC_URL=http://192.168.1.20:8787 \
  -e TZ=Asia/Taipei \
  -v calls_data:/data/calls \
  bageo/bageo-call:latest
```

打開 `http://<這台主機>:8787/`，把 `CALLS_UI_TOKEN` 的值當密碼。到「設定」→「基本設定」，填「Gemini API 金鑰」、「你的名字」和「語言」。Compose 的服務名稱是 `agent`，資料卷是 `calls_data`，見上面英文段。

用 IP 位址配對（容器看不到 USB）：

1. 打開「系統」，在「用 IP 位址配對手機」按「產生配對碼」。配對碼 10 分鐘內有效，而且只能用一次。
2. 手機的 Bageo App 點「用 IP 位址連線」，輸入這台主機的位址和配對碼，例如 `192.168.1.20:8787`。
3. 只要開 8787。換成別的主機埠（`-p 9000:8787`）時，手機填你對外開的那個埠。手機和主機要在同一個網路。手動填未加密的 `ws://<這台主機>:8787/ws?token=<DEVICE_TOKEN>` 會被拒絕。加 `-e PHONE_WIFI_ALLOW_PLAIN=true` 可以再打開，但同一個網路上的人都能看到這組密碼。

Windows、macOS、Linux 都有 [Releases](https://github.com/h4lo-void/bageo-call/releases) 下載檔。桌機用下載檔比較方便，USB 也能用。容器裡不能用 `bageo.local`，請用主機的 IP。

標籤：`latest` 是最新版，`2.7.6` 是這個版本。每個版本都是 `X.Y.Z`。平台是 `linux/amd64` 和 `linux/arm64`。

完整說明：[中文 README](https://github.com/h4lo-void/bageo-call/blob/main/README.zh-TW.md) · [開始使用](https://github.com/h4lo-void/bageo-call/blob/main/docs/zh-TW/GETTING_STARTED.md)

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
