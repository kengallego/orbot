# Builds Orbot for Windows and Linux (x86-64) from any computer with Docker.
# Linux needs an old glibc; Windows needs binutils 2.44 or newer: older ones break thread variables under ASLR and the .exe crashes on opening.
ARG BASE=ubuntu:22.04
FROM $BASE
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates git make cmake pkg-config libclang-dev clang \
    gcc g++ gcc-x86-64-linux-gnu g++-x86-64-linux-gnu g++-mingw-w64-x86-64-posix gcc-mingw-w64-x86-64-posix \
    && rm -rf /var/lib/apt/lists/*
# Without the dynamic versions, everything ends up inside the .exe.
RUN find /usr/lib/gcc/x86_64-w64-mingw32 /usr/x86_64-w64-mingw32 -name 'libstdc++.dll.a' -delete -o -name 'libwinpthread.dll.a' -delete -o -name 'libgcc_s.a' -delete
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -t x86_64-unknown-linux-gnu -t x86_64-pc-windows-gnu
ENV PATH=/root/.cargo/bin:$PATH \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc CXX_x86_64_unknown_linux_gnu=x86_64-linux-gnu-g++ \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix \
    CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix
