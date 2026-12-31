# Experimental connection modes

The engine protocol was checked against [JDownloader and AppWork source](https://github.com/mycodedoesnotcompile2/jdownloader_mirror/tree/50f6230ee24391fa5e16aa316bc149704df0d2b4).
See [session and device requests](https://github.com/mycodedoesnotcompile2/jdownloader_mirror/blob/50f6230ee24391fa5e16aa316bc149704df0d2b4/svn_MyJDownloaderClient/src/org/jdownloader/myjdownloader/client/AbstractMyJDClient.java)
and [device registration and session revalidation](https://github.com/mycodedoesnotcompile2/jdownloader_mirror/blob/50f6230ee24391fa5e16aa316bc149704df0d2b4/svn_trunk/src/org/jdownloader/api/myjdownloader/MyJDownloaderConnectThread.java).

## Local

Use a disposable JD installation for initial testing. The desktop app creates a new local identity
on each launch. A small Rust TLS service handles signed session requests, device registration and
revalidation. Its client session and device ID stay in memory. Commands use the existing Direct
Connection codec and verify JVM ownership of the local listener. The service has no download API,
remote relay, cloud captcha exchange or push notification delivery.

The temporary profile contains a random password. The launcher moves the existing MyJDownloader
settings and session cache aside before writing the temporary settings. It restores them after
the engine exits. A subsequent managed startup attempts recovery after a crash. If the profile
has been changed externally, recovery stops. With all instances closed, preserve both versions
before inspecting the .gjd-backup and .gjd-session-backup files in cfg. Avoid editing the profile
during a session. Engine logs, settings, backups and processes with the same UID must be trusted.

This mode uses TCP. The auth listener binds to 127.0.0.1. JD's LAN listener normally requests a
wildcard address. A small Linux C library compiled by build.rs is loaded with LD_PRELOAD for the
local JVM and can be inherited by its children. It narrows wildcard binds to loopback. Startup
tests a bind in a Java subprocess. Device requests additionally require an IPv4 loopback listener.
This affects other JVM listeners and forces IPv4. It does not sandbox JD, prevent outbound traffic,
or guarantee isolation after an external updater relaunch. No DNS or system trust changes are made.
The launcher adds a per-run localhost certificate to a private copy of Java's default trust store.
Temporary files may survive a forced desktop termination. The in-memory TLS key expires with the
process. On a network or port conflict, restart the desktop app. Never retry a write automatically.

## Remote

The desktop authenticates with api.jdownloader.org over HTTPS. The device selector uses signed
listdevices requests. Each command addresses one validated device ID and checks the response ID.
After checking toolbar/getStatus, the selector opens the same main window and JdApi used by
the local transports. The window title, status indicator and Account Manager identify the device.
Settings loaders wait for the connection before starting their timeouts. One device is active per
run. Log out or use Change connection in Account Manager to restart the client and select another.
The desktop requests session invalidation on a worker thread. Abrupt termination may leave a
session until the provider expires it. If the session expires, sign in again.

Remote operations, including changing settings or deleting files, affect the selected device.
The client never launches Java for this mode, exits the remote JVM on shutdown or substitutes
a different transport. It disables local engine actions, extension installation/removal, local
folder browsing, file verification, desktop router discovery, background clipboard ingestion
and GNOME Shell commands. Enter absolute remote paths for downloads and extraction.
Local free-space checks and saved-list metadata are unavailable. Tags use device-specific keys.
The remote engine and its plugins determine which API calls are supported.

## Verification

Run the standard tests on Linux with loopback available. A C compiler is required for the build.

```sh
cargo build --locked
cargo test --locked
python3 flatpak/cargo-sources.py --check
```

With a trusted development classes tree and the corresponding absolute resource and library
classpath, run the opt-in headless check. It uses two disposable launches and no account.

```sh
JD_CLASSES=/absolute/classes JD_RESOURCES=/absolute/resources:/absolute/libs/* \
  cargo test --locked headless_local_session -- --ignored --nocapture
```

OpenJDK 21 and the development engine passed toolbar readiness, IDLE state, zero speed and
restoration of previous settings and cached session data after both launches. The same test feeds the authenticated engine
into the remote transport in place of the public relay, then reads downloads, collected links
and a setting through JdApi. It checks that remote exit is blocked. The GTK login dialog was
smoke-tested with Java unavailable. A disposable test build also rendered Downloads,
LinkGrabber and Settings in a virtual display using a synthetic device backed by the same
development engine. The official installer, live remote account,
remote queue changes, long-running sessions, automatic updates, Flatpak and FlatImage still
require qualification. The development engine has incomplete plugin classes.
