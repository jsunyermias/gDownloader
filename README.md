<p align="center">
  <img src="docs/Splashscreen.png" width="280" alt="gJDownloader">
</p>

<h1 align="center">gJDownloader</h1>
<p align="center"><em>The power of JDownloader, the elegance of GNOME.</em></p>

gJDownloader is a native GTK4/[libadwaita](https://gnome.pages.gitlab.gnome.org/libadwaita/) front-end
for [JDownloader](https://jdownloader.org/), built in Rust. It drives a JDownloader engine in
the background and exposes it through a clean, modern GNOME interface, instead of JDownloader's own
Swing-based UI.

It began as a fork of [gDownloader](https://github.com/xfuentes/gDownloader), by Xavier Fuentes, and has
changed a lot since then, in how it looks and in what it does.

The changes of this fork, also its extension for GNOME Shell and its translations, are made with AI: Claude
Opus, GPT Sol and Astra. The original gDownloader is the work of Xavier Fuentes.

#### Core Features

- **Link Grabber:** collect and inspect links before downloading, with per-link variant selection
  (e.g. video resolution/format on YouTube and similar hosts) and an expandable package/link tree.
- **Downloads Manager:** packages and their files with their progress, search, filters and sorting, a
  properties panel for the current selection, and full control over active downloads
  (start/pause/stop, reordering, priorities).
- **Link Containers:** creates DLC files, and opens DLC, CCF, RSDF, SFDL, Metalink and NZB files, also from the file manager
  once installed.
- **Account Manager:** manage premium hoster accounts, with automatically fetched hoster favicons.
- **MyJDownloader & Captchas:** with a free MyJDownloader account, captchas with an image can be
  answered in a dialog.
- **Package Manager (Packagizer):** rules that automatically set download settings (destination,
  auto-extract, auto-start...) based on a package or file's properties.
- **Extension Manager:** manage JDownloader extensions and set up those that are enabled: extraction
  of archives, scripts (Eventscripter), watched folders, scheduler and shutdown.
- **Reconnection and Link Filter:** another IP address with UPnP or a script for the router, and rules
  to leave out links.
- **All the Settings:** those of each plugin (hosters and captcha services) and the advanced ones of
  JDownloader, with a search.
- **Clipboard Monitoring:** automatically detects and captures links copied to the clipboard, mirroring
  JDownloader's own detection behavior.
- **Notifications and Background:** it can go on with its window closed, and has desktop
  notifications with buttons to act on what they tell: downloads complete or failed, new links, captchas... Each can be turned off.
- **Adaptive:** follows the system's light or dark style, or the one you choose, and fits narrow windows.
- **Multilingual:** available in 24 languages, which can be chosen from the main menu.

## Screenshots

<p align="center">
  <img src="docs/LinkCollector.png" width="800" alt="Link Grabber"><br>
  <sub>Link Grabber — inspect and select link variants before downloading</sub>
</p>

<p align="center">
  <img src="docs/Downloads.png" width="800" alt="Downloads"><br>
  <sub>Downloads — track active transfers</sub>
</p>

<p align="center">
  <img src="docs/Settings-general.png" width="800" alt="Settings"><br>
  <sub>Settings — fine-tune download behavior</sub>
</p>

## Requirements

- Linux with GTK 4.18, libadwaita 1.7 and GtkSourceView 5.16, or later (e.g. Debian 13).
- A Java runtime (JRE), used to run JDownloader, which is downloaded from its website the first time.

## Installation

### Flatpak

```shell
flatpak install --user https://jsunyermias.github.io/gJDownloader/gjdownloader.flatpakref
```

It's then updated like any other, with `flatpak update` or from the software application of the desktop.
It has all that it needs, also Java, so it works in older systems too. What it runs with comes from
[Flathub](https://flathub.org).

JDownloader isn't in it: the program downloads it from its website the first time. It can only save in
Downloads and in the folders that you choose. The extension for GNOME Shell has to be installed apart.

To build it, with `flatpak-builder` and Flathub among the remotes:

```shell
flatpak-builder --user --install --install-deps-from=flathub --force-clean target/flatpak flatpak/io.github.jsunyermias.gjdownloader.yml
```

After changing `Cargo.lock`, run `python3 flatpak/cargo-sources.py`.

### Build from source

```shell
git clone https://github.com/jsunyermias/gJDownloader.git
cd gJDownloader
cargo build --release
```

System dependencies (Debian/Ubuntu): `build-essential pkg-config libgtk-4-dev libadwaita-1-dev
libgtksourceview-5-dev`.

The resulting binary is at `target/release/gjdownloader`.

### Extension for GNOME Shell

An icon in the top bar, while the program is running, that opens a menu with the downloads, to start, pause and stop them
and open their folders, and with the links, to add more, also from DLC files, and download them.
A click on a package shows its files. It also monitors the clipboard while
using other windows, which Wayland doesn't let the program do by itself, and lets it start
hidden and keep running with its window closed. It can also show the download speed beside its icon.

It's for GNOME 48. The program installs it from **About gJDownloader → Extension for GNOME Shell**, and
GNOME loads it the next time that you log in. The Flatpak can't do it: download
`gjdownloader.shell-extension.zip` from the
[latest release](https://github.com/jsunyermias/gJDownloader/releases/latest), and then:

```bash
gnome-extensions install gjdownloader.shell-extension.zip
# Log out and in again, and then:
gnome-extensions enable gjdownloader@jsunyermias.github.io
```

[Extstream](https://github.com/Vyachean/extstream) can also install it from there and keep it up to date,
although it's only tested with GNOME 51:

```bash
extstream install https://github.com/jsunyermias/gJDownloader
```

From the sources, it can also be installed with:

```bash
extension/install.sh
# Log out and in again, and then:
gnome-extensions enable gjdownloader@jsunyermias.github.io
```

## License

gJDownloader is licensed under the [GPL-3.0-or-later](LICENSE).
