<p align="center">
  <img src="docs/images/banner.zh-CN.svg" width="900" alt="Bageo（八哥）：你的手机号，AI 帮你接。">
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-TW.md">繁體中文</a> · <strong>简体中文</strong> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.de.md">Deutsch</a> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.6"><img src="https://img.shields.io/badge/release-v2.7.6-brightgreen.svg" alt="Release v2.7.6"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="许可：AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/商业授权-双重授权-gold.svg" alt="提供商业授权"></a>
</p>

Bageo 用你自己的手机号接电话，也可以替你打电话。自己部署、开源。需要一台已 root、插着你 SIM 卡的 Android 手机，和你自己的 Gemini 密钥。名字取自八哥：一种会学身边的人说话的鸟。

## 能做什么

- **接电话。** 响一下再接，用你选的接听身份说话。对方说再见才挂。
- **拦住推销和诈骗。** “陪他聊、拖时间”开着时，AI 会一直问、不透露信息、不答应任何事。
- **AI 代打。** 写清楚要办的事，能接受的备选也写上，比如“七点，没位子的话八点也行”。它只答应你写的，订金和加钱都不答应，通话中不会问你。没办成，结果会写明原因。
- **按对方的语言回。** 只使用语音模型官方支持的语言。有几种、粤语怎么选，见[功能总览](docs/zh-CN/FEATURES.md#九种语言双卡逐字稿附翻译)。

每一项怎么设：[功能总览](docs/zh-CN/FEATURES.md)。

## 怎么装

两种做法，手机模块只装一个。装了其中一个，另一个会在下次重启时移除。不要解压 zip，也不要把里面的 `base.apk` 当普通 App 安装。

**电脑加一台手机。** 到 [Releases](https://github.com/h4lo-void/bageo-call/releases) 下载：

| 系统 | 文件 |
|---|---|
| Windows | `bageo-call-<版本>-windows-x64-setup.exe` |
| macOS（Apple 芯片） | `bageo-call-<版本>-macos-arm64.dmg` |
| macOS（Intel） | `bageo-call-<版本>-macos-x64.dmg` |
| Linux（x64） | `bageo-call-<版本>-linux-x64.tar.gz` |
| Linux（ARM64） | `bageo-call-<版本>-linux-arm64.tar.gz` |

手机用 KernelSU 或 Magisk 安装 `bageo-phone-module-<版本>.zip`（模块 ID `pixelcallai_uplink`）。也可以用现成镜像 `bageo/bageo-call` 或 `ghcr.io/h4lo-void/bageo-call`，手机改用 IP 配对。见[开始使用](docs/zh-CN/GETTING_STARTED.md#用-docker)。

**手机独立版。** 整个 Bageo 在这台已 root 的 Android 手机上运行，不另外需要一台电脑。同样用 KernelSU 或 Magisk 安装 `bageo-phone-standalone-<版本>.zip`（模块 ID `bageo_ai_call_agent`，管理器显示 Bageo AI Call Agent）。[完整介绍](store/kernelsu/README.md)。

## 快速开始

手机已经 root 的话，从下载到第一通电话，照这五步。卡住了看[开始使用](docs/zh-CN/GETTING_STARTED.md)。

1. 安装并打开 Bageo。Windows 点“Bageo”快捷方式。macOS 把 Bageo 拖进“应用程序”再打开。Linux 解压后运行 `./start.sh`。要在后台运行：`./start.sh --install-service`。控制台在 <http://localhost:8787/>；设好密码后，同一个 Wi-Fi 也能用 <http://bageo.local/>。
2. 在“设置 → 基本设置”填写“Gemini API 密钥”、“你的名字”和“语言”。密钥到 [Google AI Studio](https://aistudio.google.com/apikey) 申请。额度说明见[开始使用](docs/zh-CN/GETTING_STARTED.md#1-需要准备什么)。
3. 选声音。菜单只列几个当地推荐的，其他用搜索框找。有现成的按“试听”；还没有的按“制作试听”。见[功能总览](docs/zh-CN/FEATURES.md#声音)。
4. 在手机安装上面的模块，重启，打开 Bageo App，把设置步骤做完，再接上 USB。
5. 用另一台手机拨这个号码。

## 文档

| | |
|---|---|
| **上手** | [开始使用](docs/zh-CN/GETTING_STARTED.md) · [手机设置](docs/zh-CN/PHONE.md) · [故障排查](docs/zh-CN/TROUBLESHOOTING.md) |
| **使用** | [功能总览](docs/zh-CN/FEATURES.md) · [聊天室指令](docs/zh-CN/CHAT_COMMANDS.md) · [编写提示词](docs/zh-CN/PROMPTS.md) · [设置参考](docs/zh-CN/SETTINGS.md) · [通知](docs/zh-CN/NOTIFICATIONS.md) |
| **深入** | [架构](docs/zh-CN/ARCHITECTURE.md) · [API](docs/zh-CN/API.md) · [MCP](docs/zh-CN/MCP.md) · [发展蓝图](docs/zh-CN/ROADMAP.md) · [更新记录](CHANGELOG.md) · [`android/`（英文）](android/README.md) · [`tools/sms_forward/`（英文）](tools/sms_forward/README.md) |
| **法律** | [隐私、安全与法律](docs/zh-CN/PRIVACY_AND_LEGAL.md) · [法律免责声明](LEGAL.md) · [商业授权](COMMERCIAL_LICENSE.md) · [授权说明](LICENSING.md) |

## 常见问题

**SIM 可以留在主力手机吗？** 可以。把没接到的来电转到备用机的号码：主力手机先响，没接的才交给 AI。这时 AI 代打和回拨显示的是备用机的号码。这是运营商的呼叫转移，不是控制台里的开关。

**一定要 root 吗？iPhone 可以用吗？** 一定要。Android 只允许有特权的系统 App 把声音送进通话。iPhone 不行。能用的机型见[支持哪些手机](docs/zh-CN/PHONE.md#支持哪些手机)。

**可以离线、不用 Google 吗？** 不行。通话走 Gemini Live，需要网络和密钥。见[发展蓝图](docs/zh-CN/ROADMAP.md)。

**让 AI 接电话合法吗？** 要看你和对方在哪里。“AI 助理”一开口就表明是 AI；“本人”以你的身份说话。先读[隐私、安全与法律](docs/zh-CN/PRIVACY_AND_LEGAL.md)。

更多问题：[故障排查](docs/zh-CN/TROUBLESHOOTING.md#常见问题)。

## 请负责任地使用

- 通话录音、表明是 AI、自动拨出，各地规定不同。开始前先查你和对方所在地。
- AI 不答应付款、合同、密码或验证码。摘要和代打结果请看过。
- AI 代打不会拨紧急电话。
- Root 可能让保修失效。请用备用手机。

## 许可

本项目采用双重许可（© 2026 h4lo-void，见 [LICENSING.md](LICENSING.md)）：

- 社区使用：[AGPL-3.0-only](LICENSE)。修改版若供他人经网络或电话线路使用，须公开对应的源代码。
- 不想按 AGPL 开源：见 [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md)。

软件按现状提供，不附担保。作者不代管任何服务，也不会把你的通话传回作者。使用前请读 [LEGAL.md](LEGAL.md)。第三方许可见 [NOTICE.md](NOTICE.md)。读取数据包用的 [cretula](https://github.com/cretula/cretula) 是同一作者的另一个项目，许可分开，不属于 Bageo。本项目与 Google LLC 无关；Pixel、Android 与 Gemini 为 Google LLC 的商标。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
