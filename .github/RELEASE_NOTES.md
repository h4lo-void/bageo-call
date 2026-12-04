# Bageo v2.5.0

**The data a call needs now ships inside Bageo, and results stay the same as 2.4.4.**

- **Which file to download.** `bageo-phone-standalone-2.5.0.zip` is Bageo AI Call Agent, the phone-only edition: all of Bageo runs on the phone, no computer needed. `bageo-phone-module-2.5.0.zip` is for Bageo on a computer: use it with the Windows, macOS or Linux installer, or with Docker. Install only one of the two; installing one removes the other at the next reboot. Flash the zip in KernelSU or Magisk and reboot; do not unpack it or install `base.apk` as a regular app.
- **Built-in data.** Word lists for every language, prompts, Traditional and Simplified Chinese conversion, regional and call wording, and scam data now ship inside Bageo. Calls behave exactly as in 2.4.4.
- **Scam check.** Scam wording is now found with the data pack format and matching of [cretula](https://github.com/cretula/cretula), another independent project by the same author, with its own license. The answers are the same as before.
- **One set of data per call.** A call uses the same data from the first ring to the summary after hang-up. Updated data applies from the next call.
- **Safer data updates.** New data is downloaded as one whole pack and checked before it replaces the old one.

## 繁體中文

**通話要用的資料現在直接內建在 Bageo 裡，判斷結果和 2.4.4 一樣。**

- **要下載的檔案。** `bageo-phone-standalone-2.5.0.zip` 是手機獨立版 Bageo AI Call Agent，整個 Bageo 都在手機上，不需要電腦。`bageo-phone-module-2.5.0.zip` 是給電腦版 Bageo 用的，搭配 Windows、macOS、Linux 安裝檔或 Docker 使用。兩個只裝一個；裝其中一個，另一個會在下次重新開機時移除。請在 KernelSU 或 Magisk 刷入 zip 後重新開機，不要解壓縮，也不要把 `base.apk` 當一般 App 安裝。
- **資料內建。** 各語言的詞表、提示詞、繁簡轉換、地區與通話說法、詐騙資料，現在都放在 Bageo 內建的資料包裡，通話的表現和 2.4.4 完全一樣。
- **詐騙比對。** 比對詐騙用語改用同一作者另一個獨立專案 [cretula](https://github.com/cretula/cretula)（有自己的授權）的資料包格式與比對方式，結果和以前相同。
- **一通電話用同一份資料。** 從響鈴到掛斷後的摘要，都用同一份資料；更新的資料從下一通電話開始生效。
- **更新資料更安全。** 新資料會整包下載、確認沒問題才換上，不會只換一半。

Full notes / 完整說明：[CHANGELOG.md](https://github.com/h4lo-void/bageo-call/blob/v2.5.0/CHANGELOG.md)

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
