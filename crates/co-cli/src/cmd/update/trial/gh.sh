# It answers what a link and a verdict ask of the one pull request, and refuses every other call.
files='[{"filename":"trial.md","status":"added","additions":1,"deletions":0,"changes":1,"patch":"@@ -0,0 +1 @@\n+trial"}]'
case "$*" in
"pr view "*)
  printf '{"author":{"is_bot":true,"login":"app/trial"},"baseRefName":"main","baseRefOid":"%s","changedFiles":1,' "$base"
  printf '"headRefName":"trial","headRefOid":"%s","state":"OPEN","url":"%s"}\n' "$head" "$link"
  ;;
"api repos/trial/trial/compare/"*)
  printf '{"status":"ahead","merge_base_commit":{"sha":"%s"},"files":%s}\n' "$base" "$files"
  ;;
"api repos/trial/trial")
  printf '{"default_branch":"main"}\n'
  ;;
"api --paginate repos/trial/trial/pulls/1/files?per_page=100")
  printf '%s\n' "$files"
  ;;
"api graphql -f owner=trial -f name=trial -f ref="*":trial.md -f query="*)
  printf '{"data":{"repository":{"commit":{"oid":"%s"},"file":{"text":"trial"}}}}\n' "$head"
  ;;
*)
  echo "no answer to: $*" >&2
  exit 1
  ;;
esac
