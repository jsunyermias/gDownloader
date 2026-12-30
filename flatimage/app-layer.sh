#!/bin/bash
# Build the application layer separately from the Debian and Java runtime.
set -euo pipefail
if [[ $# != 3 ]]; then
    echo "Usage: $0 CORE.flatimage GJDOWNLOADER OUTPUT.layer" >&2
    exit 2
fi
core=$(realpath "$1")
binary=$(realpath "$2")
output=$(realpath -m "$3")
[[ -x $binary && ! -e $output && ! -L $output ]] || exit 1
echo "30b14705ad63b01c05e7fc37801a60859ddd772417557b0956f0f03c6bb76791  $core" | sha256sum -c -
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
cd "$(dirname "$0")/.."
app=io.github.jsunyermias.gjdownloader
install -Dm755 "$binary" "$stage/bin/gjdownloader"
install -Dm644 "data/$app.desktop" -t "$stage/share/applications"
install -Dm644 "data/$app.metainfo.xml" -t "$stage/share/metainfo"
install -Dm644 "data/$app.mime.xml" "$stage/share/mime/packages/$app.xml"
install -Dm644 "data/resources/icons/hicolor/scalable/apps/$app.svg" -t "$stage/share/icons/hicolor/scalable/apps"
install -Dm644 "data/resources/icons/hicolor/symbolic/apps/$app-symbolic.svg" -t "$stage/share/icons/hicolor/symbolic/apps"
mkdir -p "$stage/share/gjdownloader/data"
cp -R data/resources "$stage/share/gjdownloader/data/"
if [[ -n $(find "$stage" \( -iname '*.jar' -o -type l \) -print -quit) ]]; then
    echo 'Unexpected JAR or symlink in the application layer' >&2
    exit 1
fi
chmod -R a+rX "$stage"
"$core" fim-layer overlay save --from="$stage" --to="$output"
test -s "$output"
