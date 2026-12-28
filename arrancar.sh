#!/bin/zsh
# Compila si hace falta y arranca Orbot en el Mac.
cd "${0:A:h}/mac" && cargo build --release --quiet && exec target/release/orbot "$@"
