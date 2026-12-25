#!/bin/sh
# Laid by co: the pre-push hook of the main checkout, its worktrees and the task store runs the company's own.
exec "$HOME/@CHECKOUT@/build/git-hooks/company/pre-push" "$@"
