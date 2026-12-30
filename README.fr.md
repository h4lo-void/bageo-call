<p align="center">
  <img src="docs/images/banner.en.svg" width="900" alt="Bageo : votre numéro, décroché par une IA.">
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <strong>Français</strong> · <a href="README.de.md">Deutsch</a> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.7"><img src="https://img.shields.io/badge/release-v2.7.7-brightgreen.svg" alt="Version v2.7.7"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="Licence : AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/commercial-dual%20license-gold.svg" alt="Licence commerciale disponible"></a>
</p>

Bageo décroche les appels de votre propre numéro, et peut aussi appeler à votre place. Vous l’hébergez vous-même, et le code est ouvert. Il faut un Android rooté, avec votre SIM dedans, et votre propre clé Gemini. Le nom vient du martin huppé (八哥, bāgē), un oiseau qui prend la façon de parler des gens autour de lui.

## Ce qu’il fait

- **Il décroche.** Il laisse sonner une fois, puis répond dans le style de réponse que vous avez choisi. Il raccroche quand l’autre personne dit au revoir.
- **Il arrête le démarchage et les arnaques.** Avec « Les faire parler » activé, l’IA continue de poser des questions, ne donne aucune information et n’accepte rien.
- **Il appelle à votre place.** Écrivez ce qu’il faut faire, avec les alternatives qui vous conviennent, par exemple « 19 h, ou 20 h si c’est complet ». Il n’accepte que ce que vous avez écrit, jamais d’acompte ni de supplément, et ne vous consulte pas pendant l’appel. Si ce n’est pas possible, le résultat indique pourquoi.
- **Il répond dans la langue de l’appelant.** Uniquement les langues prises en charge officiellement par le modèle vocal. Combien il y en a, et comment choisir le cantonais : [Fonctions](docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation).

Comment régler chaque point : [Fonctions](docs/en/FEATURES.md).

## Installation

Deux façons. N’installez qu’un seul module sur le téléphone. Si vous en installez un, l’autre est retiré au prochain redémarrage. Ne décompressez pas le zip, et n’installez pas le `base.apk` qu’il contient comme une application ordinaire.

