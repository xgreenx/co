#!/bin/sh
# Installs what a Mac needs beside the toolchain of Rust, to read the public projects that `crates/co-strangers` tries: the
# compiler of TypeScript that `co settings project` names, and the solc that the Solidity project names.
set -eu
again="$(dirname "$0")/../../.github/again.sh"

place="$HOME/.local/share/co-typescript"
sh "$again" npm install --prefix "$place" --ignore-scripts --no-audit --no-fund typescript@7.1.2
ln -sfn "$(command -v node)" "$place/node"

# Built for Apple's chips; Solidity's own of this version is for Intel's alone.
solc="$HOME/.svm/0.8.15/solc-0.8.15"
mkdir -p "$(dirname "$solc")"
sh "$again" curl -fsSL -o "$solc" \
  https://raw.githubusercontent.com/alloy-rs/solc-builds/ac6f303a04b38e7ec507ced511fd3ed7a605179f/macosx/aarch64/solc-v0.8.15
echo "0b6619ee14af56ab7a6f5993f42d2d700aa1dda6f9fb2c74f5df52eeb6369307  $solc" | shasum -a 256 -c -
chmod +x "$solc"
