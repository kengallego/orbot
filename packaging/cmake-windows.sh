#!/bin/sh
# ggml names its libraries "ggml.a" on Windows and Rust looks for "libggml.a": they are left under both names.
cmake "$@" || exit
[ "$1" = --build ] || exit 0
for a in "$2"/ggml/src/ggml*.a; do cp "$a" "${a%/*}/lib${a##*/}"; done
