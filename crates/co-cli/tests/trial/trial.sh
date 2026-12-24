# Prints a time for each step, then every result as one packed block.
here=$(cd "$(dirname "$0")" && pwd)
at=06ccb056a78f
work=$(mktemp -d); out=$work/out; mkdir "$out"
export CARGO_TARGET_DIR=$work/target CARGO_TERM_COLOR=never CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
unset CARGO_MANIFEST_DIR CARGO_PKG_NAME CARGO_PKG_VERSION RUSTFLAGS
step() { # name, command...
  local name=$1 s=$(date +%s.%N); shift
  "$@" > "$out/$name.out" 2> "$out/$name.err"; local code=$?
  echo "STEP $name exit=$code seconds=$(echo "$(date +%s.%N) - $s" | bc) bytes=$(stat -c %s "$out/$name.out")"
}
pack() {
  rm -f "$out"/*.json.out "$out"/index.scip
  tail -c 1500 "$out"/*.err > "$out/errs.txt"; rm -f "$out"/*.err
  echo "PACK-BEGIN"; tar -C "$out" -cJf - . | base64 -w 180; echo "PACK-END"
}
trap 'pack; exit' EXIT TERM
nproc; free -g | sed -n 2p; df -h "$work" | tail -1
git clone -q https://github.com/xgreenx/co "$work/co" && cd "$work/co" && git checkout -q "$at" || exit 1
rm -rf .cargo/registry
lint() { cargo clippy --locked --all-targets "$@"; }
step clippy-cold lint -- -D warnings
cargo clean -q --workspace
step clippy-today lint -- -D warnings
cargo clean -q --workspace
step wide.json lint --message-format=json -- -W clippy::pedantic -W clippy::nursery -W clippy::restriction \
  -W unreachable-pub -W dead-code-pub-in-binary -W unused-qualifications -W unused-lifetimes -W let-underscore-drop \
  -W missing-debug-implementations -W missing-copy-implementations -W single-use-lifetimes -W redundant-lifetimes \
  -W unused-results -W trivial-casts -W trivial-numeric-casts -W variant-size-differences -W unused-import-braces
python3 -I "$here/lints.py" "$out/wide.json.out" > "$out/lints.tsv"
echo "LINTS $(wc -l < "$out/lints.tsv")"
for mode in "exact" "names --ignore-identifiers --ignore-literals" "names30 --ignore-identifiers --ignore-literals --min-tokens 30 --min-lines 3" "gap --ignore-identifiers --ignore-literals --max-gap-lines 3" "similar --similarity"; do
  set -- $mode; name=$1; shift
  step "jscpd-$name" npx --yes jscpd@5.4.4 crates --format rust "$@" --reporters json --output "$out/jscpd-$name"
done
step jscpd-dead npx --yes jscpd@5.4.4 crates --format rust --dead-code
step get-similarity cargo install -q --locked similarity-rs --version 0.5.0 --root "$work/bin"
step get-dupes cargo install -q --locked cargo-dupes --version 0.2.1 --root "$work/bin"
export PATH=$work/bin/bin:$PATH
for t in 0.85 0.95; do step "similarity-$t" similarity-rs crates --skip-test --threshold "$t"; done
step dupes cargo-dupes dupes --path crates --exclude-tests --min-nodes 25 --threshold 0.9 --format json report
step get-analyzer rustup component add rust-analyzer
step scip rust-analyzer scip . --output "$out/index.scip"
step unused python3 -I "$here/unused.py" "$out/index.scip"
