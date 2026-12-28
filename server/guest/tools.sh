# The tools a repository's image can ask for, each at a version and a hash written here or by its caller.

fetch() { # fetch <url> <sha256> <file>
  curl -fsSL --retry 3 -o "$3" "$1"
  echo "$2  $3" | sha256sum -c -
}

rust() { # rust [toolchain and its components]: without words, the one of the checkout's rust-toolchain.toml
  if [ ! -e "$HOME/.cargo/bin/rustup" ]; then
    fetch https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init \
      20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c /tmp/rustup-init
    chmod +x /tmp/rustup-init
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain none
  fi
  rustup toolchain install --profile minimal "$@"
}

nextest() {
  fetch https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.154/cargo-nextest-0.9.154-x86_64-unknown-linux-gnu.tar.gz \
    4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31 /tmp/nextest.tar.gz
  tar -xzf /tmp/nextest.tar.gz -C "$HOME/.cargo/bin" cargo-nextest
}

recorder() { # installs co-recorder, which records what each test of a Rust repository runs, and nextest, which that starts
  nextest
  git init -q /tmp/co
  git -C /tmp/co fetch -q --depth 1 https://github.com/xgreenx/co 5249c0979f20d7406636cba193df637123543e95
  git -C /tmp/co checkout -q FETCH_HEAD
  # By the compiler that its own rust-toolchain.toml names; the default stays the repository's.
  (cd /tmp/co && rust && cargo install --locked --path crates/co-recorder)
  rm -rf /tmp/co
}

node_js() { # node_js <version> <sha256>
  fetch "https://nodejs.org/dist/v$1/node-v$1-linux-x64.tar.xz" "$2" /tmp/node.tar.xz
  mkdir "$HOME/node"
  tar -xJf /tmp/node.tar.xz -C "$HOME/node" --strip-components=1
  ln -s "$HOME/node/bin" "$HOME/bin"
}

foundry() { # foundry <version> <sha256>
  fetch "https://github.com/foundry-rs/foundry/releases/download/v$1/foundry_v$1_linux_amd64.tar.gz" "$2" /tmp/foundry.tar.gz
  mkdir -p "$HOME/.cargo/bin"
  tar -xzf /tmp/foundry.tar.gz -C "$HOME/.cargo/bin" forge cast anvil
}

browser_packages() { # browser_packages <the words that start playwright>: lists what the browsers need of Ubuntu
  # It ends with 1 where something is missing, as in each new image.
  { "$@" install-deps --dry-run chromium firefox webkit || true; } | sed -n 's/^  //p' > "$HOME/packages"
  [ -s "$HOME/packages" ]
}
