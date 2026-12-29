#!/bin/zsh
# Creates playdate/Orbot.pdx.zip, the same for everyone, with the address in bridge.txt.
set -e
cd "${0:A:h}/playdate"
export PLAYDATE_SDK_PATH="${PLAYDATE_SDK_PATH:-$HOME/Developer/PlaydateSDK}"
cp ../bridge.txt Source/server.txt
mkdir -p Source/crank # the official crank indicator, from the SDK
for pair in crank-notice-bubble-1x:bubble crank-notice-text-1x:text crank-frames-1x-table-52-38:turn-table-52-38; do
	cp "$PLAYDATE_SDK_PATH/CoreLibs/assets/crank/${pair%%:*}.png" "Source/crank/${pair##*:}.png"
done
make > /dev/null
rm -f Orbot.pdx.zip.new
zip -qrX Orbot.pdx.zip.new Orbot.pdx && mv Orbot.pdx.zip.new Orbot.pdx.zip
echo "Ready: playdate/Orbot.pdx.zip, it will connect to $(cat ../bridge.txt)"
