#!/usr/bin/env bash
# Builds dist/Kovan-<version>.zip for Windows, on Linux.
#
# Needs Rust with the x86_64-pc-windows-gnu target, mingw-w64, zip and curl.
# More arguments for cargo can be given in CARGO_MORE.
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-pc-windows-gnu
built=${CARGO_TARGET_DIR:-$PWD/target}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
read -ra more <<< "${CARGO_MORE:-}"

# The engine of the voice: its libraries come ready-made from its own releases.
engine=2.0.4
sum=895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050
locked=$(grep -A1 '^name = "sherpa-onnx-sys"' voice/Cargo.lock)
if [[ $locked != *"\"$engine\""* ]]; then
  echo "voice/Cargo.lock has another sherpa-onnx than $engine: change engine and sum in this script too" >&2
  exit 1
fi
name=sherpa-onnx-v$engine-win-x64-shared-MT-Release-lib
kept=$built/engine
if [ ! -d "$kept/$name/lib" ]; then
  mkdir -p "$kept"
  curl -fsSL --retry 5 -o "$kept/$name.tar.bz2" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$engine/$name.tar.bz2"
  echo "$sum  $kept/$name.tar.bz2" | sha256sum --check --quiet
  tar -xjf "$kept/$name.tar.bz2" -C "$kept"
fi

export RUSTFLAGS="${RUSTFLAGS:-} -D warnings"
CARGO_TARGET_DIR=$built cargo build --release --locked --bins --target "$target" "${more[@]}"
(cd voice && SHERPA_ONNX_LIB_DIR=$kept/$name/lib CARGO_TARGET_DIR=$built/voice cargo build --release --locked --target "$target" "${more[@]}")

rm -rf dist
out=dist/Kovan
mkdir -p "$out/voice-models"
cp "$built/$target/release/kovan.exe" "$built/$target/release/kovan-cli.exe" "$built/voice/$target/release/kovan-voice.exe" "$out/"
cp "$kept/$name/lib/onnxruntime.dll" "$kept/$name/lib/sherpa-onnx-c-api.dll" "$out/"
cp -R voice/kws "$out/voice-models/kws"
# Whisper on the graphics card (voice/card), built on Windows by the check. Without it the processor writes.
if [ -n "${KOVAN_CARD:-}" ]; then
  cp "$KOVAN_CARD" "$out/kovan-card.dll"
  if x86_64-w64-mingw32-objdump -p "$out/kovan-card.dll" | grep -iE 'DLL Name: (msvcp|vcruntime|vcomp)'; then
    echo "kovan-card.dll needs a library that is not in the package" >&2
    exit 1
  fi
fi
cp LICENSE scripts/Test.cmd "$out/"
sed 's#The short version is in the \[README\](../README.md)\.#This is version '"$version"'.#' docs/guide.md > "$out/README.md"

# A library of the compiler that is not in the package would stop the programs on other computers.
for program in "$out"/*.exe; do
  if x86_64-w64-mingw32-objdump -p "$program" | grep -iE 'DLL Name: (libgcc|libstdc|libwinpthread)'; then
    echo "$program needs a library that is not in the package" >&2
    exit 1
  fi
done

(cd dist && zip -qr "Kovan-$version.zip" Kovan)
sha256sum "dist/Kovan-$version.zip"
