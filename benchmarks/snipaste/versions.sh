#!/bin/bash
# Compares the installed Pixpaste, the one in .nsh/out and, if it was built, the rewrite in
# Blood: about 4 minutes for each, during which the screen, the mouse and the keyboard belong
# to it. It pauses while someone uses the machine. The user's own Pixpaste may keep running,
# unless it has the shortcut cmd+2.
#
#   benchmarks/snipaste/versions.sh OUT_DIR [APP...]      APP: rust | built | blood
set -u
here=$(cd "$(dirname "$0")" && pwd)
out=${1:?OUT_DIR}
shift
apps=("$@")
if [ $# = 0 ]; then
  apps=(rust built)
  [ -d "$here/../../blood/build/Pixpaste Blood.app" ] && apps+=(blood)
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/pixbench.XXXXXX")
bench=$work/pixbench
mkdir -p "$out"
out=$(cd "$out" && pwd)
swiftc -O "$here/pixbench.swift" -o "$bench" || exit 1
caffeinate -dimsu -w $$ &
quit_all() {
  local app
  for app in "${apps[@]}"; do "$bench" quit --app "$app"; done
}
trap 'quit_all; rm -rf "$work"' EXIT

b() {
  local file=$1 command=$2 app=$3
  shift 3
  "$bench" "$command" --app "$app" --home "$work/$app" --out "$out/$file.jsonl" --chained "$@" 2> >(grep -v IMKCF >&2)
}
fresh() {
  quit_all
  "$bench" launch --app "$1" --home "$work/$1"
  sleep 4
}
main() {
  local app=$1
  echo "$(date +%T) $app"
  # Another one still running would take the shortcut.
  quit_all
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

"$bench" env --out "$out/environment.jsonl"
# A B C, C B A: a drift of the machine meets all alike.
for app in "${apps[@]}"; do main "$app"; done
for ((i = ${#apps[@]} - 1; i >= 0; i--)); do main "${apps[i]}"; done
for app in "${apps[@]}"; do
  echo "$(date +%T) stress $app"
  fresh "$app"
  b stress stress "$app" --n 20
done
echo "$(date +%T) done"
