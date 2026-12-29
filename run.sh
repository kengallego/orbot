#!/bin/zsh
# Builds if needed and starts Orbot on the Mac.
cd "${0:A:h}/computer" && cargo build --release --quiet && exec target/release/orbot "$@"
