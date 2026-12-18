# Bageo v2.7.4

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->

## English

- A backup Gemini key now takes over automatically, in summaries, translation, voice previews, contact import and assistant commands, when the main key hits its limit or stops working.
- Callbacks and voicemail callbacks are more reliable, and skipped voicemails are no longer called back.
- Updating language packs keeps newer parts, restarting no longer rolls them back, and a restore falls back safely.
- Texts forwarded from phones now skip the standalone phone and show the phone's model name, and Telegram retries when it cannot connect at start.
- "Check for updates automatically" moved to Advanced: it connects only to GitHub, and when it is off no update prompt appears by itself.

## 繁體中文

- 主要的 Gemini 金鑰額度用完或失效時，備用金鑰會自動接手，摘要、翻譯、試聽、匯入聯絡人和助理指令都適用。
- 回電和語音留言回電更穩，已略過的留言不會再被回撥。
- 更新資料包時會保留較新的部分，重新啟動不會倒退，還原時也能安全回復。
- 簡訊轉發會自動跳過獨立版手機並顯示手機型號，Telegram 啟動時連不上會自動重試。
- 「自動檢查更新」移到「進階」，只直接連 GitHub；關閉後不會自己跳出更新提示。

[Full changelog / 完整更新紀錄](https://github.com/h4lo-void/bageo-call/blob/v2.7.4/CHANGELOG.md)
