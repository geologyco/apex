#!/usr/bin/env bash
# Prints what CHANGELOG.md says of a version, such as v0.7.0, heading first.
# Fails when that is nothing.
set -euo pipefail
awk -v version="$1" '
  /^## / { on = $2 == version ":" }
  on { print; found = 1 }
  END { exit !found }
' CHANGELOG.md
