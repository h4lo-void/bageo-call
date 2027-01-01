<p align="center">
  <img src="docs/images/banner.en.svg" width="900" alt="Bageo: o seu número, atendido por IA.">
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.de.md">Deutsch</a> · <strong>Português</strong>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.6"><img src="https://img.shields.io/badge/release-v2.7.6-brightgreen.svg" alt="Versão v2.7.6"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="Licença: AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/commercial-dual%20license-gold.svg" alt="Licença comercial disponível"></a>
</p>

O Bageo atende as ligações do seu próprio número e também pode ligar por você. Você mesmo hospeda, e o código é aberto. É preciso um Android com root, com o seu SIM dentro, e a sua própria chave do Gemini. O nome vem do mainá-de-crista (八哥, bāgē), um pássaro que aprende a falar como as pessoas ao redor.

## O que ele faz

- **Atende ligações.** Deixa tocar uma vez e atende no estilo de atendimento que você escolheu. Desliga quando a outra pessoa se despede.
- **Segura vendas e golpes.** Com “Manter a pessoa falando” ligado, a IA continua perguntando, não passa dados e não aceita nada.
- **Liga por você.** Escreva o que precisa ser feito e as alternativas que servem para você, como “às 19h, ou às 20h se estiver lotado”. Ele só aceita o que você escreveu, nunca um sinal ou uma taxa extra, e não consulta você durante a ligação. Se não der, o resultado explica o motivo.
- **Responde no idioma de quem liga.** Só idiomas que o modelo de voz aceita oficialmente. Quantos são e como escolher cantonês: [Funções](docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation).

Como configurar cada item: [Funções](docs/en/FEATURES.md).

## Como instalar

Há dois jeitos. Instale só um módulo no celular. Se instalar um, o outro é removido na próxima reinicialização. Não descompacte o zip e não instale o `base.apk` de dentro como um app comum.

