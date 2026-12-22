#!/bin/bash
# Runs the whole comparison: about 30 minutes, during which the screen, the mouse and the
# keyboard belong to it. It pauses while someone uses the machine.
#
#   ./run.sh [OUT_DIR] [main|pins|stress|idle|all]
#   CAPTURES=100 ./run.sh data stress     (default: 20 captures in a row)
#   PIXBENCH_RECORD=1 ./run.sh            (records the screen, for the times of its frames)
#
# Both apps get a HOME of their own: the user's settings, history and files stay as they are.
set -u
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-$here/data}
part=${2:-all}
work=$(mktemp -d "${TMPDIR:-/tmp}/pixbench.XXXXXX")
bench=$work/pixbench
mkdir -p "$out"
out=$(cd "$out" && pwd)
swiftc -O "$here/pixbench.swift" -o "$bench" || exit 1

caffeinate -dimsu -w $$ &
finish() {
  "$bench" quit --app pixpaste
  "$bench" quit --app snipaste
  rm -rf "$work"
}
trap finish EXIT

# b <file> <command> <app> [options]: chained runs do not wait for 20 s without input again.
b() {
  local file=$1 command=$2 app=$3
  shift 3
  "$bench" "$command" --app "$app" --home "$work/$app" --out "$out/$file.jsonl" --chained "$@" 2> >(grep -v IMKCF >&2)
}
fresh() {
  "$bench" quit --app pixpaste
  "$bench" quit --app snipaste
  "$bench" launch --app "$1" --home "$work/$1"
  sleep 4
}

main() {
  local app=$1
  echo "$(date +%T) $app"
  b startup startup "$app" --n 8
  b startup startup "$app" --n 6 --cold 1
  for size in 640x400 200x125 1280x800 full; do
    fresh "$app"
    b capture capture "$app" --n $([ $size = 640x400 ] && echo 20 || echo 8) --size $size --action copy
  done
  for size in 640x400 full; do
    fresh "$app"
    b capture capture "$app" --n 8 --size $size --action save
  done
  fresh "$app"; b capture capture "$app" --n 8 --action pin
  fresh "$app"; b capture capture "$app" --n 15 --action cancel
  fresh "$app"; b smooth smooth "$app" --n 8
  fresh "$app"; b smooth pinmove "$app" --n 5
  fresh "$app"; b lifecycle lifecycle "$app" --n 3 --tail 15
}

if [ "$part" = main ] || [ "$part" = all ]; then
  "$bench" env --out "$out/environment.jsonl"
  "$bench" floor --n 20 --out "$out/floor.jsonl"
  # A B, B A: a drift of the machine meets both apps alike.
  for app in snipaste pixpaste pixpaste snipaste; do main $app; done
fi
if [ "$part" = pins ] || [ "$part" = all ]; then
  for app in snipaste pixpaste; do fresh $app; b pins pins $app --n 5; done
fi
if [ "$part" = stress ] || [ "$part" = all ]; then
  for app in pixpaste snipaste; do
    echo "$(date +%T) stress $app"
    fresh $app; b stress stress $app --n "${CAPTURES:-20}"
  done
fi
if [ "$part" = idle ] || [ "$part" = all ]; then
  # Never used since launch, side by side.
  fresh pixpaste
  "$bench" launch --app snipaste --home "$work/snipaste"
  sleep 30
  "$bench" idle --seconds "${IDLE_SECONDS:-120}" --out "$out/idle.jsonl"
fi
echo "$(date +%T) done"
