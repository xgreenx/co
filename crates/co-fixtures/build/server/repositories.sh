#!/bin/bash
# Starts a command of <owner>/<name> with the tools of its repository.
set -euo pipefail
shift
export PATH=/opt/node/26.15.1/bin:$HOME/.cargo/bin:$PATH
exec "$@"
