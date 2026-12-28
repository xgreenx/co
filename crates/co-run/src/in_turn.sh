# Runs a command once as it is and once for each word, and says of each word whether the tests noticed it.
# in_turn.sh <option> <the word that changes nothing> <word>… -- <command>…
set -u
option=$1 words=()
shift
while [ "$1" != -- ]; do
  words+=("$1")
  shift
done
shift
logs=$(mktemp -d)
failed() { grep -oE '^\[FAIL.*\] [^(]+\(' "$1" | sed 's/^.*\] //; s/($//' | sort -u; }
"$@" "$option" "${words[0]}" > "$logs/first" 2>&1
code=$?
cat "$logs/first"
if ! grep -q ' tests passed, ' "$logs/first"; then
  exit $((code ? code : 1))
fi
# What fails anyway is left out, so the first failure tells.
failed "$logs/first" > "$logs/known"
known=$(paste -s -d '|' "$logs/known")
others=(--fail-fast)
[ -z "$known" ] || others+=(--no-match-test "^($known)(\\(|$)")
# The machine ends the job after half an hour, what came before this script included, and with it what is told here.
end=1500
echo "in turn: ${#words[@]}"
[ -z "$known" ] || echo "left out $known"
for ((n = 1; n < ${#words[@]}; n++)); do
  left=$((end - SECONDS))
  if ((left <= 0)); then
    echo "$n unsure"
    continue
  fi
  limit=()
  # A command without one of its checks may never end. macOS has no such program.
  command -v timeout > /dev/null && limit=(timeout $((left < 300 ? left : 300)))
  ${limit[@]+"${limit[@]}"} "$@" "${others[@]}" "$option" "${words[n]}" > "$logs/this" 2>&1
  if failed "$logs/this" | comm -13 "$logs/known" - | grep -q .; then
    echo "$n noticed"
  elif grep -q ' tests passed, ' "$logs/this"; then
    echo "$n missed"
  else
    echo "$n unsure"
  fi
done
