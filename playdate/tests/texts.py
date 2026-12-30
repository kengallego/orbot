"""Checks that every text has its characters in the font and fits on the screen. Usage: python3 playdate/tests/texts.py"""
import os, re, sys
from pathlib import Path

folder = Path(__file__).parent.parent
sdk = Path(os.environ.get("PLAYDATE_SDK_PATH", Path.home() / "Developer/PlaydateSDK"))

def widths(font):
    found = {}
    for l in font.read_text("utf8").split("\n"):
        if m := re.fullmatch(r"(\S|space)\s+(\d+)", l):
            found.setdefault(" " if m[1] == "space" else m[1], int(m[2]) + 1)
    return found

width, small = widths(folder / "Source/fonts/Orbot.fnt"), widths(sdk / "Resources/Fonts/Roobert/Roobert-10-Bold.fnt")

limits = {k: 115 for k in ("CHECK_OK", "CHECK_TRYING", "CHECK_NOT_ALLOWED", "CHECK_TIMED_OUT", "CHECK_NO_ANSWER")}
limits |= {"B_TO_STOP": 280, "THINKING": 280, "LISTENING": 280}
limits |= {k: 364 for k in ("NEW_CHAT", "NEW_CHAT_CODEX", "NEW_CHAT_CLAUDE", "SURE", "OTHER_COMPUTER", "WILL_FORGET", "NOT_RESPONDING")}
by_the_system = ("WHY_MIC", "WHY_CHECK", "WHY_NETWORK", "TEXT_MODE", "LANGUAGE_LIST")
failures, language, room = [], "", {}
for l in (folder / "src/texts.h").read_text("utf8").split("\n"):
    if m := re.match(r"\t\[(\w+)\] = \{$", l):
        language = m[1]
    if m := re.match(r'\t\t\[T_(\w+)\] = "(.*)",', l):
        key, text = m.groups()
        if missing := {c for c in text if c not in width}:
            failures.append(f"{language} {key}: the font lacks {missing}")
            continue
        w = sum((small if key == "HISTORY" and text.isascii() else width)[c] for c in text)
        room.setdefault(language, {})[key] = w
        if key not in by_the_system and w > limits.get(key, 384):
            failures.append(f"{language} {key}: {w} px of {limits.get(key, 384)}")
        if len(text.encode()) > 60:
            failures.append(f"{language} {key}: {len(text.encode())} bytes")
for language, w in room.items():
    if 25 + w["HISTORY"] + 8 > (400 - w["HOLD_A"]) / 2:
        failures.append(f"{language}: HISTORY touches HOLD_A")
print("\n".join(failures) or f"{len(room)} languages: everything fits")
sys.exit(bool(failures))