**Um computador e um celular.** Baixe em [Releases](https://github.com/h4lo-void/bageo-call/releases):

| Sistema | Arquivo |
|---|---|
| Windows | `bageo-call-<version>-windows-x64-setup.exe` |
| macOS (chip da Apple) | `bageo-call-<version>-macos-arm64.dmg` |
| macOS (Intel) | `bageo-call-<version>-macos-x64.dmg` |
| Linux (x64) | `bageo-call-<version>-linux-x64.tar.gz` |
| Linux (ARM64) | `bageo-call-<version>-linux-arm64.tar.gz` |

No celular, instale `bageo-phone-module-<version>.zip` com KernelSU ou Magisk (ID do módulo `pixelcallai_uplink`). Também dá para usar a imagem pronta `bageo/bageo-call` ou `ghcr.io/h4lo-void/bageo-call` e parear o celular por IP. Veja [Começar](docs/en/GETTING_STARTED.md#with-docker).

**Só o celular.** O Bageo inteiro roda nesse Android com root. Não precisa de outro computador. Instale do mesmo jeito `bageo-phone-standalone-<version>.zip` com KernelSU ou Magisk (ID do módulo `bageo_ai_call_agent`; o gerenciador mostra Bageo AI Call Agent). [Apresentação completa](store/kernelsu/README.md).

## Começo rápido

Se o celular já tem root, estes cinco passos vão do download à primeira ligação. Se travar, veja [Começar](docs/en/GETTING_STARTED.md).

1. Instale o Bageo e abra. No Windows, clique no atalho “Bageo”. No macOS, arraste o Bageo para Aplicativos e abra. No Linux, descompacte e execute `./start.sh`. Para ficar em segundo plano: `./start.sh --install-service`. O console fica em <http://localhost:8787/>. Depois de definir uma senha, o mesmo Wi-Fi também abre <http://bageo.local/>.
2. Em “Configurações → O básico”, preencha “Chave de API do Gemini”, “Seu nome” e “Idioma”. A chave se pede em [Google AI Studio](https://aistudio.google.com/apikey). A cota está em [Começar](docs/en/GETTING_STARTED.md#1-what-you-need).
3. Escolha uma voz. O menu só lista algumas recomendadas para a sua região. O resto se acha na caixa de pesquisa. Se já houver uma prévia, toque em “Ouvir”. Se não houver, toque em “Criar prévia”. Veja [Funções](docs/en/FEATURES.md#voices).
4. Instale o módulo acima no celular, reinicie, abra o app Bageo, termine os passos de configuração e conecte o USB.
5. Ligue para este número de outro celular.

## Documentação

| | |
|---|---|
| **Começar** | [Começar](docs/en/GETTING_STARTED.md) · [Configuração do celular](docs/en/PHONE.md) · [Solução de problemas](docs/en/TROUBLESHOOTING.md) |
| **Uso** | [Funções](docs/en/FEATURES.md) · [Comandos do chat](docs/en/CHAT_COMMANDS.md) · [Escrever instruções](docs/en/PROMPTS.md) · [Referência de configurações](docs/en/SETTINGS.md) · [Notificações](docs/en/NOTIFICATIONS.md) |
| **A fundo** | [Arquitetura](docs/en/ARCHITECTURE.md) · [API](docs/en/API.md) · [MCP](docs/en/MCP.md) · [Roteiro](docs/en/ROADMAP.md) · [Registro de alterações](CHANGELOG.md) · [`android/` (inglês)](android/README.md) · [`tools/sms_forward/` (inglês)](tools/sms_forward/README.md) |
| **Jurídico** | [Privacidade, segurança e a lei](docs/en/PRIVACY_AND_LEGAL.md) · [Aviso legal](LEGAL.md) · [Licença comercial](COMMERCIAL_LICENSE.md) · [Explicação da licença](LICENSING.md) |

## Perguntas frequentes

**O SIM pode ficar no celular principal?** Pode. Encaminhe as ligações não atendidas para o número do celular reserva. O principal toca primeiro, e só as que você não atende vão para a IA. As ligações que a IA faz por você, e as retornadas, mostram então o número do celular reserva. Isso é o encaminhamento da operadora, não um interruptor do console.

**Precisa de root? Um iPhone serve?** Precisa. O Android só deixa um app de sistema com privilégio colocar som dentro da ligação. Um iPhone não serve. Os modelos que funcionam estão em [Quais celulares](docs/en/PHONE.md#which-phones-work).

**Dá para usar offline, sem o Google?** Não. As ligações passam pelo Gemini Live. É preciso rede e uma chave. Veja o [Roteiro](docs/en/ROADMAP.md).

**É legal deixar uma IA atender o telefone?** Depende de onde você está e de onde a outra pessoa está. “Assistente de IA” diz que é uma IA assim que começa a falar. “Como se fosse eu” fala como você. Leia antes [Privacidade, segurança e a lei](docs/en/PRIVACY_AND_LEGAL.md).

Mais perguntas: [Solução de problemas](docs/en/TROUBLESHOOTING.md#common-questions).

## Use com responsabilidade

- Gravar ligações, dizer que é uma IA e discar sozinho mudam de lugar para lugar. Antes de começar, confira onde você está e onde a outra pessoa está.
- A IA não aceita pagamento, contrato, senha nem código de verificação. Leia os resumos e o resultado das ligações que ela fez por você.
- As ligações que ela faz por você nunca são de emergência.
- O root pode anular a garantia. Use um celular reserva.

## Licença

Licença dupla (© 2026 h4lo-void; veja [LICENSING.md](LICENSING.md)):

- Uso comunitário: [AGPL-3.0-only](LICENSE). Se outras pessoas usarem uma versão modificada pela rede ou por uma linha telefônica, o código-fonte correspondente tem de ser publicado.
- Se não quiser abrir o código sob a AGPL: veja [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md).

O software é fornecido no estado em que se encontra, sem garantia. Quem o escreveu não opera um serviço por você e não recebe as suas ligações. Leia [LEGAL.md](LEGAL.md) antes de usar. As licenças de terceiros estão em [NOTICE.md](NOTICE.md). O [cretula](https://github.com/cretula/cretula), usado para ler os pacotes de dados, é outro projeto da mesma pessoa, com licença própria, e não faz parte do Bageo. Este projeto não tem vínculo com a Google LLC. Pixel, Android e Gemini são marcas da Google LLC.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
