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

### New to download managers?

A download manager is a program that downloads files instead of your browser. You give it the links and it
does the rest: it downloads several at once, tries again if something fails and extracts the compressed files.
They are very common, and most people only paste links and wait.

[JDownloader](https://jdownloader.org/) is one of the best-known ones. Its team has spent many years teaching it
how to download from a great many websites, and keeps it up to date when they change. A project like this one
can't redo that work or replace it. That's why gJDownloader uses it for everything: JDownloader looks for the
links, downloads them and extracts the files, and gJDownloader shows how it goes and passes on your orders.
**Without JDownloader, it can't download anything.**

JDownloader has hundreds of options, and its window shows a lot of them at once, which can be overwhelming at
first. As making another JDownloader isn't possible, gJDownloader gives it another window. It isn't a simpler
program: it keeps what you use every day at hand and the rest out of the way. To start, you don't have to change
any setting.

For the advanced settings, use JDownloader's own window: some are made for it, and others change
with each website, router or extension, so gJDownloader can't follow them all. Both windows are of the same
program, so what you change in one also applies to the other.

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
- **MyJDownloader & Captchas:** with or without an account of MyJDownloader, captchas with an image can be
  answered in a dialog, and reCAPTCHA and hCaptcha in a Firefox that is ready for it, with the extensions
  MyJDownloader and uBlock Origin. It's only for them, installed when gJDownloader is first opened (about
  90 MB, and 330 MB once installed) and updated every day.
- **Package Manager (Packagizer):** rules that automatically set download settings (destination,
  auto-extract, auto-start...) based on a package or file's properties.
- **Extension Manager:** manage JDownloader extensions and set up those that are enabled: extraction
  of archives, scripts (Eventscripter), watched folders, scheduler and shutdown.
- **Reconnection and Link Filter:** another IP address with UPnP or a script for the router, and rules
  to leave out links.
- **All the Settings:** those of each plugin (hosters and captcha services) and the advanced ones of
  JDownloader, with a search. Some may be wrong or have no effect here: gJDownloader aims to be a pleasant
  interface for everyday use, and for advanced settings we encourage you to use JDownloader itself, which opens from
  Settings > General > JDownloader or from the main menu.
- **Clipboard Monitoring:** automatically detects and captures links copied to the clipboard, mirroring
  JDownloader's own detection behavior.
- **Notifications and Background:** it can go on with its window closed, and has desktop
  notifications with buttons to act on what they tell: downloads complete or failed, new links, captchas... Each can be turned off.
- **Extension for GNOME Shell:** the downloads and the links in the top bar or in the quick settings.
- **Adaptive:** follows the system's light or dark style, or the one you choose, and fits narrow windows.
- **Palettes:** besides GNOME's, gJDownloader, Sepia, Nord, Solarized and Catppuccin, light and dark, and a
  background like paper with less blue light.
- **Multilingual:** available in 24 languages, which can be chosen from the main menu.

## Screenshots

<p align="center">
  <img src="docs/downloads-light.png" width="800" alt="Downloads"><br>
  <sub>Downloads: packages and files with their progress, and in red what failed</sub>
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

### Palettes

<p align="center">
  <img src="docs/palette-gjdownloader-light.png" width="390" alt="gJDownloader palette, light">
  <img src="docs/palette-gjdownloader-dark.png" width="390" alt="gJDownloader palette, dark"><br>
  <sub>gJDownloader, with the colors of the icon</sub>
</p>

<p align="center">
  <img src="docs/palette-paper-light.png" width="390" alt="Sepia palette on paper">
  <img src="docs/palette-nord-dark.png" width="390" alt="Nord palette, dark"><br>
  <sub>Sepia on paper, and Nord</sub>
</p>

### The extension for GNOME Shell

<p align="center">
  <img src="docs/extension-downloads-light.png" width="390" alt="Downloads in the top bar, light">
  <img src="docs/extension-downloads-dark.png" width="390" alt="Downloads in the top bar, dark"><br>
  <sub>Downloads, from the top bar</sub>
</p>

<p align="center">
  <img src="docs/extension-package-light.png" width="390" alt="Files of a package, light">
  <img src="docs/extension-package-dark.png" width="390" alt="Files of a package, dark"><br>
  <sub>The files of a package, with the menu to clean up</sub>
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

The first time, gJDownloader asks how to connect to JDownloader. The first three options run it on this computer.

- **Local connection (recommended if you only use it in this computer):** without an account. JDownloader
  only runs without its window if it can log in to MyJDownloader, so gJDownloader gives it a server of its
  own, which only listens in this computer, with a password that changes each time. Nothing is sent to
  MyJDownloader. The requests are encrypted as with an account. It needs OpenSSL and the `keytool` of
  Java. The few captchas that can only be answered in the site of MyJDownloader can't be answered.
  JDownloader accepts requests from the local network too, as with an account, but only with the keys
  of that time. While it's open, its settings have that temporary account: yours come back when it's
  closed, or the next time if it didn't end well.
- **MyJDownloader:** encrypted, over its Direct Connection. It needs a free and confirmed
  [MyJDownloader account](https://my.jdownloader.org/), and Internet access each time it starts.
  JDownloader stores the email and password in its local settings in plain text, so protect the profile
  and its backups. JDownloader can also be controlled from my.jdownloader.org with that account, and its
  listener may be reachable from the local network. The commands of gJDownloader never go through the
  cloud.
- **Deprecated API (discouraged):** without an account. It only listens in this computer, but it asks
  for no password, so any program in it can control JDownloader. AppWork may remove it at any time, and
  gJDownloader would stop working until another one is chosen.
- **MyJDownloader Remote:** start JDownloader on the other computer and sign in to
  [MyJDownloader](https://my.jdownloader.org/) there. In gJDownloader, log in to the same account,
  choose the online device and select *Connect*. All device requests go through the encrypted
  MyJDownloader HTTPS relay. Direct Connection can stay disabled. No local Java installation or
  port forwarding is required. The app remembers the mode and asks for the account and device
  each time. Downloads and destination paths belong to the remote computer. Local file browsing,
  checksum verification and engine restarts are unavailable. Quitting leaves the device running.
  To switch devices, use *Switch to* in the main menu or *Settings → General → Device*. The GNOME
  Shell extension follows your selection. *Open MyJDownloader* opens the website in your default
  browser. Enter download and extraction paths as they appear on the remote device.

Remote captcha requests and answers use your active MyJDownloader session. The dedicated Firefox
keeps a separate profile for each remote account. To sign in to the extension itself, open
*Settings → Account Manager → MyJDownloader in Firefox*, select the MyJDownloader toolbar icon,
sign in with the same account and close Firefox. The extension manages its own sign-in. gJDownloader
does not copy your password or relay session into the browser. Sign out from the same toolbar icon
to remove the extension's login.

The connection can be changed in Settings → Account Manager, with *Change Connection…* or by logging out of
MyJDownloader. Those that aren't chosen are never used as a fallback.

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

The Flatpak includes Java. For local connections the app downloads JDownloader from its official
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
