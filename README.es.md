<p align="center">
  <img src="docs/images/banner.en.svg" width="900" alt="Bageo: tu número, contestado por una IA.">
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <strong>Español</strong> · <a href="README.fr.md">Français</a> · <a href="README.de.md">Deutsch</a> · <a href="README.pt.md">Português</a>
</p>

<p align="center">
  <a href="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml"><img src="https://github.com/h4lo-void/bageo-call/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/h4lo-void/bageo-call/releases/tag/v2.7.6"><img src="https://img.shields.io/badge/release-v2.7.6-brightgreen.svg" alt="Versión v2.7.6"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg" alt="Licencia: AGPL-3.0-only"></a>
  <a href="COMMERCIAL_LICENSE.md"><img src="https://img.shields.io/badge/commercial-dual%20license-gold.svg" alt="Licencia comercial disponible"></a>
</p>

Bageo contesta las llamadas de tu propio número y también puede llamar por ti. Lo alojas tú y el código es abierto. Hace falta un Android con root, con tu SIM dentro, y tu propia clave de Gemini. El nombre viene del miná crestado (八哥, bāgē), un pájaro que aprende a hablar como la gente que tiene cerca.

## Qué hace

- **Contesta llamadas.** Deja que suene una vez y descuelga con el estilo de respuesta que elegiste. Cuelga cuando la otra persona se despide.
- **Para ventas y estafas.** Con «Entretenerlos» activado, la IA sigue preguntando, no da datos y no acepta nada.
- **Llama por ti.** Escribe lo que hay que hacer y las alternativas que te sirvan, como «a las siete, o a las ocho si está lleno». Solo acepta lo que hayas escrito, nunca una señal ni un cargo extra, y no te consulta durante la llamada. Si no es posible, el resultado dice por qué.
- **Responde en el idioma de quien llama.** Solo idiomas que el modelo de voz admite de forma oficial. Cuántos hay y cómo elegir cantonés: [Funciones](docs/en/FEATURES.md#nine-languages-two-sims-transcripts-with-a-translation).

Cómo se configura cada cosa: [Funciones](docs/en/FEATURES.md).

## Cómo instalarlo

Hay dos formas. Instala un solo módulo en el teléfono. Si instalas uno, el otro se quita en el siguiente reinicio. No descomprimas el zip ni instales el `base.apk` de dentro como una app normal.

**Un ordenador y un teléfono.** Descárgalo en [Releases](https://github.com/h4lo-void/bageo-call/releases):

| Sistema | Archivo |
|---|---|
| Windows | `bageo-call-<version>-windows-x64-setup.exe` |
| macOS (chip de Apple) | `bageo-call-<version>-macos-arm64.dmg` |
| macOS (Intel) | `bageo-call-<version>-macos-x64.dmg` |
| Linux (x64) | `bageo-call-<version>-linux-x64.tar.gz` |
| Linux (ARM64) | `bageo-call-<version>-linux-arm64.tar.gz` |

En el teléfono, instala `bageo-phone-module-<version>.zip` con KernelSU o Magisk (ID del módulo `pixelcallai_uplink`). También puedes usar la imagen `bageo/bageo-call` o `ghcr.io/h4lo-void/bageo-call` y emparejar el teléfono por IP. Mira [Primeros pasos](docs/en/GETTING_STARTED.md#with-docker).

**Solo el teléfono.** Bageo entero se ejecuta en ese Android con root. No hace falta otro ordenador. Instala igual `bageo-phone-standalone-<version>.zip` con KernelSU o Magisk (ID del módulo `bageo_ai_call_agent`; el gestor muestra Bageo AI Call Agent). [Presentación completa](store/kernelsu/README.md).

## Inicio rápido

Si el teléfono ya tiene root, estos cinco pasos van de la descarga a la primera llamada. Si te atascas, mira [Primeros pasos](docs/en/GETTING_STARTED.md).

1. Instala Bageo y ábrelo. En Windows, haz clic en el acceso directo «Bageo». En macOS, arrastra Bageo a Aplicaciones y ábrelo. En Linux, descomprímelo y ejecuta `./start.sh`. Para dejarlo en segundo plano: `./start.sh --install-service`. La consola está en <http://localhost:8787/>. Cuando pongas una contraseña, la misma Wi-Fi también puede usar <http://bageo.local/>.
2. En «Ajustes → Lo básico», rellena «Clave de API de Gemini», «Tu nombre» e «Idioma». La clave se pide en [Google AI Studio](https://aistudio.google.com/apikey). La cuota está en [Primeros pasos](docs/en/GETTING_STARTED.md#1-what-you-need).
3. Elige una voz. El menú solo lista unas pocas recomendadas para tu zona. El resto se busca en el cuadro de búsqueda. Si ya hay una muestra, pulsa «Probar». Si no, pulsa «Crear muestra». Mira [Funciones](docs/en/FEATURES.md#voices).
4. Instala el módulo de arriba en el teléfono, reinicia, abre la app Bageo, termina los pasos de configuración y conecta el USB.
5. Llama a este número desde otro teléfono.

## Documentación

| | |
|---|---|
| **Empezar** | [Primeros pasos](docs/en/GETTING_STARTED.md) · [Configuración del teléfono](docs/en/PHONE.md) · [Solución de problemas](docs/en/TROUBLESHOOTING.md) |
| **Uso** | [Funciones](docs/en/FEATURES.md) · [Comandos del chat](docs/en/CHAT_COMMANDS.md) · [Escribir indicaciones](docs/en/PROMPTS.md) · [Referencia de ajustes](docs/en/SETTINGS.md) · [Avisos](docs/en/NOTIFICATIONS.md) |
| **A fondo** | [Arquitectura](docs/en/ARCHITECTURE.md) · [API](docs/en/API.md) · [MCP](docs/en/MCP.md) · [Hoja de ruta](docs/en/ROADMAP.md) · [Registro de cambios](CHANGELOG.md) · [`android/` (inglés)](android/README.md) · [`tools/sms_forward/` (inglés)](tools/sms_forward/README.md) |
| **Legal** | [Privacidad, seguridad y la ley](docs/en/PRIVACY_AND_LEGAL.md) · [Aviso legal](LEGAL.md) · [Licencia comercial](COMMERCIAL_LICENSE.md) · [Explicación de la licencia](LICENSING.md) |

## Preguntas frecuentes

**¿La SIM puede quedarse en el teléfono principal?** Sí. Desvía las llamadas que no contestes al número del teléfono de reserva. El principal suena primero y solo las que no atiendes pasan a la IA. Las llamadas que la IA hace por ti, y las devoluciones, muestran entonces el número del teléfono de reserva. Eso es el desvío de tu operadora, no un interruptor de la consola.

**¿Hace falta root? ¿Sirve un iPhone?** Hace falta. Android solo deja que una app de sistema con privilegios meta el sonido en la llamada. Un iPhone no sirve. Los modelos que funcionan están en [Qué teléfonos](docs/en/PHONE.md#which-phones-work).

**¿Puede funcionar sin conexión y sin Google?** No. Las llamadas pasan por Gemini Live. Hacen falta red y una clave. Mira la [Hoja de ruta](docs/en/ROADMAP.md).

**¿Es legal dejar que una IA conteste el teléfono?** Depende de dónde estés tú y dónde esté la otra persona. «Asistente de IA» dice que es una IA en cuanto habla. «Como yo» habla como tú. Lee antes [Privacidad, seguridad y la ley](docs/en/PRIVACY_AND_LEGAL.md).

Más preguntas: [Solución de problemas](docs/en/TROUBLESHOOTING.md#common-questions).

## Úsalo con responsabilidad

- Grabar llamadas, decir que es una IA y marcar solo varían según el lugar. Antes de empezar, mira las normas de donde estás tú y de donde está la otra persona.
- La IA no acepta pagos, contratos, contraseñas ni códigos de verificación. Revisa los resúmenes y el resultado de las llamadas que hizo por ti.
- Las llamadas que hace por ti nunca son de emergencia.
- El root puede anular la garantía. Usa un teléfono de reserva.

## Licencia

Licencia dual (© 2026 h4lo-void; mira [LICENSING.md](LICENSING.md)):

- Uso comunitario: [AGPL-3.0-only](LICENSE). Si otras personas usan una versión modificada por red o por línea telefónica, hay que publicar el código fuente correspondiente.
- Si no quieres abrir el código bajo la AGPL: mira [COMMERCIAL_LICENSE.md](COMMERCIAL_LICENSE.md).

El software se ofrece tal cual, sin garantía. Quien lo escribió no opera un servicio por ti ni recibe tus llamadas. Lee [LEGAL.md](LEGAL.md) antes de usarlo. Las licencias de terceros están en [NOTICE.md](NOTICE.md). [cretula](https://github.com/cretula/cretula), que lee los paquetes de datos, es otro proyecto de la misma persona, con su propia licencia, y no forma parte de Bageo. Este proyecto no está vinculado a Google LLC. Pixel, Android y Gemini son marcas de Google LLC.

<!-- SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call> -->
