#!/bin/sh
# Stands in for `traytya` in the window's tests: notes what it was asked and gives a prepared answer.
[ "$1" = overview ] || echo "$*" >> "$FAKE/asked"
[ "$1" = save ] && cat > "$FAKE/saved"
if [ "$1" = logs ]; then
  case "$*" in *--json*) cat "$FAKE/log.json"; exec sleep 60 ;; *) tail -n 4 "$FAKE/log.txt" ;; esac
  exit
fi
[ -f "$FAKE/fail-$1" ] && { cat "$FAKE/fail-$1" >&2; exit 1; }
[ -f "$FAKE/$1" ] && cat "$FAKE/$1"
exit 0
