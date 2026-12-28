#!/bin/sh
# Builds it.
set -eu
for f in *.txt; do
  if [ -s "$f" ]; then echo "read $f"; fi
done
