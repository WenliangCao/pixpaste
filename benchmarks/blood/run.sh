#!/bin/bash
# Compares the installed Pixpaste with its rewrite in Blood: about 12 minutes, during which
# the screen, the mouse and the keyboard belong to it. It pauses while someone uses the machine.
# The user's own Pixpaste may keep running, unless it has the shortcut cmd+2.
#
#   blood/package.sh && benchmarks/blood/run.sh [OUT_DIR] [main|stress|all]
set -u
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-$here/data}
part=${2:-all}
work=$(mktemp -d "${TMPDIR:-/tmp}/pixbench.XXXXXX")
bench=$work/pixbench
mkdir -p "$out"
out=$(cd "$out" && pwd)
swiftc -O "$here/../snipaste/pixbench.swift" -o "$bench" || exit 1
caffeinate -dimsu -w $$ &
finish() {
  "$bench" quit --app rust
  "$bench" quit --app blood
  rm -rf "$work"
}
trap finish EXIT

b() {
  local file=$1 command=$2 app=$3
  shift 3
  "$bench" "$command" --app "$app" --home "$work/$app" --out "$out/$file.jsonl" --chained "$@" 2> >(grep -v IMKCF >&2)
}
fresh() {
  "$bench" quit --app rust
  "$bench" quit --app blood
  "$bench" launch --app "$1" --home "$work/$1"
  sleep 4
}
main() {
  local app=$1
  echo "$(date +%T) $app"
  b startup startup "$app" --n 6
  fresh "$app"
  b capture capture "$app" --n 12 --size 640x400 --action copy
  b capture capture "$app" --n 6 --size full --action copy
  b capture capture "$app" --n 6 --size 640x400 --action save
  b capture capture "$app" --n 6 --size full --action save
  b capture capture "$app" --n 6 --action pin
  fresh "$app"
  b smooth smooth "$app" --n 3
}
if [ "$part" = main ] || [ "$part" = all ]; then
  "$bench" env --out "$out/environment.jsonl"
  # A B, B A: a drift of the machine meets both alike.
  for app in rust blood blood rust; do main $app; done
fi
if [ "$part" = stress ] || [ "$part" = all ]; then
  for app in rust blood; do
    echo "$(date +%T) stress $app"
    fresh $app
    b stress stress $app --n 20
  done
fi
echo "$(date +%T) done"
