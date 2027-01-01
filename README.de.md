<p align="center">
  <img src="docs/images/banner.en.svg" width="900" alt="Bageo: deine Nummer, vom KI-Assistenten angenommen.">
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <strong>Deutsch</strong> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.6"><img src="https://img.shields.io/badge/release-v2.7.6-brightgreen.svg" alt="Version v2.7.6"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="Lizenz: AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/commercial-dual%20license-gold.svg" alt="Kommerzielle Lizenz erhältlich"></a>
</p>

Bageo nimmt Anrufe auf deiner eigenen Nummer an und kann auch für dich anrufen. Du betreibst es selbst, der Quelltext ist offen. Du brauchst ein gerootetes Android-Telefon mit deiner SIM und deinen eigenen Gemini-Schlüssel. Der Name kommt vom Haubenmaina (八哥, bāgē), einem Vogel, der die Sprechweise der Menschen um ihn herum aufnimmt.

## Was es kann

- **Anrufe annehmen.** Es lässt einmal klingeln und geht dann in der Art der Annahme ran, die du gewählt hast. Es legt auf, wenn die andere Person sich verabschiedet.
- **Werben und Betrug abfangen.** Ist „Anrufer hinhalten“ an, fragt die KI weiter, gibt nichts heraus und sagt zu nichts zu.
- **Für dich anrufen.** Schreib dazu, welche Alternativen passen, etwa „20 Uhr, falls um 19 Uhr alles voll ist“. Die KI bucht nach deinen Vorgaben, sagt keinen Zahlungen zu und fragt während des Gesprächs nicht nach. Klappt es nicht, lies den Grund im Ergebnis, ändere den Auftrag und ruf erneut an.
- **In der Sprache der anrufenden Person antworten.** Nur Sprachen, die das Sprachmodell offiziell unterstützt. Wie viele es sind und wie du Kantonesisch wählst: [Funktionen](docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation).

Wie du jedes davon einstellst: [Funktionen](docs/en/FEATURES.md).

## Installation

Zwei Wege. Installiere nur ein Telefonmodul. Wenn du eines installierst, wird das andere beim nächsten Neustart entfernt. Entpacke die Zip nicht, und installiere die `base.apk` darin nicht als normale App.

