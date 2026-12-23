#!/bin/sh
# Prints what CHANGELOG.md says about a version:
#
#     tools/release_notes.sh 0.5.0
set -eu
cd "$(dirname "$0")/.."
notes=$(awk -v title="## $1" '/^## /{found = ($0 == title); next} found' CHANGELOG.md)
if [ -z "$notes" ]; then
    echo "CHANGELOG.md says nothing about version $1." >&2
    exit 1
fi
printf '%s\n' "$notes" | sed '/./,$!d'
