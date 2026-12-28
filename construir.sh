#!/bin/zsh
# Crea playdate/Orbot.pdx.zip, igual para todo el mundo, con la dirección de puente.txt.
set -e
cd "${0:A:h}/playdate"
export PLAYDATE_SDK_PATH="${PLAYDATE_SDK_PATH:-$HOME/Developer/PlaydateSDK}"
cp ../puente.txt Source/servidor.txt
mkdir -p Source/manivela # el indicador oficial de manivela, del SDK
for par in crank-notice-bubble-1x:globo crank-notice-text-1x:texto crank-frames-1x-table-52-38:giro-table-52-38; do
	cp "$PLAYDATE_SDK_PATH/CoreLibs/assets/crank/${par%%:*}.png" "Source/manivela/${par##*:}.png"
done
make > /dev/null
rm -f Orbot.pdx.zip.nuevo
zip -qrX Orbot.pdx.zip.nuevo Orbot.pdx && mv Orbot.pdx.zip.nuevo Orbot.pdx.zip
echo "Lista: playdate/Orbot.pdx.zip, conectará con $(cat ../puente.txt)"
