#!/bin/zsh
# Creates in dist/ the programs to download: Mac (universal), Windows and Linux. Usage: ./package.sh [mac] [windows] [linux]
# Needs a Mac with Docker. The build tools are kept in packaging/.cache.
set -e
cd "${0:A:h}"
root=$PWD; cache=$PWD/packaging/.cache; out=$PWD/dist
version=$(sed -n 's/^version = "\(.*\)"/\1/p' computer/Cargo.toml)
mkdir -p $cache $out
wants() { (( ${#requested} == 0 )) || (( ${requested[(Ie)$1]} )); }
requested=("$@")

# For any processor from the last ten years, not just the one in this computer.
export GGML_NATIVE=OFF
intel=(GGML_SSE42=ON GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON GGML_BMI2=ON)

if wants mac; then
	export RUSTUP_HOME=$cache/rustup CARGO_HOME=$cache/cargo MACOSX_DEPLOYMENT_TARGET=12.0
	[[ -x $CARGO_HOME/bin/cargo ]] || curl -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal
	$CARGO_HOME/bin/rustup -q target add aarch64-apple-darwin x86_64-apple-darwin
	build() { PATH=$CARGO_HOME/bin:$PATH env "${@:2}" cargo build --release --locked --manifest-path computer/Cargo.toml --target $1 --target-dir $cache/mac; }
	build aarch64-apple-darwin CMAKE_OSX_ARCHITECTURES=arm64
	build x86_64-apple-darwin CMAKE_OSX_ARCHITECTURES=x86_64 CMAKE_SYSTEM_NAME=Darwin CMAKE_SYSTEM_PROCESSOR=x86_64 $intel
	app=$cache/Orbot.app
	rm -rf $app; mkdir -p $app/Contents/{MacOS,Resources}
	lipo -create $cache/mac/{aarch64,x86_64}-apple-darwin/release/orbot -output $app/Contents/MacOS/Orbot
	cp packaging/orbot.icns $app/Contents/Resources/
	sed "s/VERSION/$version/" packaging/Info.plist > $app/Contents/Info.plist
	codesign --force --sign "${ORBOT_SIGNATURE:--}" $app
	rm -f $out/Orbot-Mac.zip
	ditto -c -k --keepParent $app $out/Orbot-Mac.zip
fi

in_docker() { # target, variables…
	docker run --rm -v $root:/orbot:ro -v orbot-cargo:/root/.cargo/registry -v $cache/$1:/output -w /orbot/computer \
		-e GGML_NATIVE=OFF ${intel/#/-e} "${@:2}" orbot-build-$1 cargo build --release --locked --target $1 --target-dir /output
}
if wants windows; then
	docker build -q -t orbot-build-x86_64-pc-windows-gnu --build-arg BASE=debian:trixie packaging > /dev/null
	# Without that vector setting, gcc for Windows generates code that can crash with AVX. And its headers lack a power saving function from Windows 8.
	avx="-Wa,-muse-unaligned-vector-move -D_WIN32_WINNT=0x0601"
	in_docker x86_64-pc-windows-gnu -e CMAKE=/orbot/packaging/cmake-windows.sh -e CFLAGS_x86_64_pc_windows_gnu=$avx -e CXXFLAGS_x86_64_pc_windows_gnu=$avx \
		-e "BINDGEN_EXTRA_CLANG_ARGS=--target=x86_64-w64-mingw32 --sysroot=/usr/x86_64-w64-mingw32 -I/usr/x86_64-w64-mingw32/include" \
		-e LDFLAGS=-static -e "RUSTFLAGS=-C target-feature=+crt-static -C link-arg=-static"
	cp $cache/x86_64-pc-windows-gnu/x86_64-pc-windows-gnu/release/orbot.exe $out/Orbot-Windows.exe
fi
if wants linux; then
	docker build -q -t orbot-build-x86_64-unknown-linux-gnu packaging > /dev/null
	in_docker x86_64-unknown-linux-gnu -e CMAKE_SYSTEM_NAME=Linux -e CMAKE_SYSTEM_PROCESSOR=x86_64 \
		-e "BINDGEN_EXTRA_CLANG_ARGS=--target=x86_64-linux-gnu -I/usr/x86_64-linux-gnu/include"
	mkdir -p $cache/orbot && cp $cache/x86_64-unknown-linux-gnu/x86_64-unknown-linux-gnu/release/orbot packaging/orbot.png $cache/orbot/
	COPYFILE_DISABLE=1 tar --uid 0 --gid 0 -czf $out/Orbot-Linux.tar.gz -C $cache orbot
fi
ls -lh $out
