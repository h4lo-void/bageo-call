<p align="center">
  <img src="docs/images/banner.en.svg" width="900" alt="Bageo: 내 번호로 온 전화를 AI가 받습니다.">
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a> · <strong>한국어</strong> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.de.md">Deutsch</a> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.6"><img src="https://img.shields.io/badge/release-v2.7.6-brightgreen.svg" alt="릴리스 v2.7.6"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="라이선스: AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/commercial-dual%20license-gold.svg" alt="상용 라이선스 제공"></a>
</p>

Bageo는 내 번호로 온 전화를 받고, 대신 걸어 주기도 합니다. 직접 설치해 쓰는 오픈 소스입니다. root된 Android 휴대폰에 내 SIM을 꽂아야 하고, 내 Gemini 키가 필요합니다. 이름은 구관조(八哥)에서 왔습니다. 곁에 있는 사람의 말투를 따라 하는 새입니다.

## 할 수 있는 일

- **전화를 받습니다.** 한 번 울린 다음 받고, 고른 응답 방식으로 말합니다. 상대가 작별 인사를 해야 끊습니다.
- **영업과 사기를 막습니다.** 「통화 길게 끌기」가 켜져 있으면 AI는 계속 묻고, 정보를 주지 않고, 아무것도 승낙하지 않습니다.
- **대신 걸어 줍니다.** 부탁할 일을 ‘7시, 자리가 없으면 8시도 가능’처럼 대안까지 적어 두면 대신 겁니다. 적어 둔 내용만 수락하고, 예약금이나 추가 요금에는 동의하지 않으며, 통화 중에 묻지 않습니다. 안 되면 결과에 이유가 표시됩니다.
- **상대의 언어로 답합니다.** 음성 모델이 공식적으로 지원하는 언어만 씁니다. 몇 가지인지, 광둥어는 어떻게 고르는지는 [기능 안내](docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation)를 보세요.

항목마다 어떻게 켜는지는 [기능 안내](docs/en/FEATURES.md)에 있습니다.

## 설치

방법은 두 가지입니다. 휴대폰 모듈은 하나만 설치하세요. 하나를 설치하면 다른 하나는 다음에 다시 켤 때 제거됩니다. zip을 풀지 말고, 안의 `base.apk`를 일반 앱으로 설치하지 마세요.

**컴퓨터와 휴대폰.** [Releases](https://github.com/h4lo-void/bageo-call/releases)에서 받습니다.

| 시스템 | 파일 |
|---|---|
| Windows | `bageo-call-<version>-windows-x64-setup.exe` |
| macOS(Apple 실리콘) | `bageo-call-<version>-macos-arm64.dmg` |
| macOS(Intel) | `bageo-call-<version>-macos-x64.dmg` |
| Linux(x64) | `bageo-call-<version>-linux-x64.tar.gz` |
| Linux(ARM64) | `bageo-call-<version>-linux-arm64.tar.gz` |

휴대폰에는 KernelSU 또는 Magisk로 `bageo-phone-module-<version>.zip`을 설치합니다(모듈 ID `pixelcallai_uplink`). 만들어 둔 이미지 `bageo/bageo-call` 또는 `ghcr.io/h4lo-void/bageo-call`도 쓸 수 있고, 그때는 휴대폰을 IP로 연결합니다. [시작하기](docs/en/GETTING_STARTED.md#with-docker)를 보세요.

**휴대폰만으로.** Bageo 전체가 그 root된 Android 휴대폰에서 돌아갑니다. 컴퓨터가 따로 필요하지 않습니다. 마찬가지로 KernelSU 또는 Magisk로 `bageo-phone-standalone-<version>.zip`을 설치합니다(모듈 ID `bageo_ai_call_agent`, 관리자에는 Bageo AI Call Agent로 보입니다). [전체 소개](store/kernelsu/README.md).

## 빠른 시작

휴대폰이 이미 root되어 있으면, 다운로드부터 첫 통화까지 이 다섯 단계입니다. 막히면 [시작하기](docs/en/GETTING_STARTED.md)를 보세요.

1. Bageo를 설치하고 엽니다. Windows에서는 「Bageo」 바로 가기를 누릅니다. macOS에서는 Bageo를 「응용 프로그램」으로 끌어다 놓은 다음 엽니다. Linux에서는 푼 다음 `./start.sh`를 실행합니다. 배경에서 실행하려면 `./start.sh --install-service` 입니다. 콘솔은 <http://localhost:8787/> 입니다. 비밀번호를 정하면 같은 Wi-Fi에서 <http://bageo.local/> 로도 열 수 있습니다.
2. 「설정 → 기본 설정」에 「Gemini API 키」, 「내 이름」, 「언어」를 넣습니다. 키는 [Google AI Studio](https://aistudio.google.com/apikey)에서 신청합니다. 사용 한도는 [시작하기](docs/en/GETTING_STARTED.md#1-what-you-need)를 보세요.
3. 목소리를 고릅니다. 메뉴에는 그 지역에서 권하는 몇 개만 나옵니다. 나머지는 검색창에서 찾습니다. 미리 듣기가 있으면 「미리 듣기」, 없으면 「미리 듣기 만들기」를 누릅니다. [기능 안내](docs/en/FEATURES.md#voices)를 보세요.
4. 위의 모듈을 휴대폰에 설치하고, 다시 켜고, Bageo 앱을 열어 설정을 마친 다음 USB로 연결합니다.
5. 다른 휴대폰으로 이 번호에 겁니다.

## 문서

| | |
|---|---|
| **시작** | [시작하기](docs/en/GETTING_STARTED.md) · [휴대폰 설정](docs/en/PHONE.md) · [문제 해결](docs/en/TROUBLESHOOTING.md) |
| **사용** | [기능 안내](docs/en/FEATURES.md) · [채팅 명령](docs/en/CHAT_COMMANDS.md) · [프롬프트 쓰기](docs/en/PROMPTS.md) · [설정 참고](docs/en/SETTINGS.md) · [알림](docs/en/NOTIFICATIONS.md) |
| **더 보기** | [구조](docs/en/ARCHITECTURE.md) · [API](docs/en/API.md) · [MCP](docs/en/MCP.md) · [로드맵](docs/en/ROADMAP.md) · [변경 기록](CHANGELOG.md) · [`android/`(영어)](android/README.md) · [`tools/sms_forward/`(영어)](tools/sms_forward/README.md) |
| **법률** | [개인정보, 안전, 법률](docs/en/PRIVACY_AND_LEGAL.md) · [법적 고지](LEGAL.md) · [상용 라이선스](COMMERCIAL_LICENSE.md) · [라이선스 설명](LICENSING.md) |

## 자주 묻는 질문

**SIM을 평소 쓰는 휴대폰에 그대로 둘 수 있나요?** 됩니다. 받지 못한 전화를 예비 휴대폰 번호로 돌려 주세요. 평소 쓰는 휴대폰이 먼저 울리고, 받지 못한 전화만 AI에게 갑니다. 이때 AI가 대신 거는 전화와 다시 거는 전화에는 예비 휴대폰 번호가 표시됩니다. 이것은 통신사의 착신 전환이지, 콘솔 안의 스위치가 아닙니다.

**꼭 root해야 하나요? iPhone도 되나요?** 꼭 해야 합니다. Android는 특권이 있는 시스템 앱만 통화 안으로 소리를 넣을 수 있습니다. iPhone은 안 됩니다. 되는 기종은 [지원하는 휴대폰](docs/en/PHONE.md#which-phones-work)을 보세요.

**오프라인으로, Google 없이 쓸 수 있나요?** 안 됩니다. 통화는 Gemini Live를 지나고, 인터넷과 키가 필요합니다. [로드맵](docs/en/ROADMAP.md)을 보세요.

**AI가 전화를 받게 해도 되나요?** 나와 상대가 어디에 있는지에 따라 다릅니다. 「AI 비서」는 말을 시작하자마자 AI라고 밝힙니다. 「본인」은 나로서 말합니다. 먼저 [개인정보, 안전, 법률](docs/en/PRIVACY_AND_LEGAL.md)을 읽으세요.

더 많은 질문: [문제 해결](docs/en/TROUBLESHOOTING.md#common-questions).

## 책임 있게 사용하기

- 통화 녹음, AI라고 알리기, 자동 발신은 지역마다 규칙이 다릅니다. 시작하기 전에 나와 상대가 있는 곳을 확인하세요.
- AI는 결제, 계약, 비밀번호, 인증 코드를 승낙하지 않습니다. 요약과 대신 건 결과는 직접 보세요.
- AI가 대신 거는 전화로 긴급 전화는 걸지 않습니다.
- root하면 보증이 무효가 될 수 있습니다. 예비 휴대폰을 쓰세요.

## 라이선스

이 프로젝트는 이중 라이선스입니다(© 2026 h4lo-void. [LICENSING.md](LICENSING.md) 참고).

- 커뮤니티 사용: [AGPL-3.0-only](LICENSE). 수정한 버전을 네트워크나 전화선으로 다른 사람이 쓰게 하면, 그에 해당하는 소스 코드를 공개해야 합니다.
- AGPL로 소스를 공개하고 싶지 않으면 [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md)를 보세요.

소프트웨어는 있는 그대로 제공되며 보증은 없습니다. 작성자는 서비스를 대신 운영하지 않고, 통화를 작성자에게 보내지도 않습니다. 쓰기 전에 [LEGAL.md](LEGAL.md)를 읽으세요. 제3자 라이선스는 [NOTICE.md](NOTICE.md)에 있습니다. 데이터 팩을 읽는 데 쓰는 [cretula](https://github.com/cretula/cretula)는 같은 작성자의 다른 프로젝트이며, 라이선스도 따로이고 Bageo에 포함되지 않습니다. 이 프로젝트는 Google LLC와 관계가 없습니다. Pixel, Android, Gemini는 Google LLC의 상표입니다.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
