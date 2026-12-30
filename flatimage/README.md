# FlatImage application layer (experimental, x86-64)

This is a build component for [#2](https://github.com/jsunyermias/gJDownloader/issues/2).
There is no supported FlatImage download yet. Use Flatpak for a ready-to-install package.

## Build and inspect

Build on Debian 13 x86-64 with the dependencies in the main README. Download
[core-x86_64.flatimage from v3.0.0-alpha.1](https://github.com/flatimage/flatimage/releases/tag/v3.0.0-alpha.1)
into an empty directory outside the checkout. The script checks the GitHub release
asset digest before running it. Run from the checkout with OUT set to that directory.

```bash
cargo build --release --locked
chmod +x "$OUT/core-x86_64.flatimage"
flatimage/app-layer.sh "$OUT/core-x86_64.flatimage" target/release/gjdownloader "$OUT/app.layer"
cd "$OUT"
cp -n core-x86_64.flatimage inspect.flatimage
./inspect.flatimage fim-layer stack add --mount=/opt/gjdownloader ./app.layer
./inspect.flatimage fim-layer stack list
```

Look for one layer mounted at /opt/gjdownloader. The inspection copy has no
operating system. Never distribute it. The layer contains the executable,
resources, desktop file, icon, AppStream and MIME definitions. It excludes
JDownloader. Desktop registration on the host needs a separate FlatImage manifest.

## Release gates

- Prepare a clean Debian 13 root with GTK 4.18, libadwaita 1.7, GtkSourceView 5.16,
  Adwaita icons, fonts, CA certificates and a full Java 21 runtime including AWT.
  Build the executable against that baseline. Check shared libraries, compiled schemas
  and Java in the image. Boot /opt/gjdownloader/bin/gjdownloader with forwarded arguments.
- Test Wayland, X11 for Java, audio, GPU and network individually. Review session
  bus exposure before enabling notifications. FlatImage dbus_user has a different
  scope from Flatpak filtered bus access. Avoid home and host extension directory grants.
- Bind a dedicated persistent profile and a user-selected download folder. Verify
  XDG_CONFIG_HOME/gdownloader and XDG_DATA_HOME/gdownloader/jdownloader survive
  replacement and renaming of the executable. Check paused downloads after restart.
  The Flatpak-specific portal alias code does not run in FlatImage.
- Test an offline first launch, installer retry, update and rollback, opening each MIME
  type from the host, and concurrent installation with Flatpak. Check the shared
  application ID and single-instance file forwarding before enabling desktop integration.
- Measure image size and verify the replacement procedure before adding a release
  artifact. Keep ARM builds and automatic updates out of the support matrix until tested.
