# 路线图

这不是完整的待办清单。下面只写程序里看得到、现在还没做成的两件事。没有时间表，也不保证会做。已经能用的写在[功能总览](FEATURES.md)。

## 还没有

**通话不能改成完全在自己电脑上的语音模型。** 通话走 Gemini Live，默认模型是 `gemini-4-live`，需要网络和你的密钥。有设 `WHISPER_URL` 时，它只拿来转已经存下来的录音；没设就用通话自己的逐字稿。摘要可以改用别的服务，见[摘要与日历](SETTINGS.md#摘要与日历)。

**安装包没有 Apple 公证，也没有 Windows 程序签名。** 发行流程里没有这两个步骤。macOS 第一次若说无法验证开发者，在 Finder 对 Bageo 按右键，选「打开」。见[故障排查](TROUBLESHOOTING.md)。

欢迎发 pull request。见 [CONTRIBUTING.md](../../CONTRIBUTING.md)（英文）。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
