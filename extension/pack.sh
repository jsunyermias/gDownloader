#!/bin/sh
# Packs the extension in the given folder, as gnome-extensions and Extstream install it.
# Its name has to be the same in all the releases: Extstream looks for it.
set -e
to=$(cd "$1" && pwd)/gjdownloader.shell-extension.zip
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
XDG_DATA_HOME="$work" sh "$here/install.sh" > /dev/null
cd "$work"/gnome-shell/extensions/*/
cp "$here/../LICENSE" .
rm -f "$to"
zip -qrDX "$to" .
