# Package review and release checks

Baseline [0.6.1.1](https://github.com/jsunyermias/gJDownloader/tree/c2895ba).
Scope includes the Rust frontend, Java engine boundary, GNOME integration and distribution.
This review combines source inspection, the existing screenshots, native tests and a
virtual-display launch. A native launch cannot certify desktop portal behavior.

## Trust boundaries and recovery

**Flatpak** is the supported package. Inspect the installed permissions with
`flatpak info --show-permissions io.github.jsunyermias.gjdownloader`. Local overrides
can differ from the [manifest](../flatpak/io.github.jsunyermias.gjdownloader.yml).

- The download directory is writable. Use the folder picker to grant other locations.
  A saved name in `folders.json` records a mapping. The desktop still controls access.
  If a drive is disconnected or a grant disappears, pause affected jobs, reconnect the
  drive and select the original folder again. Check partial files before resuming.
- The package also shares networking and IPC, allows Wayland, X11 for Java windows,
  audio and graphics, and can write the named GNOME Shell extension directory and talk
  to the extension service. The optional extension runs in the host shell. Review
  clipboard monitoring before enabling it. Disabling the extension does not revoke
  the package permissions.
- Java ships with the Flatpak. JDownloader downloads separately from
  `https://installer.jdownloader.org/JDownloader.jar` and updates itself. A signed
  Flatpak release does not pin the downloaded engine. If first launch fails, check
  connectivity and the displayed error before retrying. Keep certificate checks on.
- Stop both processes before copying the profile. Under the default Flatpak user
  directory `~/.var/app/io.github.jsunyermias.gjdownloader/`, back up
  `config/gdownloader/` and `data/gdownloader/jdownloader/` together. Protect these
  copies as account data. Back up downloads separately. Restoring a profile may
  require choosing folders again. Avoid sharing raw profiles or request logs.

**FlatImage** is tracked in [#2](https://github.com/jsunyermias/gJDownloader/issues/2).
The upstream x86-64 alpha is a separate runtime with its own permissions and storage.
No host home grant should be needed for a download manager. Establish a dedicated
persistent profile and explicit download binding before advertising portable use.
Check persistence across executable replacement, rollback and renaming. Test host
file activation and D-Bus identity alongside Flatpak. Keep the two profiles separate.
Do not assume the Flatpak portal aliases or Shell extension installer work there.

## Priorities and evidence

| Priority | Observed behavior at baseline | Decision and verification |
| --- | --- | --- |
| High | First launch trusts a successful download and has no overall deadline. Engine discovery includes implicit development locations. | Use explicit sources. Test offline, redirect, HTML, truncation, slow network, retry and an official installer. Archive format checks do not prove publisher identity. |
| High | Folder recovery creates aliases and changes directory modes. A filesystem type alone cannot establish that the target is writable. | Test missing drives, nested grants in both orders, read-only media, revoked permission and a restart. Verify host permissions and file contents before and after each run. |
| High | The engine uses a deprecated local API. The process configuration requests localhost only. A shared network namespace is not an authentication boundary. | Verify actual binding and ownership in packaged sessions. Check a second launch and shutdown with a busy port. Keep private values out of logs. Evaluate an authenticated replacement against extension compatibility. |
| High | Preferences and portal records follow different save paths. | Interrupt saving and simulate full storage on a disposable profile. The previous valid JSON must survive a failed replacement. Check simultaneous UI and background edits. |
| Medium | The GNOME extension updates multiple files and compiles schemas in place. | Test a failed schema compilation and recovery on next launch. Check disabled, newer and separately installed versions on GNOME 48. |
| Medium | CI resolves dependencies online while Flatpak builds offline. | Compare the generated sources with Cargo.lock on every dependency change. Build and install both supported Flatpak architectures before publishing. Exercise an update from the previous signed version. |

## Interaction and visual design

The [downloads screenshot](downloads-light.png) shows package hierarchy through
indentation and progress through both fill and percentages. Preserve those redundant
cues. The pause glyph actually controls slow mode. The error triangle, disabled rows
and compact icon groups merit keyboard, contrast and screen-reader testing.

1. At narrow width and 200% text scaling, open both lists, search, properties and the
   folder chooser. Check long translated labels, right-to-left layout and long paths.
2. With keyboard and Orca, identify start, stop, slow mode, search and folder controls.
   Verify focus when start changes to stop and when a dialog closes.
3. Compare light, dark and high-contrast themes. Confirm a failed item has a readable
   reason and that progress, disabled state and selection are distinguishable without hue.
4. Disconnect the engine while changing an option. Verify the UI reconciles failed
   actions with the next poll and exposes a useful recovery action.

## Maintenance and growth

At baseline, `src/gui/downloads_panel.rs` spans 3,150 lines and mixes formatting,
state derivation, engine queries and GTK wiring. Start by moving pure row-state and
progress calculations behind table-driven tests. Next isolate API-to-row conversion
with fixtures for missing fields and unknown enum values. Keep widget ownership and
main-loop updates in GTK. Avoid a simultaneous rewrite of the panel and transport.

The main recurring costs are independent Java updates, GNOME Shell compatibility,
translations and a second runtime. Share desktop metadata, MIME definitions, icons
and test cases. Keep permissions, signing and update handling specific to each format.
Measure cold launch, idle polling, memory and refresh latency with 100 and 10,000
links on the same machine before adding caches. Record versions and results with each
release. Never attach real account data to fixtures.
