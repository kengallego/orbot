<div align="center">

<img src="docs/card.gif" width="420" alt="Orbot's card on the Playdate: the first O is a ball that breathes">

**Talk to Claude or Codex from a Playdate.**

Hold A, ask out loud and listen to the answer. In English, Spanish and Japanese.

[**Download**](../../releases/latest) · [Install](#install) · [Use](#use) · [Security](#security) · [Development](#development)

</div>

The console records and plays. Your computer transcribes, asks **Claude Code** or **Codex** through your own session, and reads
the answer aloud. No new accounts and no API keys: everyone uses their own computer and their own subscription.

<div align="center">
<img src="docs/demo.gif" width="400" alt="A complete question: the ball waits, listens, thinks and answers">
</div>

## What it looks like

The ball tells you what is going on.

| Waiting | Listening |
|:---:|:---:|
| <img src="docs/idle.png" width="380" alt="Still ball with the text “Hold A to talk”"> | <img src="docs/listening.png" width="380" alt="Large round ball with the text “Listening”"> |
| **Thinking** | **Answering** |
| <img src="docs/thinking.png" width="380" alt="Two small spinning balls with the text “Thinking”"> | <img src="docs/speaking.png" width="380" alt="Large ball with its edge deformed by the voice"> |

| Text mode | History |
|:---:|:---:|
| <img src="docs/text-mode.png" width="380" alt="The chat in bubbles: the person on the right in black and the AI on the left"> | <img src="docs/history.png" width="380" alt="List of saved Claude and Codex chats, with folder and age"> |
| **Languages** | **Pairing** |
| <img src="docs/languages.png" width="380" alt="List of languages: English, Spanish and Japanese"> | <img src="docs/pairing.png" width="380" alt="9-digit code to type on the computer"> |

<sub>Screenshots of the console app, with a sample chat.</sub>

## Install

You need a Playdate with Wi-Fi and a computer with [Claude Code](https://code.claude.com/docs/en/quickstart) or
[Codex](https://developers.openai.com/codex/cli) installed and signed in.

<img src="docs/window.png" width="330" align="right" alt="Orbot's window on the computer: Playdate code, folder and permissions">

**1. On the Playdate.** Download `Orbot.pdx.zip` from the [latest release](../../releases/latest), upload it to
[play.date/account/sideload](https://play.date/account/sideload/) and install it from Settings → Games on the console.

**2. On the computer.** Download yours and open it:

| System | File | If it warns you on opening |
|---|---|---|
| Mac 12 or later | `Orbot-Mac.zip` | System Settings → Privacy & Security → Open Anyway |
| Windows 10 or later | `Orbot-Windows.exe` | More info → Run anyway |
| Linux x86-64 (Ubuntu 22.04, Debian 12 or later) | `Orbot-Linux.tar.gz` | — |

The warning appears because the programs are not signed.

**3. Choose the folder** the AI will be able to see. The voices are downloaded the first time: about 575 MB on a Mac with Apple
Silicon, 190 MB on an Intel Mac and 360 MB on Windows and Linux.

**4. Type the code** of 9 digits shown on the console. Only the first time.

Keep Orbot open on the computer while you use the Playdate.

<br clear="right">

## Use

| Control | What it does |
|---|---|
| **A** (hold) | Talk; it is sent when you let go |
| **B** | Interrupt the answer, or go back |
| **D-pad left** | Open the history |
| **Crank** | Scroll through lists and the chat in text mode |

In the console's menu:

- **Text mode**: shows the written chat. At the very bottom, the view follows the new text.
- **Languages** (*Idiomas* in Spanish): English, the default, Spanish or Japanese. It changes what Orbot understands, what it says
  and the console's texts. The menu is drawn by the system, so in Japanese it stays in English.

The **history** gathers the last 30 Claude Code and Codex chats in the allowed folder, including those started on the computer.
The ones Orbot didn't start continue as a copy, leaving the original untouched. At the top you start a new chat with each AI; at the
end there is the option to connect to another computer.

## Security

- **By default it changes nothing.** Claude only reads the chosen folder, without `.env` files or keys, and searches the web.
- Codex works with commands inside its sandbox, with no network. It can **read** files outside the folder.
- **Changes can only be allowed from the computer.** With them on, both write only inside the chat's folder. Claude doesn't run
  commands or touch `.env`; Codex can do both, inside it.
- **The chat is end-to-end encrypted** between the console and the computer. The bridge sees when and how much you talk, not what.
- The last 5 digits of the code don't go through the bridge, and every failed attempt changes it.
- Your voice is transcribed and generated on your computer. The AI receives the text.
- To forget the paired consoles on a Mac, delete `~/Library/Application Support/Orbot/consoles.json` with Orbot closed.

## Status

| | Tested |
|---|---|
| Playdate | Versions up to 0.7, on a real console. Everything later, with the simulated console |
| Mac | Full chat with Claude and with Codex on Apple Silicon; Intel, emulated |
| Linux | Full chat in a container, with a simulated AI |
| Windows | Starts and downloads in an emulator. **The window, the voice and a chat on a real PC are still untested** |

The Japanese texts haven't been reviewed by a speaker.

---

## Development

```mermaid
flowchart LR
    P["Playdate<br><code>playdate/</code> · C"] <-->|"WebSocket, own encryption"| N["Bridge<br><code>bridge/</code> · Cloudflare Worker"]
    N <-->|"WebSocket, TLS"| O["Computer<br><code>computer/</code> · Rust"]
    O --> W["Whisper<br>transcribes"]
    O --> I["Claude Code<br>or Codex"]
    O --> V["say, Piper<br>or jbonsai<br>speak"]
```

| Folder | What's in it |
|---|---|
| `playdate/` | The console app. `card.py` draws the card and the icon; `font.py`, the characters |
| `computer/` | The computer program, for all three systems |
| `bridge/` | The Worker that joins the two, within the free plan |
| `packaging/` | What is needed to package for Mac, Windows and Linux |

### Build

You need a Mac, Rust, the [Playdate SDK](https://play.date/dev/) in `~/Developer/PlaydateSDK`, the `arm-none-eabi-gcc` compiler
and `brew install cmake`.

```sh
./build-console.sh    # the console: playdate/Orbot.pdx.zip
./run.sh              # builds and opens the program on this Mac
./package.sh          # the three programs, in dist/ (needs Docker)
```

With `ORBOT_SIGNATURE="Developer ID Application: …"`, `package.sh` signs the Mac one with an Apple developer account.

### Your own bridge

`bridge.txt` holds the address used by the console and the computer. To use another one:

```sh
cd bridge && npm install
npx wrangler dev --port 8792                # locally
npx wrangler login && npx wrangler deploy
```

Write the domain it shows in `bridge.txt`, without `https://`, and build the console and the computer program again.

### Settings

These variables override the window. `orbot --terminal` opens it without one.

| Variable | What it changes |
|---|---|
| `ORBOT_FOLDER` | Folder the AI can see |
| `ORBOT_CHANGES=yes` | Allows modifying files in that folder |
| `ORBOT_AI` | `claude` (default) or `codex`, for new chats |
| `ORBOT_MODEL`, `ORBOT_CODEX_MODEL` | The model. For Claude, `haiku` by default, the fastest |
| `ORBOT_VOICE_EN`, `ORBOT_VOICE_ES`, `ORBOT_VOICE_JA` | Voices from `say -v '?'` (Samantha, Mónica and Kyoko) or, outside the Mac, from Piper and an `.htsvoice` for Japanese |
| `ORBOT_LANGUAGE` | `es` or `en`, for the window |
| `ORBOT_BRIDGE`, `ORBOT_DATA`, `ORBOT_WHISPER` | Bridge address, data folder and model path |

### Tests

`cargo test` in `computer/`. `playdate/tests/bench.sh folder` runs the real console app on the Mac, against a bridge and an Orbot
that are already open. The folder holds `server.txt` (the bridge address) and `voice.mulaw`, a question in μ-law at 14,700 Hz.
`ORBOT_SCRIPT` simulates buttons (see `demo` in `main.c`), `ORBOT_IDLE=1` leaves it connected without talking and `ORBOT_SHOT_MS`
sets how often it saves a screenshot.

## Credits

- [Whisper](https://github.com/ggml-org/whisper.cpp) (MIT), [Piper](https://github.com/rhasspy/piper) (MIT) and
  [Monocypher](https://monocypher.org) (CC0 or BSD).
- Roobert font, from the Playdate SDK. Japanese font [DotGothic16](https://github.com/fontworks-fonts/DotGothic16) (SIL OFL 1.1).
- Voices: davefx (CC0), LJ Speech (public domain) and
  [HTS voice tohoku-f01](https://github.com/icn-lab/htsvoice-tohoku-f01), © 2015 Ito-Nose Laboratory, Tohoku University
  ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
- Japanese: [jpreprocess](https://github.com/jpreprocess/jpreprocess), [jbonsai](https://github.com/jpreprocess/jbonsai) and
  NAIST-jdic (BSD).

Orbot is a personal project, not affiliated with Panic, Anthropic or OpenAI.
