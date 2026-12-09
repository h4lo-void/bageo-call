# 發展藍圖

這不是完整的待辦清單。下面只寫程式裡看得到、現在還沒做成的兩件事。沒有時程，也不保證會做。已經能用的寫在[功能總覽](FEATURES.md)。

## 還沒有

**通話不能改成完全在自己電腦上的語音模型。** 通話走 Gemini Live，預設模型是 `gemini-4-live`，需要網路和你的金鑰。有設 `WHISPER_URL` 時，它只拿來轉已經存下來的錄音；沒設就用通話自己的逐字稿。摘要可以改用別的服務，見[摘要與行事曆](SETTINGS.md#摘要與行事曆)。

**發行檔沒有 Apple 公證，也沒有 Windows 程式簽章。** 發行流程裡沒有這兩個步驟。macOS 第一次若說無法驗證開發者，在 Finder 對 Bageo 按右鍵，選「打開」。見[疑難排解](TROUBLESHOOTING.md)。

歡迎發 pull request。見 [CONTRIBUTING.md](../../CONTRIBUTING.md)（英文）。

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
