<div align="center">

<img src="docs/card.gif" width="420" alt="Orbot's card on the Playdate: the first O is a ball that breathes">

**Talk to Claude or Codex from a Playdate.**

Hold A, ask out loud and listen to the answer. In English, Spanish and Japanese.

[**Download**](../../releases/latest)

<img src="docs/demo.gif" width="400" alt="A complete question: the ball waits, listens, thinks and answers">

</div>

Orbot uses the **Claude Code** or **Codex** already on your computer, with your own session. No new accounts, no API keys.

## Install

You need a Playdate with Wi-Fi and a computer with [Claude Code](https://code.claude.com/docs/en/quickstart) or
[Codex](https://developers.openai.com/codex/cli) installed and signed in.

1. **Playdate:** upload `Orbot.pdx.zip` to [play.date/account/sideload](https://play.date/account/sideload/) and install it from
   Settings → Games.
2. **Computer:** open `Orbot-Mac.zip`, `Orbot-Windows.exe` or `Orbot-Linux.tar.gz`. All of them are in the
   [latest release](../../releases/latest).
3. **Choose** the folder the AI can see, and tick Claude, Codex or both.
4. **Pair:** type the code shown on the Playdate. Only the first time.

<div align="center">
<img src="docs/pairing.png" width="380" alt="The Playdate shows a 9-digit code"> &nbsp;
<img src="docs/window.png" width="230" alt="Orbot's window on the computer, where the code is typed">
</div>

Keep Orbot open on the computer while you use the Playdate.

## Use

| Control | What it does |
|---|---|
| **A** (hold) | Talk; it is sent when you let go |
| **B** | Interrupt the answer, or go back |
| **D-pad left** | History and new chats |
| **Crank** | Scroll |

**Text mode** and **Languages** are in the console's menu. Orbot answers in the language you speak: English, Spanish, French,
German, Italian, Portuguese, Dutch, Polish, Turkish, Russian, Japanese, Chinese or Korean. When it isn't clear, it uses the one chosen in Languages.
On Windows and Linux, answers in Chinese and Korean are only read: there is no free voice for them yet.

By default, Orbot changes nothing on your computer.

## More

<details>
<summary><b>If your system warns you when opening it</b></summary>

The programs are not signed.

- **Mac** (12 or later): System Settings → Privacy & Security → Open Anyway.
- **Windows** (10 or later): More info → Run anyway.

Linux needs x86-64 and Ubuntu 22.04, Debian 12 or later. The first time, the voices are downloaded: about 575 MB on a Mac with Apple
Silicon, 190 MB on an Intel Mac and 280 MB on Windows and Linux, plus 63 MB for each other language the first time you use it.

</details>

<details>
<summary><b>Chats and history</b></summary>

The history gathers the last 30 Claude Code and Codex chats in the allowed folder, including those started on the computer. The ones
Orbot didn't start continue as a copy, leaving the original untouched.

The Playdate only offers the AIs ticked on the computer: with both, you choose between Claude and Codex for each new chat.

</details>

<details>
<summary><b>Security and privacy</b></summary>

- **By default it changes nothing.** Claude only reads the chosen folder, without `.env` files or keys, and searches the web.
- Codex works with commands inside its sandbox, with no network. It can **read** files outside the folder.
- **Changes can only be allowed from the computer.** With them on, both write only inside the chat's folder. Claude doesn't run
  commands or touch `.env`; Codex can do both, inside it.
- **The chat is end-to-end encrypted** between the console and the computer. The bridge sees when and how much you talk, not what.
- The last 5 digits of the code don't go through the bridge, and every failed attempt changes it.
- Your voice is transcribed and generated on your computer. The AI receives the text.
- To forget the paired consoles on a Mac, delete `~/Library/Application Support/Orbot/consoles.json` with Orbot closed.

</details>

<details>
<summary><b>What has been tested</b></summary>

| | Tested |
|---|---|
| Playdate | Versions up to 0.7, on a real console. Everything later, with the simulated console |
| Mac | Full chat with Claude and with Codex on Apple Silicon; Intel, emulated |
| Linux | Full chat in a container, with a simulated AI |
| Windows | Starts and downloads in an emulator. **The window, the voice and a chat on a real PC are still untested** |

Only the Spanish texts have been reviewed by a speaker.

</details>

<details>
<summary><b>How it works</b></summary>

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

</details>

<details>
<summary><b>Build</b></summary>

You need a Mac, Rust, the [Playdate SDK](https://play.date/dev/) in `~/Developer/PlaydateSDK`, the `arm-none-eabi-gcc` compiler
and `brew install cmake`.

```sh
./build-console.sh    # the console: playdate/Orbot.pdx.zip
./run.sh              # builds and opens the program on this Mac
./package.sh          # the three programs, in dist/ (needs Docker)
```

With `ORBOT_SIGNATURE="Developer ID Application: …"`, `package.sh` signs the Mac one with an Apple developer account.

</details>

<details>
<summary><b>Your own bridge</b></summary>

`bridge.txt` holds the address used by the console and the computer. To use another one:

```sh
cd bridge && npm install
npx wrangler dev --port 8792                # locally
npx wrangler login && npx wrangler deploy
```

Write the domain it shows in `bridge.txt`, without `https://`, and build the console and the computer program again.

</details>

<details>
<summary><b>Settings</b></summary>

These variables override the window. `orbot --terminal` opens it without one.

| Variable | What it changes |
|---|---|
| `ORBOT_FOLDER` | Folder the AI can see |
| `ORBOT_CHANGES=yes` | Allows modifying files in that folder |
| `ORBOT_AI` | `claude`, `codex` or `both`: the AIs the console can use |
| `ORBOT_MODEL`, `ORBOT_CODEX_MODEL` | The model. For Claude, `haiku` by default, the fastest |
| `ORBOT_VOICE_EN`, `ORBOT_VOICE_FR`… | Voice for each language: one from `say -v '?'` or, outside the Mac, a Piper one placed in the data folder (an `.htsvoice` for Japanese) |
| `ORBOT_LANGUAGE` | `es` or `en`, for the window |
| `ORBOT_BRIDGE`, `ORBOT_DATA`, `ORBOT_WHISPER` | Bridge address, data folder and model path |

</details>

<details>
<summary><b>Tests</b></summary>

`cargo test` in `computer/`. `playdate/tests/texts.py` checks that every text fits on the screen. `playdate/tests/bench.sh folder` runs the real console app on the Mac, against a bridge and an Orbot
that are already open. The folder holds `server.txt` (the bridge address) and `voice.mulaw`, a question in μ-law at 14,700 Hz.
`ORBOT_SCRIPT` simulates buttons (see `demo` in `main.c`), `ORBOT_IDLE=1` leaves it connected without talking and `ORBOT_SHOT_MS`
sets how often it saves a screenshot.

</details>

<details>
<summary><b>Credits</b></summary>

- [Whisper](https://github.com/ggml-org/whisper.cpp) (MIT), [Piper](https://github.com/rhasspy/piper) (MIT) and
  [Monocypher](https://monocypher.org) (CC0 or BSD).
- Roobert font, from the Playdate SDK. Japanese font [DotGothic16](https://github.com/fontworks-fonts/DotGothic16) and Chinese and
  Korean font [Unifont](https://unifoundry.com/unifont/) (both SIL OFL 1.1).
- Voices for [Piper](https://huggingface.co/rhasspy/piper-voices): LJ Speech (public domain),
  [SIWIS](https://datashare.ed.ac.uk/handle/10283/2353) (CC BY 4.0) and davefx, thorsten, paola, faber, pim, gosia, fettah and denis (CC0). Japanese:
  [HTS voice tohoku-f01](https://github.com/icn-lab/htsvoice-tohoku-f01), © 2015 Ito-Nose Laboratory, Tohoku University
  ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
- Japanese: [jpreprocess](https://github.com/jpreprocess/jpreprocess), [jbonsai](https://github.com/jpreprocess/jbonsai) and
  NAIST-jdic (BSD).

</details>

Orbot is a personal project, not affiliated with Panic, Anthropic or OpenAI.
