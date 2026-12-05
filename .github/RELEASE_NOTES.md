# Bageo v2.5.2

**A safer 2.5: the console always needs a password, and phones pair in a new, safer way.**

- **Which file to download.** `bageo-phone-standalone-2.5.2.zip` is Bageo AI Call Agent, the phone-only edition: all of Bageo runs on the phone, no computer needed. `bageo-phone-module-2.5.2.zip` is for Bageo on a computer: use it with the Windows, macOS or Linux installer, or with Docker. Install only one of the two; installing one removes the other at the next reboot. Flash the zip in KernelSU or Magisk and reboot; do not unpack it or install `base.apk` as a regular app.
- **Console password.** After upgrading, set a password the first time you open the console; to open it from another device, set it first on the computer or phone that runs Bageo. Logging in is remembered for 30 days.
- **Phone pairing.** Update the phone app to 2.5.2 before pairing; older apps cannot pair.
- **Callbacks and texts.** Bageo only calls back numbers in the same country or on your whitelist. Texts are forwarded even when a restarted phone is not unlocked yet.
- **Safer updates and backups.** Data packs and update lists are checked more strictly, and restoring a backup shows a preview with warnings.
- **Calmer AI calls.** The AI politely declines unrelated requests such as homework or writing code, and answers in the caller's language from their first whole sentence. Docker now runs as a non-root user.

## 繁體中文

**更安全的 2.5：控制台一律要密碼，手機改用新的安全方式配對。**

- **要下載的檔案。** `bageo-phone-standalone-2.5.2.zip` 是手機獨立版 Bageo AI Call Agent，整個 Bageo 都在手機上，不需要電腦。`bageo-phone-module-2.5.2.zip` 是給電腦上的 Bageo 用的，搭配 Windows、macOS、Linux 安裝檔或 Docker 使用。兩個只裝一個；裝其中一個，另一個會在下次重新開機時移除。請用 KernelSU 或 Magisk 刷入 zip 後重新開機，不要解壓縮，也不要把 `base.apk` 當一般 App 安裝。
- **控制台密碼。** 升級後第一次開控制台要先設密碼；從別台裝置開，請先到主機上設。登入會記住 30 天。
- **手機配對。** 手機 App 要先更新到 2.5.2 才能配對，舊版 App 無法配對。
- **回電與簡訊。** Bageo 只回撥同一個國家或白名單裡的號碼。手機重開機還沒解鎖時，簡訊也會轉發。
- **更新與備份更安全。** 資料包與更新清單的檢查更嚴，還原備份前會先預覽並顯示警告。
- **AI 來電更穩。** AI 會婉拒作業、寫程式等無關請求，對方第一句講別的語言時也會直接跟著講。Docker 改以非 root 身分執行。

Full notes / 完整說明：[CHANGELOG.md](https://github.com/h4lo-void/bageo-call/blob/v2.5.2/CHANGELOG.md)

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
