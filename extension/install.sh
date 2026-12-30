#!/bin/sh
# Installs the extension for the current user, with the translations of the application.
set -e
cd "$(dirname "$0")"
uuid=gjdownloader@jsunyermias.github.io
to="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/$uuid"
mkdir -p "$to/icons" "$to/schemas"
# GNOME Shell has them open: written over, their texts would be mixed up until the next session
cp --remove-destination metadata.json ./*.js ./*.css "$to/"
cp --remove-destination icons/*.svg "$to/icons/"
cp --remove-destination ../data/resources/icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg "$to/icons/gjdownloader.svg"
cp --remove-destination schemas/*.xml "$to/schemas/"
glib-compile-schemas "$to/schemas"
for mo in ../i18n/mo/*/gjdownloader.mo; do
    language=$(basename "$(dirname "$mo")")
    # As the system calls it
    [ "$language" = no ] && language=nb
    mkdir -p "$to/locale/$language/LC_MESSAGES"
    cp --remove-destination "$mo" "$to/locale/$language/LC_MESSAGES/"
done
echo "Installed in $to"

# To open the application, which has no launcher if it was only built. GNOME needs it for its notifications
app=io.github.jsunyermias.gjdownloader
data="${XDG_DATA_HOME:-$HOME/.local/share}"
project=$(cd .. && pwd)
if [ -x "$project/target/release/gjdownloader" ] && [ ! -e "$data/applications/$app.desktop" ] &&
    [ ! -e "/usr/share/applications/$app.desktop" ] && [ ! -e "/usr/local/share/applications/$app.desktop" ]; then
    mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
    sed "s|^Exec=gjdownloader|Exec=\"$project/target/release/gjdownloader\"|; /^Type=/a Path=$project" \
        "../data/$app.desktop" > "$data/applications/$app.desktop"
    cp ../data/resources/icons/hicolor/scalable/apps/$app.svg "$data/icons/hicolor/scalable/apps/$app.svg"
    echo "Added a launcher for $project/target/release/gjdownloader"
fi
echo "Log out and in again, and then: gnome-extensions enable $uuid"
