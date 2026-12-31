<p align="center">
  <img src="data/resources/icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg" width="160" alt="gJDownloader">
</p>

<h1 align="center">gJDownloader</h1>
<p align="center"><em>JDownloader at heart, GNOME by design.</em></p>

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
- **Downloads Manager:** packages and their files with their progress, search, filters and sorting, and
  full control over active downloads
  (start/pause/stop, reordering, priorities).
- **Properties:** a panel beside or below the list to see and change what is selected: name, folder,
  priority, passwords, extraction...
- **Link Containers:** creates DLC files, and opens DLC, CCF, RSDF, SFDL, Metalink and NZB files, also from the file manager
  once installed.
- **Account Manager:** manage premium hoster accounts, with automatically fetched hoster favicons.
- **MyJDownloader & Captchas:** with an account of MyJDownloader, captchas with an image can be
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
- **Extension for GNOME Shell:** the downloads and the links in the top bar or in the quick settings.
- **Adaptive:** follows the system's light or dark style, or the one you choose, and fits narrow windows.
- **Multilingual:** available in 24 languages, which can be chosen from the main menu.

## Screenshots

<p align="center">
  <img src="docs/downloads-light.png" width="800" alt="Downloads"><br>
  <sub>Downloads: packages and files with their progress</sub>
</p>

<p align="center">
  <img src="docs/downloads-dark.png" width="800" alt="Downloads, dark"><br>
  <sub>The same in the dark style, with the properties below the list</sub>
</p>

<p align="center">
  <img src="docs/links-light.png" width="800" alt="Links"><br>
  <sub>Links: what was found, before downloading it, with the properties beside</sub>
</p>

<p align="center">
  <img src="docs/settings-dark.png" width="800" alt="Settings, dark"><br>
  <sub>Settings: those of JDownloader, its plugins and its extensions</sub>
</p>

<p align="center">
  <img src="docs/add-light.png" width="800" alt="Adding links"><br>
  <sub>Adding links</sub>
</p>

### The extension for GNOME Shell

<p align="center">
  <img src="docs/extension-downloads-light.png" width="390" alt="Downloads in the top bar, light">
  <img src="docs/extension-downloads-dark.png" width="390" alt="Downloads in the top bar, dark"><br>
  <sub>Downloads, from the top bar</sub>
</p>

<p align="center">
  <img src="docs/extension-links-light.png" width="390" alt="Links in the top bar, light">
  <img src="docs/extension-links-dark.png" width="390" alt="Links in the top bar, dark"><br>
  <sub>Links, from the top bar</sub>
</p>

<p align="center">
  <img src="docs/extension-settings-light.png" width="390" alt="Settings of the extension, light">
  <img src="docs/extension-settings-dark.png" width="390" alt="Settings of the extension, dark"><br>
  <sub>Settings of the extension</sub>
</p>

## Connection with JDownloader

Choose a connection on first run. Use **Change connection…** in Settings → Account Manager
or after a startup error to choose again. Each mode is explicit.

- **MyJDownloader Local (experimental)** runs a small session service inside gJDownloader.
  It starts the local engine with a temporary identity and sends commands directly over loopback.
  No official account is needed. Installing or updating the engine and downloading files still need
  network access. Requires Linux, Java with keytool, OpenSSL and an executable temporary directory.
- **MyJDownloader Remote (experimental)** signs in with an official account and lists its devices.
  Select a connected device and click **Connect**. The regular Downloads, Links and Settings
  views control that device through the official relay, without launching Java on the desktop.
  Changes and deletions affect the selected device. Enter destination paths as they appear on
  that computer. Local file browsing and desktop clipboard monitoring are disabled.
  Credentials are kept in memory for the session. Log out from Account Manager to switch devices.
- **MyJDownloader Direct (recommended):** encrypted, over its Direct Connection. It needs a free and confirmed
  [MyJDownloader account](https://my.jdownloader.org/), and Internet access each time it starts.
  JDownloader stores the email and password in its local settings in plain text, so protect the profile
  and its backups. JDownloader can also be controlled from my.jdownloader.org with that account, and its
  listener may be reachable from the local network. The commands of gJDownloader never go through the
  cloud.
- **Deprecated API (discouraged):** without an account. It only listens in this computer, but it asks
  for no password, so any program in it can control JDownloader. AppWork may remove it at any time, and
  gJDownloader would stop working until MyJDownloader is chosen.

See [connection testing and limitations](docs/connections.md) before trying either experimental mode.
There is no automatic fallback between connection modes.

Update the GNOME Shell extension together with the app and start a new desktop
session. The extension asks the running app for a limited set of actions over
D-Bus. It does not need your password or session token.

## Installation

### Flatpak

```shell
flatpak install --user https://jsunyermias.github.io/gJDownloader/gjdownloader.flatpakref
```

The [releases](https://github.com/jsunyermias/gJDownloader/releases/latest) also have that link and the
Flatpak as a file, for x86_64 and aarch64, which is updated from the same place.

It's then updated like any other Flatpak, with `flatpak update` or from the software application of the
desktop. It has all that it needs, also Java, so it works in older systems too. What it runs with comes
from [Flathub](https://flathub.org).

The Flatpak includes Java. On first launch the app downloads JDownloader from its official
website. JDownloader then updates itself. Downloads go to your Downloads folder or locations
you grant through the folder picker. The package also has desktop integration permissions.
See [permissions, profile backup and recovery](docs/package-review.md) before moving your data.

### FlatImage

[FlatImage support is experimental](https://github.com/jsunyermias/gJDownloader/issues/2).
There is no supported standalone image yet. Use the Flatpak above for regular updates.

### Extension for GNOME Shell

An icon in the top bar, or a button in the quick settings, while the program is running, that opens a menu with the downloads, to start, pause and stop them
and open their folders, and with the links, to add more, also from DLC files, and download them.
A click on a package shows its files. It also monitors the clipboard while
using other windows, which Wayland doesn't let the program do by itself, and lets it start
hidden and keep running with its window closed. It can also show the download speed beside its icon, and its look,
width and number of visible downloads can be changed in its settings.

It's for GNOME 48. The program installs it from **About gJDownloader → Extension for GNOME Shell**, and
GNOME loads it the next time that you log in. From then on it's updated along with the program, which has
permission for the folder of its extension and for the service of GNOME that enables them.

It's also in the [releases](https://github.com/jsunyermias/gJDownloader/releases/latest) as a `.zip`, for
`gnome-extensions install` or [Extstream](https://github.com/Vyachean/extstream), which is only tested with
GNOME 51.

## Development

```shell
git clone https://github.com/jsunyermias/gJDownloader.git
cd gJDownloader
cargo build --release
```

It needs `build-essential pkg-config libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev` in Debian and
Ubuntu, and a Java runtime to run JDownloader. The Flatpak is built with `flatpak-builder`, with Flathub
among the remotes:

```shell
flatpak-builder --user --install --install-deps-from=flathub --force-clean target/flatpak flatpak/io.github.jsunyermias.gjdownloader.yml
```

After changing `Cargo.lock`, run `python3 flatpak/cargo-sources.py`. `extension/install.sh` installs the
extension from the sources.

## License

gJDownloader is licensed under the [GPL-3.0-or-later](LICENSE).
