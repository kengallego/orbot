#!/bin/zsh
# Uso: pruebas/banco.sh carpeta   (la carpeta contiene servidor.txt y voz.mulaw)
set -e
cd "${0:A:h}/.."
D="${1:A}"
S="$(brew --prefix openssl@3)"
python3 pruebas/glifos.py > pruebas/glifos.h
cc -O2 -Wno-unused -DTARGET_SIMULATOR=1 -DTARGET_EXTENSION=1 "-DORBOT_DEMO=\"$D\"" -I"${PLAYDATE_SDK_PATH:-$HOME/Developer/PlaydateSDK}/C_API" -I"$S/include" -L"$S/lib" -lssl -lcrypto -o "$D/banco" pruebas/banco.c src/monocypher.c
"$D/banco"
