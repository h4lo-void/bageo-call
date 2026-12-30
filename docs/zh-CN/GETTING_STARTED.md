# 开始使用

从下载做到 AI 用你的号码接起第一通电话。细节在别的文档，这里只写要做的事。

1. [需要准备什么](#1-需要准备什么)
2. [安装并启动 Bageo](#2-安装并启动-bageo)
3. [填好基本设置](#3-填好基本设置)
4. [准备手机](#4-准备手机)
5. [打第一通测试电话](#5-打第一通测试电话)
6. [设置通知](#6-设置通知)
7. [联系人、日程预约与 AI 代打](#7-联系人日程预约与-ai-代打)
8. [让它一直开着](#8-让它一直开着)

## 1. 需要准备什么

| | |
|---|---|
| **一部备用 Android 手机** | 已用 Magisk 或 KernelSU root，插着能接电话的 SIM 卡。能用的型号见[支持哪些手机](PHONE.md#支持哪些手机)。这里不教 root。解锁 bootloader 会清空手机。 |
| **一台电脑，或改用手机独立版** | Windows、macOS 或 Linux，要接电话的时段开着。不想开电脑：安装 `bageo-phone-standalone-<版本>.zip`，见下面[手机独立版](#手机独立版)。 |
| **一把 Gemini API 密钥** | 到 <https://aistudio.google.com/apikey> 创建并复制。通话、摘要、联系人里的图片识别都用这把。免费额度由 Google 决定，可能会变；超过额度或改用付费方案时，由 Google 计费。Bageo 自己没有花费上限的设置；想设上限，到 Google 账户里设预算。 |

## 2. 安装并启动 Bageo

电脑上只跑一个 Bageo。它跟手机和 Gemini 沟通，也提供控制台。不需要另外装数据库。

### 下载发行版

1. 到 [Releases](https://github.com/h4lo-void/bageo-call/releases) 下载：

   | 系统 | 文件 |
   |---|---|
   | Windows | `bageo-call-<版本>-windows-x64-setup.exe` |
   | macOS（Apple 芯片） | `bageo-call-<版本>-macos-arm64.dmg` |
   | macOS（Intel） | `bageo-call-<版本>-macos-x64.dmg` |
   | Linux（x64） | `bageo-call-<版本>-linux-x64.tar.gz` |
   | Linux（ARM64） | `bageo-call-<版本>-linux-arm64.tar.gz` |

2. 安装并启动：
   - **Windows：** 运行安装文件。不需要系统管理员权限，会装到 `%LOCALAPPDATA%\Programs\Bageo`。再点「Bageo」。若出现「Windows 已保护你的电脑」，按「更多信息 → 仍要运行」。
   - **macOS：** 打开 `.dmg`，把 Bageo 拖进「应用程序」，再打开。数据在 `~/Library/Application Support/Bageo`。若说无法验证开发者：在 Finder 对 Bageo 按右键 →「打开」。
   - **Linux：** 解压缩后运行 `./start.sh`。ARM64 那一包给树莓派或 ARM NAS。要在后台运行：`./start.sh --install-service`。
3. Windows 和 macOS 的图标会留在系统托盘或菜单栏。在图标菜单按「退出 Bageo」才会停。见[在系统托盘或菜单栏看状态](#在系统托盘或菜单栏看状态)。
4. 第一次要设控制台密码。从别的设备打开之前，先在跑 Bageo 的这台电脑上设好。用图标以外的方式启动时，还要输入设置码，在文件夹的 `console-setup-code.txt`（启动记录会写出文件夹位置）。设好后，这台电脑用 <http://localhost:8787/>，同一个 Wi-Fi 用 <http://bageo.local/>。Windows 若问防火墙，选「专用网络」。从旧版升级、又有用[短信转发](../../tools/sms_forward/README.md)的，要把这组密码填进 `AGENT_TOKEN`，否则转发会停。
5. USB 连接需要 `adb`。没装的话，点图标后按「下载」。

想看启动时的文本：Windows 用 `start.cmd -Console`，Linux 用 `./start.sh --console`。那个窗口要留着，关掉 Bageo 就停了。

### 从源代码

```text
git clone https://github.com/h4lo-void/bageo-call.git
cd bageo-call
./start.sh
```

Windows 用 `.\start.cmd`。先装好 [Rust](https://rustup.rs)。拉了新代码之后，加 `--build`（PowerShell：`-Build`）再构建一次。

### 用 Docker

```text
cp .env.example .env
docker compose up -d --build
```

`.env` 里一定要设 `CALLS_UI_TOKEN`（控制台密码）和 `DEVICE_TOKEN`（手机连接用）。不想自己构建：把 `docker-compose.yml` 的 `build: .` 删掉，`image` 改成 `bageo/bageo-call:latest`（或 `ghcr.io/h4lo-void/bageo-call:latest`），再运行 `docker compose up -d`。支持 amd64 和 arm64。

控制台在 `http://<主机>:8787/`。手机不插 USB：

1. 控制台打开「系统」，在「用 IP 地址配对手机」按「生成配对码」。
2. 手机的 Bageo App 点「用 IP 地址连接」，输入主机 IP（例如 `192.168.1.20`）和配对码。配对码 10 分钟内有效。

手机和主机要在同一个网络。手动填未加密的 `ws://…?token=` 会被拒绝。通知里的链接要能开，请在 `.env` 设 `PUBLIC_URL`（例如 `http://192.168.1.20:8787`）。容器里不能用 `bageo.local`。其余见[设置参考](SETTINGS.md#记录网络与密码)。

### 手机独立版

整个 Bageo 在已 root 的 Android 手机上运行，不另外需要一台电脑。用 KernelSU 或 Magisk 安装 `bageo-phone-standalone-<版本>.zip`（模块 ID `bageo_ai_call_agent`），重启。不要解压缩，也不要把 `base.apk` 当一般 App 安装。和电脑用的 `bageo-phone-module-<版本>.zip` 只装一个。步骤见 [store/kernelsu/README.md](../../store/kernelsu/README.md)。

### 数据存在哪里

| 在哪 | 内容 |
|---|---|
| 你启动程序的文件夹里的 `data/calls/` | 通话、录音、逐字稿、联系人、待处理事项、AI 代打 |
| Docker 的 `/data/calls` | 同上 |
| macOS App 的 `~/Library/Application Support/Bageo` | 通话、录音、设置 |

设置（含 API 密钥）在控制台改，存在这台电脑上。可以用「备份与还原」导出。见[设置参考](SETTINGS.md)。

## 3. 填好基本设置

打开「设置 → 基本设置」。

1. **语言**：AI 跟来电者讲话用的语言。控制台自己的语言是页面顶部的切换。
2. **你的名字**：来电的人怎么称呼你，例如「小安」。
3. **接听身份**：「AI 助理」会表明自己是你的 AI 助理。「本人」以你的身份讲话，不会替你答应任何事。选「本人」前先读[隐私、安全与法律](PRIVACY_AND_LEGAL.md)。
4. **Gemini API 密钥**：粘贴并保存。
5. **地区**：AI 照当地的说话方式和生活习惯接电话。留「按号码自动判断」就按手机号码。语言选繁體中文时，地区清单最后有「香港／澳门（粤语）」。语言有几种、粤语怎么选，见[功能总览](FEATURES.md#九种语言双卡逐字稿附翻译)。

「Live 模型」在「设置 → 高级 → 接听方式」，通常不用改。旧名称会自动改掉，见[故障排查](TROUBLESHOOTING.md)。声音菜单只列几个当地推荐的，其他用搜索框找。有现成的按「试听」，还没有的按「制作试听」。见[功能总览](FEATURES.md#声音)。

「关于你」里有「其他人怎么叫你」。「设置 → 高级 → 基本设置」里有「通知和摘要的语言」。保存后，「系统」页的「都准备好了吗？」会列出还缺什么。

## 4. 准备手机

完整步骤与还原方式见[手机设置](PHONE.md)。

1. 把 `bageo-phone-module-<版本>.zip` 装进 Magisk 或 KernelSU，重启。这是配电脑用的（模块 ID `pixelcallai_uplink`）。手机独立版是另一个文件，两个只装一个。
2. 打开 Bageo App，做完「设置步骤」：权限、默认电话应用、来电过滤、勿扰、电池优化。App 本身不需要 root。
3. 打开 USB 调试，接上电脑，在「允许 USB 调试吗？」按允许。
4. 「系统 → 手机」显示「待命中，可以接电话」就可以了。

之后可以拔线：同一个网络时，手机会改走 Wi-Fi。见[手机设置 → Wi-Fi](PHONE.md#wi-fi)。

从这时起，这部手机是接电话专用机：不会响出声，通话时麦克风和喇叭都静音。想暂时自己接，在「系统 → 手机」或 App 里改成[普通手机](PHONE.md#普通手机模式)，随时可以改回 AI 接听。

## 5. 打第一通测试电话

用另一部手机拨这个号码。

1. 默认先响 3 秒再接（「响多久再接」，0 是马上接，最长 8 秒）。这段时间 AI 会先准备好第一句。
2. 接起来之后跟它聊，再说再见。
3. 几秒后，「通话」里会有这通的录音、逐字稿和摘要。

再打一次，假装推销。「陪他聊、拖时间」默认是开的。没人接时看[故障排查](TROUBLESHOOTING.md)，「系统」页通常会写缺了哪一块。

## 6. 设置通知

到「设置 → 通知」，选一个服务，按「添加渠道」，再按「发送测试」。可以加好几个，每则消息会送到全部渠道。共 32 种。各服务怎么填见[通知](NOTIFICATIONS.md)。

通知里的链接默认用 `http://bageo.local/`。用手机点之前，要先设控制台密码。只有走 VPN、反向代理或 Docker 时，才要填「通知里的地址」。

## 7. 联系人、日程预约与 AI 代打

接电话用不到这些。完整说明在[功能总览](FEATURES.md)。

- **联系人：** 「联系人 → 导入」。每个人可以是普通联系人、白名单、黑名单或拖延名单。
- **日程预约：** 「设置 → 摘要与日历」把「来电预约时间」改成「先记下来问我」。对方想约时间时，AI 记下来、不当场答应，你在「待处理事项」按「同意」或「不同意」。想让 AI 在通话中查空档，改选「AI 看电脑日历约时间」。手机独立版也可以在「设置 → 行程预约与日历」选「查手机日历」，见[设置参考](SETTINGS.md#摘要与日历)。
- **AI 代打：** 打开「AI 代打」，填「打给谁」和「要处理的事」。选身份，按「开始打」。「拨出前确认」会显示这通要做什么。代打时，AI 只答应你写的，写了的备选也算。订金、加钱或其他没写的事，一律不答应，通话中也不会问你。没办成时，结果会写明原因和对方提的条件，改好要求再打一次。没有 `+` 的号码，照这通代打用的那张 SIM 的国家来读。没有 SIM 数据时，才用你所在的国家。

## 8. 让它一直开着

Bageo 在跑，才接得到电话。手机请接着充电器。

- **Windows / macOS：** 点图标，在「设置」打开「开机时自动启动」，并避免睡眠。
- **Linux：** `./start.sh --install-service` 会在后台运行，登录时也会自己启动。没登录也要开机就跑，再运行一次 `loginctl enable-linger`。要移除：`./start.sh --remove-service`。记录：`journalctl --user -u bageo`。新版解压到别的文件夹时，在新文件夹再运行一次 `./start.sh --install-service`。`adb devices` 出现 `no permissions` 时，见[故障排查](TROUBLESHOOTING.md)。
- **Docker：** `docker-compose.yml` 的 `restart: unless-stopped` 会在重启后把它带起来。

### 在系统托盘或菜单栏看状态

Windows 和 macOS 的图标叫 **Bageo Status**。绿色是正常，黄色是有地方要留意，红色是连不上 Bageo 或没有手机连接。点图标可以开控制台。右键「退出 Bageo」会停掉程序和图标。

图标的「设置」可以填网址、输入控制台密码、打开「开机时自动启动」，以及选择来电、短信、通话摘要要不要跳出通知。通话摘要通知默认打开。

## 接下来

- 让它讲话像你：[撰写提示词](PROMPTS.md)
- 所有可以调的项目：[设置参考](SETTINGS.md)
- 内部怎么运作：[架构](ARCHITECTURE.md)

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
