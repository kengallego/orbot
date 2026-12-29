#!/bin/zsh
# Usage: tests/bench.sh folder   (the folder holds server.txt and voice.mulaw)
set -e
cd "${0:A:h}/.."
D="${1:A}"
S="$(brew --prefix openssl@3)"
python3 tests/glyphs.py > tests/glyphs.h
cc -O2 -Wno-unused -DTARGET_SIMULATOR=1 -DTARGET_EXTENSION=1 "-DORBOT_DEMO=\"$D\"" -I"${PLAYDATE_SDK_PATH:-$HOME/Developer/PlaydateSDK}/C_API" -I"$S/include" -L"$S/lib" -lssl -lcrypto -o "$D/bench" tests/bench.c src/monocypher.c
"$D/bench"
