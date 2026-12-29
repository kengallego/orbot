<div align="center">

<img src="docs/tarjeta.gif" width="420" alt="La tarjeta de Orbot en la Playdate: la primera O es una bola que respira">

**Habla con Claude o con Codex desde una Playdate.**

Mantén A, pregunta en voz alta y escucha la respuesta. En inglés, español y japonés.

[**Descargar**](../../releases/latest) · [Instalar](#instalar) · [Usar](#usar) · [Seguridad](#seguridad) · [Desarrollo](#desarrollo)

</div>

La consola graba y reproduce. Tu ordenador transcribe, pregunta a **Claude Code** o a **Codex** con tu propia sesión, y lee la
respuesta en voz alta. No hay cuentas nuevas ni claves de API: cada persona usa su ordenador y su suscripción.

<div align="center">
<img src="docs/demo.gif" width="400" alt="Una pregunta completa: la bola espera, escucha, piensa y responde">
</div>

## Cómo es

La bola cuenta qué está pasando.

| Esperando | Te escucha |
|:---:|:---:|
| <img src="docs/espera.png" width="380" alt="Bola quieta con el texto «Mantén A para hablar»"> | <img src="docs/habla-tu.png" width="380" alt="Bola grande y redonda con el texto «Te escucho»"> |
| **Piensa** | **Responde** |
| <img src="docs/piensa.png" width="380" alt="Dos bolas pequeñas que giran con el texto «Pensando»"> | <img src="docs/responde.png" width="380" alt="Bola grande con el borde deformado por la voz"> |

| Modo texto | Historial |
|:---:|:---:|
| <img src="docs/texto.png" width="380" alt="La charla en burbujas: la persona a la derecha en negro y la IA a la izquierda"> | <img src="docs/historial.png" width="380" alt="Lista de charlas guardadas de Claude y Codex, con carpeta y antigüedad"> |
| **Idiomas** | **Emparejar** |
| <img src="docs/idiomas.png" width="380" alt="Lista de idiomas: English, Español y japonés"> | <img src="docs/codigo.png" width="380" alt="Código de 9 cifras para escribir en el ordenador"> |

<sub>Capturas de la app de la consola, con una charla de ejemplo.</sub>

## Instalar

Hace falta una Playdate con wifi y un ordenador con [Claude Code](https://code.claude.com/docs/en/quickstart) o
[Codex](https://developers.openai.com/codex/cli) instalado y con la sesión iniciada.

<img src="docs/ventana.png" width="330" align="right" alt="La ventana de Orbot en el ordenador: código de la Playdate, carpeta y permisos">

**1. En la Playdate.** Descarga `Orbot.pdx.zip` de la [última versión](../../releases/latest), súbelo a
[play.date/account/sideload](https://play.date/account/sideload/) e instálalo desde Ajustes → Games en la consola.

**2. En el ordenador.** Descarga el tuyo y ábrelo:

| Sistema | Archivo | Si avisa al abrirlo |
|---|---|---|
| Mac 12 o posterior | `Orbot-Mac.zip` | Ajustes del Sistema → Privacidad y seguridad → Abrir igualmente |
| Windows 10 o posterior | `Orbot-Windows.exe` | Más información → Ejecutar de todas formas |
| Linux x86-64 (Ubuntu 22.04, Debian 12 o posterior) | `Orbot-Linux.tar.gz` | — |

El aviso sale porque los programas no están firmados.

**3. Elige la carpeta** que podrá ver la IA. La primera vez se descargan las voces: unos 575 MB en un Mac con Apple Silicon,
190 MB en un Mac con Intel y 360 MB en Windows y Linux.

**4. Escribe el código** de 9 cifras que muestra la consola. Solo la primera vez.

Deja Orbot abierto en el ordenador mientras uses la Playdate.

<br clear="right">

## Usar

| Control | Qué hace |
|---|---|
| **A** (mantener) | Hablar; al soltar, se envía |
| **B** | Interrumpir la respuesta, o volver |
| **Cruceta izquierda** | Abrir el historial |
| **Manivela** | Recorrer las listas y la charla en modo texto |

En el menú de la consola:

- **Modo texto**: muestra la charla escrita. Abajo del todo, la vista acompaña al texto nuevo.
- **Idiomas** (*Languages* en inglés): inglés, por defecto, español o japonés. Cambia lo que entiende, lo que dice y los
  textos de la consola. El menú lo dibuja el sistema, así que en japonés sigue en inglés.

El **historial** reúne las 30 últimas charlas de Claude Code y Codex en la carpeta permitida, también las empezadas en el
ordenador. Las que no empezó Orbot se continúan en una copia, sin tocar la original. Arriba se empieza una charla nueva con cada
IA; al final está la opción de conectar con otro ordenador.

## Seguridad

- **Por defecto no modifica nada.** Claude solo lee la carpeta elegida, sin `.env` ni claves, y busca en internet.
- Codex trabaja con órdenes dentro de su zona protegida, sin red. Puede **leer** archivos de fuera de la carpeta.
- **Los cambios se permiten solo desde el ordenador.** Con ellos, los dos escriben únicamente en la carpeta de la charla. Claude
  no ejecuta órdenes ni toca `.env`; Codex sí puede hacer las dos cosas, dentro de ella.
- **La charla va cifrada de extremo a extremo** entre la consola y el ordenador. El puente ve cuándo y cuánto se habla, no qué.
- Las 5 últimas cifras del código no pasan por el puente, y cada fallo lo cambia.
- La voz se transcribe y se genera en tu ordenador. A la IA le llega el texto.
- Para olvidar las consolas en un Mac, borra `~/Library/Application Support/Orbot/consolas.json` con Orbot cerrado.

## Estado

| | Comprobado |
|---|---|
| Playdate | Las versiones hasta la 0.7, en una consola real. Lo posterior, con la consola simulada |
| Mac | Charla completa con Claude y con Codex en Apple Silicon; Intel, emulado |
| Linux | Charla completa en un contenedor, con una IA simulada |
| Windows | Arranca y descarga en un emulador. **Falta probar la ventana, la voz y una charla en un PC real** |

Los textos en japonés están sin revisar por alguien que lo hable.

---

## Desarrollo

```mermaid
flowchart LR
    P["Playdate<br><code>playdate/</code> · C"] <-->|"WebSocket, cifrado propio"| N["Puente<br><code>puente/</code> · Cloudflare Worker"]
    N <-->|"WebSocket, TLS"| O["Ordenador<br><code>mac/</code> · Rust"]
    O --> W["Whisper<br>transcribe"]
    O --> I["Claude Code<br>o Codex"]
    O --> V["say, Piper<br>o jbonsai<br>hablan"]
```

| Carpeta | Qué hay |
|---|---|
| `playdate/` | La app de la consola. `tarjeta.py` dibuja la tarjeta y el icono; `fuente.py`, las letras |
| `mac/` | El programa del ordenador, para los tres sistemas |
| `puente/` | El Worker que une los dos, dentro del plan gratuito |
| `paquetes/` | Lo necesario para empaquetar en Mac, Windows y Linux |

### Compilar

Hacen falta un Mac, Rust, el [Playdate SDK](https://play.date/dev/) en `~/Developer/PlaydateSDK`, el compilador `arm-none-eabi-gcc`
y `brew install cmake`.

```sh
./construir.sh    # la consola: playdate/Orbot.pdx.zip
./arrancar.sh     # compila y abre el programa en este Mac
./publicar.sh     # los tres programas, en publicar/ (necesita Docker)
```

Con `ORBOT_FIRMA="Developer ID Application: …"`, `publicar.sh` firma el de Mac con una cuenta de desarrollo de Apple.

### Tu propio puente

`puente.txt` tiene la dirección que usan la consola y el ordenador. Para usar otra:

```sh
cd puente && npm install
npx wrangler dev --port 8792                # en local
npx wrangler login && npx wrangler deploy
```

Escribe en `puente.txt` el dominio que muestre, sin `https://`, y vuelve a compilar la consola y el ordenador.

### Ajustes

Estas variables mandan sobre la ventana. `orbot --terminal` lo abre sin ella.

| Variable | Qué cambia |
|---|---|
| `ORBOT_CARPETA` | Carpeta que puede ver la IA |
| `ORBOT_CAMBIOS=si` | Permite modificar archivos de esa carpeta |
| `ORBOT_IA` | `claude` (por defecto) o `codex`, para las charlas nuevas |
| `ORBOT_MODELO`, `ORBOT_MODELO_CODEX` | El modelo. En Claude, `haiku` por defecto, el más rápido |
| `ORBOT_VOZ`, `ORBOT_VOZ_INGLES`, `ORBOT_VOZ_JAPONES` | Voces de `say -v '?'` (Mónica, Samantha y Kyoko) o, fuera del Mac, de Piper y un `.htsvoice` en japonés |
| `ORBOT_IDIOMA` | `es` o `en`, para la ventana |
| `ORBOT_PUENTE`, `ORBOT_DATOS`, `ORBOT_WHISPER` | Dirección del puente, carpeta de datos y ruta del modelo |

### Pruebas

`cargo test` en `mac/`. `playdate/pruebas/banco.sh carpeta` ejecuta la app real de la consola en el Mac, contra un puente y un Orbot
abiertos. La carpeta lleva `servidor.txt` (la dirección del puente) y `voz.mulaw`, una pregunta en μ-law a 14.700 Hz.
`ORBOT_GUION` simula botones (ver `demo` en `main.c`), `ORBOT_QUIETO=1` la deja conectada sin hablar y `ORBOT_FOTO_MS` elige cada
cuánto guarda una captura.

## Créditos

- [Whisper](https://github.com/ggml-org/whisper.cpp) (MIT), [Piper](https://github.com/rhasspy/piper) (MIT) y
  [Monocypher](https://monocypher.org) (CC0 o BSD).
- Letra Roobert, del Playdate SDK. Letra japonesa [DotGothic16](https://github.com/fontworks-fonts/DotGothic16) (SIL OFL 1.1).
- Voces: davefx (CC0), LJ Speech (dominio público) y
  [HTS voice tohoku-f01](https://github.com/icn-lab/htsvoice-tohoku-f01), © 2015 Ito-Nose Laboratory, Tohoku University
  ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
- Japonés: [jpreprocess](https://github.com/jpreprocess/jpreprocess), [jbonsai](https://github.com/jpreprocess/jbonsai) y
  NAIST-jdic (BSD).

Orbot es un proyecto personal, sin relación con Panic, Anthropic ni OpenAI.
