# Has the program make the index of callers of the commit, in this folder's repository. The trial reads what came of it: the
# file "$came" tells that as JSON, "index", {"not-now":"<why>"}, {"never":"<why>"} or {"failed":"<why>"}, and an index stands
# beside it with the ending `.index`. A file "$folder.stop" tells the build to end, and after "$longest" seconds it ends by itself.
program=$1 toolchain=$2 folder=$3 commit=$4 came=$5 longest=$6
exec "$program" callers make --toolchain "$toolchain" --longest "$longest" "$folder" "$commit" "$came"
