<p align="center">
  <img src="data/resources/icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg" width="160" alt="gJDownloader">
</p>

<h1 align="center">gJDownloader</h1>
<p align="center"><em>JDownloader at heart, GNOME by design.</em></p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#tour">Tour</a> ·
  <a href="#connections">Connections</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#security-and-privacy">Security</a> ·
  <a href="#building-and-contributing">Building</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/downloads-dark.png">
    <img src="docs/downloads-light.png" width="800" alt="The list of downloads: packages and files with their progress and speed, and what failed in red">
  </picture>
</p>

gJDownloader is a native GNOME client for [JDownloader 2](https://jdownloader.org/), written in Rust with GTK 4 and
[libadwaita](https://gnome.pages.gitlab.gnome.org/libadwaita/). It starts JDownloader without its Swing window, talks to
its remote API, and shows downloads, links, accounts, captchas and settings in a window that belongs in your desktop. It
can also control a JDownloader that is already running on another computer.

**JDownloader is the engine, and always will be.** It crawls the links, knows the hosters, downloads the files and
extracts them. None of that is reimplemented here, so gJDownloader can't download anything without it, and every fix that
the JDownloader team makes for a website reaches you through JDownloader's own updates.

| | |
| --- | --- |
| **Toolkit** | GTK 4.18, libadwaita 1.7, GtkSourceView 5.16 or later |
| **Languages** | Rust for the application, JavaScript (GJS) for the GNOME Shell extension |
| **Engine** | JDownloader 2, on the Java 21 of the Flatpak or on the Java of your system |
| **Architectures** | x86_64 and aarch64 |
| **Translations** | 24 languages, which can be changed from the main menu |
| **License** | GPL-3.0-or-later |

## Install

```shell
flatpak install --user https://jsunyermias.github.io/gJDownloader/gjdownloader.flatpakref
```

This adds the signed repository of the project, so `flatpak update` and your software application keep it up to date.
The GNOME runtime comes from [Flathub](https://flathub.org). Each
[release](https://github.com/jsunyermias/gJDownloader/releases/latest) also has the Flatpak of each architecture as a
file, and the extension for GNOME Shell as a `.zip`.

The first time that you open it:

1. Choose [how to connect to JDownloader](#connections). *Local Connection* is the recommended one, and needs no account.
2. JDownloader is downloaded from `installer.jdownloader.org`, unless you connect to another computer. It then updates
   itself, as always.
3. A [Firefox only for captchas](#captchas) is installed in the background: about 90 MB to download, 330 MB on disk.

Paste some links and select *Continue*. No setting has to be changed to start.

> [!NOTE]
> The Flatpak is the supported package. A [FlatImage](https://github.com/jsunyermias/gJDownloader/issues/2) is planned,
> and there isn't one yet.

## Tour

### Downloads

Packages and their files are one tree. Each row is its own progress bar, with the speed, the time left, the size and the
percentage. The bar of a package is drawn from its files, so you can see which part of it has failed without opening it.

- Start, stop, pause into a slow mode, force a download, or mark the link after which everything has to stop.
- Search, filter, and sort by several criteria, also inside the packages. Drag rows to reorder them.
- Clean up by state: finished, failed, disabled or offline. You choose whether their files go to the trash.
- Split a package by hoster, move links to a new one, change priorities, or reset what was downloaded.
- Give a file the CRC32, MD5, SHA-1, SHA-256 or SHA-512 that it should have, and it's verified when it finishes.

### Links

What you paste or copy arrives here first. JDownloader crawls it and tells what is online, and you decide what to
download.

<p align="center">
  <img src="docs/links-light.png" width="800" alt="The list of links, with their hosters and availability, and the properties of a package beside it">
</p>

The *Properties* panel edits the selection in place: name, folder, priority, download and extraction passwords, comment,
tags, chunks. It's beside the list or below it, as you prefer, and takes the place of the list in narrow windows. Videos
and music can have several variants, and you can choose one or add more of them as separate links.

<p align="center">
  <img src="docs/add-light.png" width="800" alt="The dialog to add links, with their folder, package name, priority and passwords">
</p>

It opens DLC, CCF, RSDF, SFDL, Metalink and NZB containers, also from the file manager. It creates DLC files too, which
JDownloader's API can't do: the links are encrypted here with a random key, and only that key is sent to the DLC service
of JDownloader.

### Settings

The pages for everyday use are native: folders, limits, notifications, reconnection, accounts, rules for links
(*Link filter*) and for packages (*Package Manager*). The extensions of JDownloader that have a page here are the archive
extractor, the event scripter, the folder watch, the shutdown and the scheduler. *Plugins* and *Advanced Settings* are
built from what JDownloader says that it has, with a search.

<p align="center">
  <img src="docs/settings-dark.png" width="800" alt="General settings: download folder, simultaneous downloads and speed limits">
</p>

Some of the advanced ones are made for JDownloader's own window, and that is the best place to change them. *Open*, in
*Settings → General → JDownloader*, closes gJDownloader and opens that window with the same profile, so nothing has to be
set up twice. *Window Scale*, in the same place, is how big it's drawn: as your desktop has it, or from 100% to 400%.

### Captchas

- **With an image**, they're answered in a dialog, by typing or by clicking on it.
- **reCAPTCHA and hCaptcha** need a real browser. gJDownloader installs a Firefox ESR of its own, with the extensions
  MyJDownloader and uBlock Origin. It opens when there is one to solve and closes by itself afterwards. Your own
  browser and its profile are never touched.

Others, such as **Cloudflare Turnstile**, can't be solved here: JDownloader has no way to ask for them without its own
window, and skips the download. A notification tells you when that happens.

Closing the window before solving it leaves the captcha for later. If gJDownloader is in the background, a notification
tells you.

### Appearance

It follows the light or dark style of the system, or the one that you choose. There are five palettes besides GNOME's
(gJDownloader, Sepia, Nord, Solarized and Catppuccin), and a paper background that is generated by the program.

<table>
  <tr>
    <td align="center"><img src="docs/palette-gjdownloader-light.png" width="390" alt="gJDownloader palette, light"><br><sub>gJDownloader, light</sub></td>
    <td align="center"><img src="docs/palette-gjdownloader-dark.png" width="390" alt="gJDownloader palette, dark"><br><sub>gJDownloader, dark</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/palette-paper-light.png" width="390" alt="Sepia palette on paper"><br><sub>Sepia on paper</sub></td>
    <td align="center"><img src="docs/palette-nord-dark.png" width="390" alt="Nord palette, dark"><br><sub>Nord, dark</sub></td>
  </tr>
</table>

### In the background

Downloads can go on with the window closed. Notifications tell what is complete, what failed, and what needs you, with
buttons to act on it: open the file, try again, solve the captcha. Each kind can be turned off.

## GNOME Shell extension

While gJDownloader is running, your downloads and links are one click away, in the top bar or in the quick settings.

<table>
  <tr>
    <td align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/extension-downloads-dark.png">
        <img src="docs/extension-downloads-light.png" width="390" alt="Panel with the downloads, from the top bar">
      </picture><br><sub>Downloads</sub>
    </td>
    <td align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/extension-links-dark.png">
        <img src="docs/extension-links-light.png" width="390" alt="Panel with the links, from the top bar">
      </picture><br><sub>Links</sub>
    </td>
  </tr>
  <tr>
    <td align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/extension-package-dark.png">
        <img src="docs/extension-package-light.png" width="390" alt="The files of a package, with the menu to clean up">
      </picture><br><sub>The files of a package, and what can be cleaned up</sub>
    </td>
    <td align="center">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/extension-settings-dark.png">
        <img src="docs/extension-settings-light.png" width="390" alt="Settings of the extension: location, icon, speed, appearance, width and visible downloads">
      </picture><br><sub>Its settings</sub>
    </td>
  </tr>
</table>

It also does two things that a Wayland application can't do by itself: it notices what you copy in other windows, to
capture its links when *Clipboard* is on, and it lets gJDownloader start hidden when you log in.

**To install it**, open *About gJDownloader → Extension for GNOME Shell*, and log out and in again. It's written for
**GNOME 48**. gJDownloader updates it along with itself, and GNOME uses each update from the next login. The `.zip` of the
releases works with `gnome-extensions install`, and with [Extstream](https://github.com/Vyachean/extstream), which has only
been tested with GNOME 51.

## Connections

| | **Local Connection** | **MyJDownloader** | **MyJDownloader Remote** | **Deprecated API** |
| --- | --- | --- | --- | --- |
| JDownloader runs in | this computer | this computer | another computer | this computer |
| Account | none | MyJDownloader | MyJDownloader | none |
| Commands go through | loopback | [Direct Connection](#myjdownloader) | the relay of MyJDownloader | loopback |
| Encrypted | yes | yes | yes | **no** |
| Internet needed to start | no | yes | yes | no |
| Also from my.jdownloader.org | no | yes | yes | no |
| Choose it if | you only use it here | you also want it on your phone or the web | it already runs in a server or a NAS | nothing else works |

You can change it at any time in *Settings → Operation Mode and MyJDownloader*, which restarts gJDownloader. The one that you choose is the only one that is
used: if it fails, gJDownloader says so, and never tries another behind your back.

**Another computer is always reached through MyJDownloader.** It's the service that the JDownloader team built and
maintains for this. gJDownloader is a client of it, and doesn't intend to replace it or to compete with it.

### Local Connection

Without its window, JDownloader only takes orders from a MyJDownloader server. So gJDownloader gives it one: a minimal
implementation of that protocol, inside its own process, which only listens on the loopback interface.

- Each start has a new RSA-2048 certificate for `localhost`, made by `openssl`. It's trusted through a private copy of
  Java's `cacerts` that only that JVM is given. The trust store of your system isn't changed.
- Each start also has a new random password, device and session tokens. Signatures are checked, and a repeated request is
  rejected.
- Nothing is sent to MyJDownloader.
- While it runs, the profile of JDownloader has that temporary account. Your own settings of MyJDownloader are kept in a
  backup, and put back when it closes, or at the next start if it didn't end well.

It needs `openssl` and the `keytool` of Java, which the Flatpak has. The few captchas that can only be answered in the
website of MyJDownloader can't be answered this way. JDownloader may also listen in the local network, as it does with an
account, but only accepts who has the keys of that session.

### MyJDownloader

It needs a free and confirmed [account](https://my.jdownloader.org/). gJDownloader finds the port where the JDownloader of
this computer accepts Direct Connections, checks that it answers with the right keys, and sends the commands straight
to it. The account only opens the session: the commands of this window don't travel through the Internet.

JDownloader itself stores the email and the password in plain text in its profile. gJDownloader limits that file to your
user (mode `0600`) and never passes them in a command line, but any backup of the profile has them.

### MyJDownloader Remote

1. In the other computer, sign in to MyJDownloader from the settings of its JDownloader.
2. In gJDownloader, choose *MyJDownloader Remote* and log in with the same account.
3. Choose the device and select *Connect*.

There are no ports to open, and neither Java nor JDownloader is needed in this computer. The account and the device are
asked for each time, as they aren't saved.

- With several devices, *Switch to* in the main menu or *Device* in the settings changes to another, and the extension for GNOME Shell follows it.
- Folders are typed as they are in the other computer. What only makes sense for local files isn't offered, such as
  opening them or verifying their hash.
- JDownloader can't be closed or restarted from here, and goes on when you close gJDownloader.
- Captchas are solved here, for the other computer. Each account has its own Firefox profile, which doesn't get your
  password: to sign in to its extension, use *MyJDownloader in Firefox*, in the same page of the settings.

### Deprecated API

The old HTTP interface of JDownloader, in `127.0.0.1:5128`. It has neither encryption nor a password, so any program of
this computer can use it, and AppWork may remove it at any time. It's here as a last resort.

## How it works

```mermaid
flowchart LR
  subgraph desktop["Your desktop"]
    shell["GNOME Shell<br>extension"]
    app["gJDownloader<br>GTK 4, Rust"]
    firefox["Firefox ESR<br>for captchas"]
  end
  subgraph engine["JDownloader"]
    jd["Headless JVM<br>in this computer"]
  end
  relay["MyJDownloader<br>api.jdownloader.org"]
  other["JDownloader in<br>another computer"]
  shell -- "D-Bus, allowlist" --> app
  app -- "loopback" --> jd
  app -- "loopback page" --> firefox
  app -- "Remote only" --> relay --> other
```

### The engine

gJDownloader starts `java -jar JDownloader.jar` with `-Djava.awt.headless=true`, in its own profile folder, and keeps the
options of your `JDownloader2.vmoptions`. When JDownloader replaces its own process to update, the new one is recognized
through `/proc` by its folder and its marks, and followed until it's ready. Before a port is used, it's checked that its
socket belongs to that process, and not to something else that is listening there. The dot in the corner of the window
tells how JDownloader is, and restarts it.

### The protocol

Three of the four connections speak the MyJDownloader protocol, implemented in
[`src/jd/api/direct.rs`](src/jd/api/direct.rs):

| Step | How |
| --- | --- |
| Login secrets | SHA-256 of the email, the password and `server` or `device`. The password is never sent |
| Session keys | SHA-256 of the secret and the session token |
| Requests to the server | signed with HMAC-SHA256 |
| Commands to the device | JSON in AES-128-CBC with PKCS#7 padding, in Base64 |
| Answers | decrypted, and rejected if their request id isn't the expected one |

HTTP redirects aren't followed. A session that expires is renewed, but a command that changed something is never repeated
by itself, as it may have been applied already.

### The window

- **The network never runs in the main thread of GTK.** Requests are made in worker threads, and their results come back
  to the main loop.
- **State is polled every two seconds** and applied over the existing rows, so the selection, the scroll and what is open
  stay as they were.
- **Changes go through one ordered queue.** Two quick changes of the same setting always end in the second one, and
  closing waits for those that are pending.
- **A slow connection doesn't pile up.** The relay gets ten requests at a time at most, independent reads run in parallel,
  and polls are skipped when there are too many waiting. An answer from before a change, or from the previous device, is
  discarded.

### Where things are

In the Flatpak, `~/.config` is `~/.var/app/io.github.jsunyermias.gjdownloader/config` and `~/.local/share` is
`~/.var/app/io.github.jsunyermias.gjdownloader/data`.

| Path | What it has |
| --- | --- |
| `~/.config/gdownloader/` | settings of gJDownloader, tags, hashes and granted folders, in JSON |
| `~/.local/share/gdownloader/jdownloader/` | JDownloader and its profile: accounts, lists and settings, in `cfg/` |
| `~/.local/share/gdownloader/firefox/` | the Firefox for captchas |
| `~/.local/share/gnome-shell/extensions/gjdownloader@jsunyermias.github.io/` | the extension, outside the sandbox |

To use another JDownloader, set `JDOWNLOADER_JAR` to the path of its `JDownloader.jar`. For a detailed log, run it with
`RUST_LOG=debug`. Paths and web addresses are left out of the log.

## Security and privacy

- **No telemetry.** gJDownloader connects to JDownloader's servers for its installer, MyJDownloader and DLC files, and to
  Mozilla's for the captcha browser. JDownloader and the hosters make their own connections.
- **Downloads of programs are checked.** The installer of JDownloader is only accepted through HTTPS, with limits of size
  and time, and replaces the old one once it's complete. Firefox is compared with the SHA-256 that Mozilla publishes.
- **The extension can only do what its panels do.** gJDownloader answers to the process that owns `org.gnome.Shell` in the
  session bus, for a [closed list of methods](src/gui/shell_api.rs). It never has your password.
- **Settings are saved atomically**, with mode `0600`. A failed write leaves the previous file.

The Flatpak asks for these permissions:

| Permission | Why |
| --- | --- |
| Network | JDownloader |
| Wayland, X11, IPC and GPU | the window, and the one of JDownloader, which only works with X11 |
| PulseAudio | the sounds that a script of JDownloader can play |
| `xdg-download` | your Downloads folder. Any other is granted by the file chooser, through the portal |
| Folder of its extension, `org.gnome.Shell.Extensions` | installing, updating and enabling the extension |
| `org.gnome.Shell` (only to see it) | knowing that a request comes from the Shell |
| `org.freedesktop.login1` | turning the computer off or suspending it when the downloads end, if you ask for it |

How to back up a profile or move it to another computer, and what to protect, is in
[permissions, backup and recovery](docs/package-review.md#trust-boundaries-and-recovery).

## Building and contributing

In Debian or Ubuntu, with [Rust](https://rustup.rs/) and versions of the libraries like those above:

```shell
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev default-jre openssl
git clone https://github.com/jsunyermias/gJDownloader.git
cd gJDownloader
cargo run --release
```

The Flatpak builds offline from pinned sources, with `flatpak-builder` and the Flathub remote:

```shell
flatpak-builder --user --install --install-deps-from=flathub --force-clean target/flatpak flatpak/io.github.jsunyermias.gjdownloader.yml
```

Before a pull request, run the same as the [CI](.github/workflows/build-linux.yml), which does it on x86_64 and aarch64
with Rust 1.101.0:

```shell
cargo build --locked --all-targets
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
python3 flatpak/cargo-sources.py --check   # without --check, after changing Cargo.lock
```

| Folder | What is there |
| --- | --- |
| [`src/jd/`](src/jd) | JDownloader: its process, the four connections, its API, settings and captchas |
| [`src/gui/`](src/gui) | the window: lists, properties, settings, notifications, palettes |
| [`extension/`](extension) | the extension for GNOME Shell. `extension/install.sh` installs it from here |
| [`i18n/`](i18n) | translations: `po/` is edited, and `mo/` is made from it with `msgfmt` |
| [`data/`](data) | icons, styles, desktop entries and AppStream metadata |
| [`flatpak/`](flatpak) | the manifest, the pinned crates and the publication of the repository |

<details>
<summary><strong>How a release is made</strong></summary>

1. A tag `vX.Y.Z` has to match the version in `Cargo.toml`, the AppStream metadata, the changelog and the extension.
2. Push the tag and wait for [`release.yml`](.github/workflows/release.yml) to finish. It prepares a draft with the
   two signed Flatpaks, the Flatpak reference, the GNOME Shell extension and the notes from the changelog.
3. Publish that draft. [`publish.yml`](.github/workflows/publish.yml) checks the files and updates the signed
   OSTree repository on GitHub Pages. From then on, `flatpak update` finds it.

If GitHub already created a release with the tag, the build fills in the missing files and notes on that release.
It leaves existing files intact. Publication waits up to 30 minutes for the build. If the wait expires, check
the build and run **publish** manually for the latest stable release.

</details>

Translations and bug reports are as welcome as code. In an [issue](https://github.com/jsunyermias/gJDownloader/issues), say
your version, the desktop, the connection that you use and how to repeat it. Read the log before sharing it: it may still
have names of files.

## Credits

- **[JDownloader](https://jdownloader.org/)**, by AppWork, does the hard part. If it's useful to you, *Donate to JDownloader*
  is in the main menu.
- **[gDownloader](https://github.com/xfuentes/gDownloader)**, by Xavier Fuentes, is where this began as a fork. It has
  changed a lot since then.
- The changes of this fork, also the extension and the translations, are made with AI: Claude Opus, GPT Sol and Astra.

gJDownloader is free software under the [GPL-3.0-or-later](LICENSE). It's an independent project, not made by AppWork,
Mozilla or GNOME.