**Un ordinateur et un téléphone.** Téléchargez depuis [Releases](https://github.com/h4lo-void/bageo-call/releases) :

| Système | Fichier |
|---|---|
| Windows | `bageo-call-<version>-windows-x64-setup.exe` |
| macOS (puce Apple) | `bageo-call-<version>-macos-arm64.dmg` |
| macOS (Intel) | `bageo-call-<version>-macos-x64.dmg` |
| Linux (x64) | `bageo-call-<version>-linux-x64.tar.gz` |
| Linux (ARM64) | `bageo-call-<version>-linux-arm64.tar.gz` |

Sur le téléphone, installez `bageo-phone-module-<version>.zip` avec KernelSU ou Magisk (identifiant du module `pixelcallai_uplink`). Vous pouvez aussi utiliser l’image `bageo/bageo-call` ou `ghcr.io/h4lo-void/bageo-call`, et associer le téléphone par IP. Voir [Pour commencer](docs/en/GETTING_STARTED.md#with-docker).

**Le téléphone seul.** Bageo tout entier tourne sur cet Android rooté. Pas besoin d’un autre ordinateur. Installez de la même façon `bageo-phone-standalone-<version>.zip` avec KernelSU ou Magisk (identifiant du module `bageo_ai_call_agent` ; le gestionnaire affiche Bageo AI Call Agent). [Présentation complète](store/kernelsu/README.md).

## Démarrage rapide

Si le téléphone est déjà rooté, ces cinq étapes vont du téléchargement au premier appel. Si vous bloquez, voir [Pour commencer](docs/en/GETTING_STARTED.md).

1. Installez Bageo et ouvrez-le. Sous Windows, cliquez sur le raccourci « Bageo ». Sous macOS, glissez Bageo dans Applications, puis ouvrez-le. Sous Linux, décompressez et lancez `./start.sh`. Pour le laisser tourner en arrière-plan : `./start.sh --install-service`. La console est sur <http://localhost:8787/>. Une fois le mot de passe défini, le même Wi-Fi peut aussi ouvrir <http://bageo.local/>.
2. Dans « Réglages → L'essentiel », remplissez « Clé API Gemini », « Votre nom » et « Langue ». La clé se demande sur [Google AI Studio](https://aistudio.google.com/apikey). Pour le quota, voir [Pour commencer](docs/en/GETTING_STARTED.md#1-what-you-need).
3. Choisissez une voix. Le menu n’en liste que quelques-unes, conseillées pour votre région. Les autres se trouvent dans le champ de recherche. S’il y a déjà un aperçu, appuyez sur « Écouter ». Sinon, appuyez sur « Créer un aperçu ». Voir [Fonctions](docs/en/FEATURES.md#voices).
4. Installez le module ci-dessus sur le téléphone, redémarrez, ouvrez l’app Bageo, finissez les étapes de réglage, puis branchez l’USB.
5. Appelez ce numéro depuis un autre téléphone.

## Documentation

| | |
|---|---|
| **Démarrer** | [Pour commencer](docs/en/GETTING_STARTED.md) · [Réglage du téléphone](docs/en/PHONE.md) · [Dépannage](docs/en/TROUBLESHOOTING.md) |
| **Utiliser** | [Fonctions](docs/en/FEATURES.md) · [Commandes du chat](docs/en/CHAT_COMMANDS.md) · [Écrire les consignes](docs/en/PROMPTS.md) · [Référence des réglages](docs/en/SETTINGS.md) · [Notifications](docs/en/NOTIFICATIONS.md) |
| **Aller plus loin** | [Architecture](docs/en/ARCHITECTURE.md) · [API](docs/en/API.md) · [MCP](docs/en/MCP.md) · [Feuille de route](docs/en/ROADMAP.md) · [Journal des modifications](CHANGELOG.md) · [`android/` (anglais)](android/README.md) · [`tools/sms_forward/` (anglais)](tools/sms_forward/README.md) |
| **Juridique** | [Confidentialité, sécurité et droit](docs/en/PRIVACY_AND_LEGAL.md) · [Avertissement juridique](LEGAL.md) · [Licence commerciale](COMMERCIAL_LICENSE.md) · [Explication de la licence](LICENSING.md) |

## Questions fréquentes

**La SIM peut-elle rester dans le téléphone principal ?** Oui. Renvoyez les appels sans réponse vers le numéro du téléphone de secours. Le téléphone principal sonne d’abord, et seuls les appels manqués passent à l’IA. Les appels que l’IA passe pour vous, et les rappels, affichent alors le numéro du téléphone de secours. C’est le renvoi d’appel de votre opérateur, pas un interrupteur de la console.

**Faut-il rooter ? Un iPhone convient-il ?** Il le faut. Android ne laisse qu’une application système privilégiée envoyer du son dans un appel. Un iPhone ne convient pas. Les modèles utilisables : [Quels téléphones](docs/en/PHONE.md#which-phones-work).

**Peut-il marcher hors ligne, sans Google ?** Non. Les appels passent par Gemini Live. Il faut un réseau et une clé. Voir la [Feuille de route](docs/en/ROADMAP.md).

**Est-il légal de laisser une IA décrocher ?** Cela dépend de l’endroit où vous êtes, et de celui où est l’autre personne. « Assistant IA » dit que c’est une IA dès qu’il parle. « À ma place » parle comme vous. Lisez d’abord [Confidentialité, sécurité et droit](docs/en/PRIVACY_AND_LEGAL.md).

D’autres questions : [Dépannage](docs/en/TROUBLESHOOTING.md#common-questions).

## À utiliser de façon responsable

- Enregistrer les appels, dire qu’il s’agit d’une IA et composer tout seul : les règles changent selon l’endroit. Avant de commencer, vérifiez là où vous êtes et là où est l’autre personne.
- L’IA n’accepte ni paiement, ni contrat, ni mot de passe, ni code de vérification. Relisez les résumés et le résultat des appels passés pour vous.
- Les appels qu’elle passe pour vous ne sont jamais des appels d’urgence.
- Le root peut annuler la garantie. Utilisez un téléphone de secours.

## Licence

Double licence (© 2026 h4lo-void ; voir [LICENSING.md](LICENSING.md)) :

- Usage communautaire : [AGPL-3.0-only](LICENSE). Si d’autres personnes utilisent une version modifiée par un réseau ou une ligne téléphonique, le code source correspondant doit être publié.
- Si vous ne voulez pas ouvrir le code sous l’AGPL : voir [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md).

Le logiciel est fourni en l’état, sans garantie. L’auteur n’exploite pas de service à votre place et ne reçoit pas vos appels. Lisez [LEGAL.md](LEGAL.md) avant utilisation. Les licences tierces sont dans [NOTICE.md](NOTICE.md). [cretula](https://github.com/cretula/cretula), qui lit les paquets de données, est un autre projet du même auteur, sous sa propre licence, et ne fait pas partie de Bageo. Ce projet n’est pas lié à Google LLC. Pixel, Android et Gemini sont des marques de Google LLC.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
