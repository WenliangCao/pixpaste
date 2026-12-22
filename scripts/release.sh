#!/bin/zsh
# Makes the files of a release in dist/: the notarized DMG people download, and the archive,
# patch and signed manifest installed apps update from. Uploads nothing.
#
#   scripts/release.sh NOTES            NOTES: a text file, shown in the app as it is
#   scripts/release.sh NOTES --dry-run  signs, but does not send anything to Apple
#
# Needs, once: xcrun notarytool store-credentials pixpaste
#              ~/.config/pixpaste/update.secret, the key of `updater.publicKey` in nsh.json
set -euo pipefail
cd "${0:A:h}/.."

notes=${1:?usage: scripts/release.sh NOTES [--dry-run]}
dry_run=${2:-}
identity="Developer ID Application"
profile=pixpaste
key=~/.config/pixpaste/update.secret
repo=$(plutil -extract updater.github raw nsh.json)
version=$(plutil -extract version raw nsh.json)
tag=v$version
app=.nsh/out/Pixpaste.app
archive=dist/Pixpaste-$version-macos-aarch64.tar.gz
dmg=dist/Pixpaste-$version.dmg

cargo -V | grep -q huacnlee/cargo || { echo "cargo is not huacnlee/cargo"; exit 1; }
[[ -f $notes ]] || { echo "no notes at $notes"; exit 1; }
[[ -f $key ]] || { echo "no update key at $key"; exit 1; }
[[ -n $dry_run || -z $(git status --porcelain) ]] || { echo "commit first"; exit 1; }

# notarize FILE TARGET: sends FILE to Apple and staples the ticket to TARGET.
notarize() {
  if [[ -n $dry_run ]]; then echo "dry run: $2 is not notarized"; return; fi
  xcrun notarytool submit "$1" --keychain-profile $profile --wait
  xcrun stapler staple "$2"
}

rm -rf dist && mkdir -p dist/work/dmg dist/work/previous

nsh package --target macos --sign "$identity"
rm .nsh/out/Pixpaste-$version-macos-aarch64.tar.gz # Made before the ticket is in the app.
ditto -c -k --keepParent $app dist/work/app.zip
notarize dist/work/app.zip $app
codesign --verify --deep --strict $app
[[ -n $dry_run ]] || spctl --assess --type execute -vv $app
COPYFILE_DISABLE=1 tar -czf $archive -C .nsh/out Pixpaste.app

ditto $app dist/work/dmg/Pixpaste.app
ln -s /Applications dist/work/dmg/Applications
hdiutil create -quiet -volname Pixpaste -srcfolder dist/work/dmg -format ULFO -fs HFS+ $dmg
codesign --sign "$identity" --timestamp $dmg
notarize $dmg $dmg

# The patch from the last release that has an archive to patch.
previous=()
last=$(gh release view -R $repo --json tagName --jq .tagName 2>/dev/null || true)
if [[ -n $last && $last != $tag ]] &&
  gh release download $last -R $repo -p '*-macos-aarch64.tar.gz' -D dist/work/previous 2>/dev/null; then
  previous=(--previous dist/work/previous/*.tar.gz)
fi
nsh update-manifest $archive $previous --notes $notes --key $key --out dist \
  --base-url https://github.com/$repo/releases/download/$tag

rm -rf dist/work
ls -lh dist
echo "Next: gh release create $tag -R $repo --title 'Pixpaste $version' --notes-file <notes.md> dist/*"
