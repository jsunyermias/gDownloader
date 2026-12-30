#!/bin/sh
# Makes what is published from the Flatpak bundles of each architecture, signed with the key GPG_KEY:
#   publish.sh bundles OUTPUT BUNDLE...   those of the release, which are updated from the repository, and the link
#   publish.sh site OUTPUT BUNDLE...      the website, with the repository and the link to install it
set -eu
app=io.github.jsunyermias.gjdownloader
branch=stable
site=${SITE:-https://jsunyermias.github.io/gJDownloader}
project=https://github.com/jsunyermias/gJDownloader
runtimes=https://dl.flathub.org/repo/flathub.flatpakrepo

what=$1 output=$2
shift 2
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$output"
[ "$what" = site ] && repo=$output/repo || repo=$work/repo
ostree init --repo="$repo" --mode=archive-z2
for bundle; do
    flatpak build-import-bundle --gpg-sign="$GPG_KEY" --no-update-summary "$repo" "$bundle"
done
gpg --export "$GPG_KEY" > "$work/key.gpg"
[ -s "$work/key.gpg" ]

# The link to install it.
write_reference() {
    cat > "$output/gjdownloader.flatpakref" <<END
[Flatpak Ref]
Title=gJDownloader
Name=$app
Branch=$branch
Url=$site/repo/
SuggestRemoteName=gjdownloader
Homepage=$project
Icon=$site/icon.svg
RuntimeRepo=$runtimes
IsRuntime=false
GPGKey=$(base64 -w0 "$work/key.gpg")
END
}

case $what in
bundles)
    for ref in $(ostree refs --repo="$repo" --list "app/$app"); do
        arch=$(echo "$ref" | cut -d/ -f3)
        flatpak build-bundle --arch="$arch" --repo-url="$site/repo/" --runtime-repo="$runtimes" \
            --gpg-keys="$work/key.gpg" "$repo" "$output/gJDownloader-$arch.flatpak" "$app" "$branch"
    done
    write_reference
    ;;
site)
    flatpak build-update-repo --gpg-sign="$GPG_KEY" --title=gJDownloader --homepage="$project" \
        --default-branch="$branch" --generate-static-deltas --prune "$repo"
    cp "$here/../data/resources/icons/hicolor/scalable/apps/$app.svg" "$output/icon.svg"
    write_reference
    cat > "$output/index.html" <<END
<!DOCTYPE html>
<meta charset="utf-8">
<title>gJDownloader</title>
<meta http-equiv="refresh" content="0; url=$project#installation">
<a href="$project#installation">gJDownloader</a>
END
    ;;
esac
