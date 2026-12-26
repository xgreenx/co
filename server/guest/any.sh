# The packages of a public project that has no recipe of its own: what its lock files name for Rust and npm. This runs with
# a network, so nothing of the project runs here: not its programs, nor one that a file of it names to cargo, rustup or npm.
channel=
for file in rust-toolchain.toml rust-toolchain; do
  [ -f "$file" ] && [ ! -L "$file" ] || continue
  channel=$(sed -nE 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"([^"]*)".*/\1/p' "$file" | head -n 1)
  [ -n "$channel" ] || channel=$(head -n 1 "$file" | tr -d '[:space:]')
  break
done
[[ $channel =~ ^((stable|beta|nightly)(-[0-9]{4}-[0-9]{2}-[0-9]{2})?|1\.[0-9]{1,3}(\.[0-9]{1,2})?)$ ]] || channel=stable

# Each can name a program to start: for the sign-in to a registry, for the compiler, for git, or as the toolchain itself.
find . -path ./.git -prune -o \( -name .cargo -o -name rust-toolchain -o -name rust-toolchain.toml -o -name .npmrc \) \
  -prune -exec rm -rf {} +

found=
if [ -f Cargo.toml ]; then
  rust "$channel" --component clippy --component rustfmt
  rustup default "$channel"
  # The job's rustup takes it too, whatever the project's own file names.
  echo "RUSTUP_TOOLCHAIN=$channel" > "$HOME/environment"
  # By its own path: rustup's stand-in would look for a toolchain that the folder names.
  cargo=$(rustup which --toolchain "$channel" cargo)
  locked=()
  [ ! -f Cargo.lock ] || locked=(--locked)
  PATH="${cargo%/*}:$PATH" RUSTC="${cargo%/*}/rustc" "$cargo" fetch "${locked[@]}"
  found=rust
fi
if [ -f package-lock.json ]; then
  # npm reads the settings of a package that it takes from git, and they can name the program it takes for git.
  if grep -qE '"(resolved|version)": *"(git|github:|gitlab:|bitbucket:|gist:)' package-lock.json; then
    echo "a package of its lock file comes from git, which npm is not started for" >&2
    exit 1
  fi
  node_js 26.15.1 382e7f8a496c242fcfa2063d23d7904cb5b0629a6cb059e26548f047511e41ae
  # npm has no git here, whatever else names one.
  export npm_config_git=/usr/bin/false
  npm ci --ignore-scripts --no-audit --no-fund
  found=npm
fi
[ -n "$found" ] || { echo "no Cargo.toml and no package-lock.json at the top" >&2; exit 1; }
# The checkout is the commit's again.
git -c core.hooksPath=/dev/null checkout -q -- .
