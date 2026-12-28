#!/bin/bash
# Records what each test of the workspace runs: record.sh <commit> <record>, from its top folder, on Linux.
set -euo pipefail
commit=$1 record=$2
work=$(mktemp -d)
host=$(rustc -vV | sed -n 's/^host: //p')

# In a folder of its own: the recorder is not counted itself.
cargo build --release --locked -p co-recorder --target-dir "$work/recorder"
cc -c "-DFOLDER=\"$work/ran\"" -o "$work/name.o" crates/co-recorder/name.c
cat > "$work/counted.toml" <<TOML
[build]
rustc-workspace-wrapper = "$PWD/crates/co-recorder/rustc.sh"

[target.$host]
runner = ["$work/recorder/release/co-recorder", "run"]
TOML
export RAN="$work/ran" RAN_NAME="$work/name.o"

time cargo nextest run --no-run --locked --config "$work/counted.toml"
time cargo nextest run --locked --no-fail-fast --config "$work/counted.toml"
cargo nextest list --locked --message-format json --config "$work/counted.toml" > "$work/list.json"
du -sh "$RAN"
time "$work/recorder/release/co-recorder" record "$commit" "$work/list.json" "$record"
ls -l "$record"
