#!/bin/sh
# ggml llama a sus bibliotecas «ggml.a» en Windows y Rust busca «libggml.a»: se dejan con los dos nombres.
cmake "$@" || exit
[ "$1" = --build ] || exit 0
for a in "$2"/ggml/src/ggml*.a; do cp "$a" "${a%/*}/lib${a##*/}"; done