**Ein Computer und ein Telefon.** Lade von [Releases](https://github.com/h4lo-void/bageo-call/releases) herunter:

| System | Datei |
|---|---|
| Windows | `bageo-call-<version>-windows-x64-setup.exe` |
| macOS (Apple-Chip) | `bageo-call-<version>-macos-arm64.dmg` |
| macOS (Intel) | `bageo-call-<version>-macos-x64.dmg` |
| Linux (x64) | `bageo-call-<version>-linux-x64.tar.gz` |
| Linux (ARM64) | `bageo-call-<version>-linux-arm64.tar.gz` |

Auf dem Telefon installierst du `bageo-phone-module-<version>.zip` mit KernelSU oder Magisk (Modul-ID `pixelcallai_uplink`). Du kannst auch das fertige Image `bageo/bageo-call` oder `ghcr.io/h4lo-void/bageo-call` nutzen und das Telefon per IP koppeln. Siehe [Erste Schritte](docs/en/GETTING_STARTED.md#with-docker).

**Nur das Telefon.** Ganz Bageo läuft auf diesem gerooteten Android-Telefon. Ein weiterer Computer ist nicht nötig. Installiere genauso `bageo-phone-standalone-<version>.zip` mit KernelSU oder Magisk (Modul-ID `bageo_ai_call_agent`; die Verwaltung zeigt Bageo AI Call Agent). [Ausführliche Vorstellung](store/kernelsu/README.md).

## Schnellstart

Wenn das Telefon schon gerootet ist, führen diese fünf Schritte vom Download zum ersten Anruf. Wenn du hängst, siehe [Erste Schritte](docs/en/GETTING_STARTED.md).

1. Installiere Bageo und öffne es. Unter Windows klickst du auf die Verknüpfung „Bageo“. Unter macOS ziehst du Bageo in Programme und öffnest es. Unter Linux entpackst du es und startest `./start.sh`. Im Hintergrund: `./start.sh --install-service`. Die Konsole ist unter <http://localhost:8787/>. Nachdem du ein Passwort gesetzt hast, geht im selben WLAN auch <http://bageo.local/>.
2. Unter „Einstellungen → Grundlagen“ füllst du „Gemini-API-Schlüssel“, „Dein Name“ und „Sprache“ aus. Den Schlüssel beantragst du bei [Google AI Studio](https://aistudio.google.com/apikey). Zum Kontingent siehe [Erste Schritte](docs/en/GETTING_STARTED.md#1-what-you-need).
3. Wähle eine Stimme. Das Menü listet nur ein paar örtliche Vorschläge. Den Rest findest du über das Suchfeld. Wenn eine Hörprobe schon da ist, drücke „Anhören“. Wenn nicht, drücke „Hörprobe erstellen“. Siehe [Funktionen](docs/en/FEATURES.md#voices).
4. Installiere das Modul oben auf dem Telefon, starte neu, öffne die Bageo-App, mach die Einrichtung fertig und schließe USB an.
5. Ruf diese Nummer von einem anderen Telefon an.

## Dokumentation

| | |
|---|---|
| **Einstieg** | [Erste Schritte](docs/en/GETTING_STARTED.md) · [Telefoneinrichtung](docs/en/PHONE.md) · [Fehlerbehebung](docs/en/TROUBLESHOOTING.md) |
| **Nutzung** | [Funktionen](docs/en/FEATURES.md) · [Chat-Befehle](docs/en/CHAT_COMMANDS.md) · [Hinweise schreiben](docs/en/PROMPTS.md) · [Einstellungsreferenz](docs/en/SETTINGS.md) · [Benachrichtigungen](docs/en/NOTIFICATIONS.md) |
| **Weiter** | [Aufbau](docs/en/ARCHITECTURE.md) · [API](docs/en/API.md) · [MCP](docs/en/MCP.md) · [Fahrplan](docs/en/ROADMAP.md) · [Änderungsprotokoll](CHANGELOG.md) · [`android/` (Englisch)](android/README.md) · [`tools/sms_forward/` (Englisch)](tools/sms_forward/README.md) |
| **Recht** | [Datenschutz, Sicherheit und Recht](docs/en/PRIVACY_AND_LEGAL.md) · [Rechtlicher Hinweis](LEGAL.md) · [Kommerzielle Lizenz](COMMERCIAL_LICENSE.md) · [Lizenzhinweis](LICENSING.md) |

## Häufige Fragen

**Kann die SIM im Haupttelefon bleiben?** Ja. Leite unbeantwortete Anrufe an die Nummer des Ersatztelefons weiter. Dein Haupttelefon klingelt zuerst, und nur verpasste Anrufe gehen an die KI. Anrufe, die die KI für dich führt, und Rückrufe zeigen dann die Nummer des Ersatztelefons. Das ist die Anrufweiterschaltung deines Anbieters, kein Schalter in der Konsole.

**Muss ich rooten? Geht ein iPhone?** Du musst. Android lässt nur eine privilegierte System-App Ton in ein Gespräch schicken. Ein iPhone geht nicht. Welche Modelle gehen: [Welche Telefone](docs/en/PHONE.md#which-phones-work).

**Geht es offline, ohne Google?** Nein. Anrufe laufen über Gemini Live. Du brauchst Netz und einen Schlüssel. Siehe den [Fahrplan](docs/en/ROADMAP.md).

**Ist es erlaubt, eine KI ans Telefon gehen zu lassen?** Das hängt davon ab, wo du bist und wo die andere Person ist. „KI-Assistent“ sagt gleich zu Beginn, dass es eine KI ist. „Als ich selbst“ spricht als du. Lies zuerst [Datenschutz, Sicherheit und Recht](docs/en/PRIVACY_AND_LEGAL.md).

Weitere Fragen: [Fehlerbehebung](docs/en/TROUBLESHOOTING.md#common-questions).

## Verantwortungsvoll nutzen

- Gesprächsaufzeichnung, der Hinweis, dass es eine KI ist, und selbstständiges Wählen sind von Ort zu Ort verschieden. Prüfe vor dem Start, wo du bist und wo die andere Person ist.
- Die KI sagt weder zu einer Zahlung noch zu einem Vertrag, einem Passwort oder einem Bestätigungscode zu. Lies Zusammenfassungen und die Ergebnisse der Anrufe, die sie für dich geführt hat.
- Anrufe, die sie für dich führt, sind nie Notrufe.
- Rooten kann die Garantie aufheben. Nimm ein Ersatztelefon.

## Lizenz

Doppellizenz (© 2026 h4lo-void; siehe [LICENSING.md](LICENSING.md)):

- Nutzung in der Gemeinschaft: [AGPL-3.0-only](LICENSE). Wenn andere eine geänderte Fassung über ein Netz oder eine Telefonleitung nutzen, muss der zugehörige Quelltext veröffentlicht werden.
- Wenn du den Quelltext nicht unter der AGPL öffnen willst: siehe [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md).

Die Software wird ohne Gewähr bereitgestellt, so wie sie ist. Der Autor betreibt keinen Dienst für dich und bekommt deine Anrufe nicht. Lies [LEGAL.md](LEGAL.md) vor der Nutzung. Hinweise zu Fremdsoftware stehen in [NOTICE.md](NOTICE.md). [cretula](https://github.com/cretula/cretula), womit die Datenpakete gelesen werden, ist ein anderes Projekt derselben Person, mit eigener Lizenz, und gehört nicht zu Bageo. Dieses Projekt steht in keiner Verbindung zu Google LLC. Pixel, Android und Gemini sind Marken von Google LLC.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
