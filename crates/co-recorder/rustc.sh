#!/bin/sh
# cargo's `RUSTC_WORKSPACE_WRAPPER` of a counted build: a counter in each function, and `name.o` of `name.c` linked in, whose
# path is `RAN_NAME`.
rustc=$1
shift
case " $* " in
*" --crate-name build_script_build "*) exec "$rustc" "$@" ;;
*" --crate-name "*) ;;
*) exec "$rustc" "$@" ;;
esac
exec "$rustc" "$@" -C instrument-coverage -C llvm-args=-runtime-counter-relocation -C "link-arg=$RAN_NAME"
