#!/bin/bash
# Tries install.sh and the program that it builds with the real tools of a build server, in a home folder of its own.
#
# usage: try.sh, in a checkout of xgreenx/co on such a server; systemd alone has a stand-in, since a run reaches none
set -euo pipefail
own=$PWD/target/try real=$HOME
fails() { echo "FAILED: $*" >&2; exit 1; }
rm -rf "$own/programs" "$own/answers" "$own/loom" "$own/to" "$own/from" "$own/work/ada" "$own/work/.lints" \
  "$own/work/xgreenx/co/program.made"
mkdir -p "$own/bin" "$own/loom/src"
for tool in .cargo .rustup .local; do ln -sfn "$real/$tool" "$own/$tool"; done
cat > "$own/bin/systemd-run" <<'RUN'
#!/bin/bash
while [[ $1 == -* ]]; do [ "$1" != -p ] || shift; shift; done
exec "$@"
RUN
chmod +x "$own/bin/systemd-run"
co=$(git rev-parse HEAD)
installs() { git archive --format=tar HEAD | HOME=$own PATH=$own/bin:$PATH bash server/install.sh "$co"; }
SECONDS=0
installs
echo "the program was built in $SECONDS s"
SECONDS=0
installs
[ "$SECONDS" -lt 5 ] || fails "it was built twice"

cd "$own/loom"
printf '[workspace]\n[package]\nname = "loom"\nversion = "0.1.0"\nedition = "2024"\n' > Cargo.toml
printf 'pub fn adds(a: u8) -> u8 {\n    a + 1\n}\n\n#[test]\nfn one_more() {\n    assert_eq!(adds(1), 2);\n}\n' > src/lib.rs
printf '/target\n' > .gitignore
export GIT_AUTHOR_NAME=ada GIT_AUTHOR_EMAIL=ada@localhost GIT_COMMITTER_NAME=ada GIT_COMMITTER_EMAIL=ada@localhost
git init -q -b main .
PATH=$real/.cargo/bin:$PATH cargo generate-lockfile --offline
git add .
git commit -q -m loom
commit=$(git rev-parse HEAD) tree=$(git rev-parse 'HEAD^{tree}')

# asks <order>: prints what the server says to it, and ends with its code; brings the files where it takes them.
mkfifo "$own/to" "$own/from"
asks() {
  local said run
  HOME=$own PATH=$own/bin:$PATH "$own/programs/$co/co" server run --memory 40 < "$own/to" > "$own/from" &
  run=$!
  exec 6> "$own/to" 5< "$own/from"
  printf '{"repo":"ada/loom","branch":"main","asks":%s}\n' "$1" >&6
  while IFS= read -r said <&5; do
    printf '%s\n' "$said"
    if [[ $said == "holds "* ]]; then
      echo "$tree" | git pack-objects --quiet --revs --stdout > "$own/pack"
      { echo "$tree $(($(wc -c < "$own/pack")))"; cat "$own/pack"; } >&6
    fi
  done
  exec 5<&- 6>&-
  wait "$run"
}
reading="{\"commit\":\"$commit\",\"words\":[]}"
said=$(asks '{"run":{"words":["cargo","test"],"row":null}}') || fails "the tests: $said"
[[ $said == *"1 passed"* ]] || fails "the tests: $said"
row='{"env":{"KIND":"own"},"made":[{"from":["src"],"run":"echo \"made by $KIND\" > target/note"}]}'
for made in 1 0; do
  said=$(asks "{\"run\":{\"words\":[\"cat\",\"target/note\"],\"row\":$row}}") || fails "a run by a row: $said"
  [[ $said == *$'\nmade by own' ]] || fails "a run by a row: $said"
  [ "$(grep -c '^== echo' <<< "$said")" = "$made" ] || fails "it was made another time than it was due: $said"
done
asks "{\"give\":$reading}" > "$own/none" && fails "an answer that nobody made"
[ ! -s "$own/none" ] || fails "what stands in the place of an answer"
SECONDS=0
said=$(asks "{\"read\":$reading}") || fails "the reading: $said"
echo "a commit was read in $SECONDS s"
asks "{\"give\":$reading}" > "$own/answer" || fails "no answer: $said"
[ -s "$own/answer" ] || fails "an empty answer: $said"
said=$(asks "{\"read\":$reading}")
[ "$said" = $'begins\nit was read before' ] || fails "it was read anew: $said"
asks "{\"forget\":$reading}"
asks "{\"give\":$reading}" > "$own/none" && fails "an answer that was let go"
echo "the program, a run, a reading and its answer"
