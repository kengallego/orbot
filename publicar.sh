#!/bin/zsh
# Crea en publicar/ los programas para descargar: Mac (universal), Windows y Linux. Uso: ./publicar.sh [mac] [windows] [linux]
# Hace falta un Mac con Docker. Las herramientas de compilación se guardan en paquetes/.cache.
set -e
cd "${0:A:h}"
raiz=$PWD; cache=$PWD/paquetes/.cache; sale=$PWD/publicar
version=$(sed -n 's/^version = "\(.*\)"/\1/p' mac/Cargo.toml)
mkdir -p $cache $sale
quiere() { (( ${#pedidos} == 0 )) || (( ${pedidos[(Ie)$1]} )); }
pedidos=("$@")

# Para cualquier procesador de los últimos diez años, no solo para el de este ordenador.
export GGML_NATIVE=OFF
intel=(GGML_SSE42=ON GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON GGML_BMI2=ON)

if quiere mac; then
	export RUSTUP_HOME=$cache/rustup CARGO_HOME=$cache/cargo MACOSX_DEPLOYMENT_TARGET=12.0
	[[ -x $CARGO_HOME/bin/cargo ]] || curl -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal
	$CARGO_HOME/bin/rustup -q target add aarch64-apple-darwin x86_64-apple-darwin
	compilar() { PATH=$CARGO_HOME/bin:$PATH env "${@:2}" cargo build --release --locked --manifest-path mac/Cargo.toml --target $1 --target-dir $cache/mac; }
	compilar aarch64-apple-darwin CMAKE_OSX_ARCHITECTURES=arm64
	compilar x86_64-apple-darwin CMAKE_OSX_ARCHITECTURES=x86_64 CMAKE_SYSTEM_NAME=Darwin CMAKE_SYSTEM_PROCESSOR=x86_64 $intel
	app=$cache/Orbot.app
	rm -rf $app; mkdir -p $app/Contents/{MacOS,Resources}
	lipo -create $cache/mac/{aarch64,x86_64}-apple-darwin/release/orbot -output $app/Contents/MacOS/Orbot
	cp paquetes/orbot.icns $app/Contents/Resources/
	sed "s/VERSION/$version/" paquetes/Info.plist > $app/Contents/Info.plist
	codesign --force --sign "${ORBOT_FIRMA:--}" $app
	rm -f $sale/Orbot-Mac.zip
	ditto -c -k --keepParent $app $sale/Orbot-Mac.zip
fi

en_docker() { # destino, variables…
	docker run --rm -v $raiz:/orbot:ro -v orbot-cargo:/root/.cargo/registry -v $cache/$1:/salida -w /orbot/mac \
		-e GGML_NATIVE=OFF ${intel/#/-e} "${@:2}" orbot-compilar cargo build --release --locked --target $1 --target-dir /salida
}
if quiere windows || quiere linux; then docker build -q -t orbot-compilar paquetes > /dev/null; fi
if quiere windows; then
	# Sin ese ajuste de vectores, gcc para Windows genera código que puede fallar con AVX. Y sus cabeceras no traen una función de ahorro de energía de Windows 8.
	avx="-Wa,-muse-unaligned-vector-move -D_WIN32_WINNT=0x0601"
	en_docker x86_64-pc-windows-gnu -e CMAKE=/orbot/paquetes/cmake-windows.sh -e CFLAGS_x86_64_pc_windows_gnu=$avx -e CXXFLAGS_x86_64_pc_windows_gnu=$avx \
		-e "BINDGEN_EXTRA_CLANG_ARGS=--target=x86_64-w64-mingw32 --sysroot=/usr/x86_64-w64-mingw32 -I/usr/x86_64-w64-mingw32/include" \
		-e "RUSTFLAGS=-C target-feature=+crt-static -C link-arg=-static"
	cp $cache/x86_64-pc-windows-gnu/x86_64-pc-windows-gnu/release/orbot.exe $sale/Orbot-Windows.exe
fi
if quiere linux; then
	en_docker x86_64-unknown-linux-gnu -e CMAKE_SYSTEM_NAME=Linux -e CMAKE_SYSTEM_PROCESSOR=x86_64 \
		-e "BINDGEN_EXTRA_CLANG_ARGS=--target=x86_64-linux-gnu -I/usr/x86_64-linux-gnu/include"
	mkdir -p $cache/orbot && cp $cache/x86_64-unknown-linux-gnu/x86_64-unknown-linux-gnu/release/orbot paquetes/orbot.png $cache/orbot/
	COPYFILE_DISABLE=1 tar --uid 0 --gid 0 -czf $sale/Orbot-Linux.tar.gz -C $cache orbot
fi
ls -lh $sale
