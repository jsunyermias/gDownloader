# Changelog

All notable changes to gJDownloader are documented in this file.

## [Unreleased]

## [0.12.2] - 2027-01-01

### Fixed
- After switching remote devices, old notification buttons and pending clipboard actions can no
  longer change downloads on the newly selected JDownloader.
- Switching devices dismisses old dialogs and keeps queued answers and silenced notices on the
  device they belong to.
- When a captcha cannot be shown, the skipped download notification now appears even if the
  challenge was listed but never displayed. A previous attempt no longer hides the warning on retry.
- File conflict dialogs recognize Windows drive and network paths on remote devices. They no longer
  use a local file's size or suggest a rename based on this computer's files.
- Release builds reuse an existing release for the same tag. The Flatpak repository waits for all
  four files and verifies both Flatpak downloads before deployment.

## [0.12.1] - 2027-01-01

### Fixed
- When a site asks for a captcha that JDownloader can't offer without its own window, such as the Cloudflare
  Turnstile of Rapidgator, a notification says that the download was skipped by it. Until now nothing was
  shown. These captchas still can't be solved in gJDownloader. The notification can be turned off in
  *Settings → Notifications*.

## [0.12.0] - 2026-12-31

### Added
- *Settings → Operation Mode and MyJDownloader* is a new page to change the mode at any time: Local Connection,
  MyJDownloader, MyJDownloader Remote or the Deprecated API. You no longer have to log out of
  MyJDownloader to change it, and the account of this computer is kept.

### Changed
- The account of MyJDownloader, the remote device, *MyJDownloader in Firefox* and the link to
  my.jdownloader.org are in that page, instead of in *General* and *Account Manager*.

### Fixed
- The website of the repository links to the installation again.

## [0.11.0] - 2026-12-31

### Added
- *Window Scale* in *Settings → General → JDownloader* is a slider for how big JDownloader's own window is
  drawn, from 100% to 400%. Until you move it, it follows the scale of your desktop. It isn't shown in
  remote mode.

### Changed
- The README is rewritten, with more about how gJDownloader works, and all its screenshots are new.

### Fixed
- Package rules can only be edited once JDownloader has sent them. A failed read no longer shows an empty
  list that would replace them.
- After switching devices, rules, scripts, plans and watched folders can't be edited until the new device
  sends its own.
- Switching devices waits for the latest changes, and stays with the current device if they aren't saved
  in time. It also works when the MyJDownloader session has expired.
- The spinner shown during remote changes always goes away, even if the settings can't be read.
- Image captchas still appear while you set up *MyJDownloader in Firefox*.
- *Browse in Files* is back after creating a DLC file in remote mode.
- Closing a package in the GNOME Shell extension during a remote change no longer fills the log with warnings.
- *MyJDownloader in Firefox* is translated into every language.

## [0.10.0] - 2026-12-31

### Added
- Switch between online JDownloaders on the same MyJDownloader account from *Switch to* in the
  main menu or *Settings → General → Device*. The GNOME Shell extension follows the selected device.
- The app and GNOME Shell extension show a spinner while the remote device confirms changes and
  refreshes its lists.
- Open MyJDownloader from Settings or the main menu in your default browser.
- The dedicated captcha browser keeps a separate Firefox profile for each remote account. To sign
  in to the extension manually, open *Settings → Account Manager → MyJDownloader in Firefox*.
- In GNOME Shell, use *Clean Up* for the entire Downloads or Links list. The icon above the links
  in a package can start collected downloads or open a local download folder.

### Changed
- Remote mode hides local file and folder actions, router discovery and local engine maintenance.
  Type download and extraction paths as they appear on the remote device.
- Independent remote reads run in parallel.

### Fixed
- Settings reload after sign-in and when switching devices.
- Captchas use the active remote account even when the device cannot report its email address.
  Switching devices closes the previous challenge and prevents queued answers from reaching another device.

## [0.9.0] - 2026-12-31

### Added
- **MyJDownloader Remote** is a fourth connection option. Sign in and choose a running JDownloader on
  another computer. Commands go through the encrypted MyJDownloader relay, so Direct Connection can
  stay disabled. You don't need a local JDownloader installation. Quitting leaves remote downloads running.
- Solve reCAPTCHA and hCaptcha in a dedicated Firefox window without a separate browser login.
  The window opens automatically or from the captcha notification when gJDownloader is in the background.
  It closes once you solve the captcha. Closing it early leaves the captcha for later.
- gJDownloader installs this copy of Firefox with the MyJDownloader and uBlock Origin extensions on
  first launch (about 90 MB) and checks for updates daily. It uses gJDownloader's colors and a custom
  start page. Your usual browser and its profile stay separate.

### Fixed
- If JDownloader fails to start, Change Connection opens the chooser in the same window.
- Local Connection keeps its private Java trust store even when custom JVM options specify another one.
- Image captchas retry after a failed download or decoding error and keep their original controls.
- Clipboard notifications and logs omit URL credentials, query parameters and fragments.
- Clipboard capture recognizes magnet links and mixed-case schemes and preserves commas within URLs.
- A changed or replaced local file gets a fresh checksum check, even when its size stays the same.
- Editing tags after a temporary read failure preserves existing tags.
- Add Links keeps the form open after a failed submission so you can retry.
- Loading the Add Links defaults no longer overwrites edits made while waiting.

## [0.8.1] - 2026-12-31

### Fixed
- With the local connection, JDownloader is found if another program takes its port while it starts.
- The local connection works with a temporary folder that has spaces or colons in its name.
- If JDownloader can't start, another connection can be chosen there, instead of only trying again.

## [0.8.0] - 2026-12-31

### Added
- A local connection, without an account of MyJDownloader and without the deprecated API. It's the recommended one for those who only use gJDownloader in the same computer. The captchas that can only be answered in the site of MyJDownloader still need an account.
- The menu of the packages sorts their links in JDownloader by name, hoster, size, progress or when they were added. Those with the same value go by hoster and then by name. Choosing the same again reverses them.

### Changed
- The connection is changed from Account Manager also when it's the deprecated API, and it asks which one to use.
- Going through the lists with the keyboard doesn't start selecting. Delete and Alt with the arrows act on the row with the focus if there's nothing selected.
- The warning before turning the computer off tells what it's going to do, and lasts as long as chosen.
- JD Shutdown tells what the computer can't do. Logging out and forcing it aren't there, as JDownloader doesn't do them in Linux.

### Fixed
- Asking before deleting a package with a long name, and closing the choice of the priority, no longer make GTK complain in the terminal.
- The computer is turned off, suspended or hibernated when the downloads finish, also in the Flatpak and in GNOME.

## [0.7.0] - 2026-12-30

### Added
- An explanation for those who have never used a download manager, from the welcome and from the note about advanced settings.
- The panel of the extension with the files of a package has the menu to clean up: those finished, failed, disabled, offline or all. It asks before removing the whole package, and whether what was downloaded goes to the trash.
- Appearance has palettes, light and dark: gJDownloader, with the green and the yellow of the icon, Sepia, Nord, Solarized and Catppuccin. Any of them can look like paper, with less blue light.
- It can talk to JDownloader through the direct and encrypted connection of MyJDownloader, with a free
  account. It's the recommended one: the API used until now is deprecated and may be removed.
- The first time, and once after updating, it asks how to connect. The deprecated API can still be
  chosen, after a warning. It can be changed in the account manager of Settings.
- The menu of the dot of JDownloader has the icon of the connection in use.
- The icon of the extension in the top bar can be in colour, from its settings.
- The buttons that only have an icon tell their name to screen readers.

### Changed
- Another icon: the green globe with the yellow arrow.
- The extension asks the program instead of JDownloader. Update both, and log in to the desktop again.
- The properties beside the list are more compact: the name is changed in the title, and the priority goes with the buttons, which only have icons.
- Links and packages can also be enabled and disabled in the properties of the Link Collector.
- The context menu also has the comment, the tags, the download password, the chunks and the hash. In the Link Collector, it also has how the archives will be extracted.
- The bar of a package shows which of its files are missing or failed, in the list and in the properties. Their names are in the tooltip of the count and of the bar.
- The properties in Downloads have the button to check the availability.
- The priority is chosen from a column of icons, in both places of the properties. Below the list, the name goes at the start.
- The account manager, reconnection, the plugins, the advanced settings and the extensions tell what may not work from here, and encourage to use JDownloader for it.
- The first download of JDownloader has time and size limits, and is checked before using it.
- JDownloader is only looked for in the folder of the program's data, or where `JDOWNLOADER_JAR` tells.
- The log doesn't have links, paths of files or values of settings.

### Fixed
- The extension doesn't read what is copied while the clipboard isn't monitored.
- What couldn't be removed stays in the list, and a message tells when JDownloader hasn't made a change.
- The limits of the downloads are the actual ones even if JDownloader takes long to start.
- Two quick changes of the same setting are made in order.
- The clipboard isn't added again after JDownloader has taken long to answer.
- The properties don't flicker when another package or link is chosen with the keyboard.
- Open JDownloader works from Settings too, and in the Flatpak its window has the scale of the desktop.
- The options of Java that the user adds to `JDownloader2.vmoptions` are kept and used.
- An update of the extension that is interrupted is finished the next time.
- In the Flatpak, starting when logging in is only shown as on if the desktop allows it.
- The account of MyJDownloader isn't kept if the login is cancelled, and nothing of it is left when logging out.
- Leaving the program with a dialog open closes it, and not only the dialog.
- The settings aren't lost if the program is interrupted while saving them, and only the user can read them.
- The settings that can't be read aren't written over, and a copy is left of those that are spoiled.
- In the Flatpak, a file or a broken link isn't taken as a folder to save in.

## [0.6.1.1] - 2026-12-30

### Changed
- Another motto: JDownloader at heart, GNOME by design.
- The splash images of gDownloader and JDownloader, which weren't used, aren't in it any more.

## [0.6.1] - 2026-12-30

### Added
- The Flatpak installs the extension for GNOME Shell and enables it, with permission only for its folder.
- The extension is updated along with the program, once it's installed.

### Changed
- The developer that the software applications show is that of this fork: its contributors.
- About gJDownloader tells that the changes of this fork are made with AI, and with which.

## [0.6.0] - 2026-12-30

### Added
- Catalan, also in the extension. The applications menu, the software centre and the types of the link
  containers are in all the languages.
- The first time, it tells how it works, where to save and what works in the desktop, before
  downloading JDownloader.
- It's published as a Flatpak, updated from its own repository, which only sees Downloads and the
  folders that are chosen. The extension is published apart, for Extstream or to install it by hand.
- The extension can have panels up to twice as wide, with a preview in its settings, and show up to 13
  downloads without scrolling. The wider they are, the more buttons have their names.

### Changed
- There are no `.deb` packages.
- Below the list, the properties have the name, which can be changed there, the size, the priority and
  the buttons in their bar, and the window is taller.
- JDownloader no longer comes with the program: it's downloaded from its website the first time.
- The links of a package unfold from under it, moving down what's below, and fold back.
- The total speed is next to the dot of the bottom corner while something is being downloaded.
- The properties panel can go below the list, in columns, instead of beside it: it's in the General
  settings.
- Where a package or a link is saved can be changed in its properties and in the context menu
  (Save To…), asking whether to move what's already downloaded. If it isn't moved it stays in its
  own package, and only the rest goes to the new folder. Moving turns on JDownloader's setting to
  move the files, if it was off.
- The context menu of a link has its format, and adding another, when it has several. It's told that
  the added one is a new link in the same package.
- A double click on a package expands or collapses it, rather than selecting it.
- There's never more than one JDownloader running: it's closed when the session ends, one that was
  left running is closed before starting another, and it's also found after it updates itself. Its
  .jar is no longer replaced by the one that comes with the program.
- JDownloader is never interrupted while it installs an update: closing the program waits for it, and
  the desktop warns if the session is going to be closed meanwhile.
- Checking for updates of JDownloader tells what it found, and offers to install them.
  gJDownloader stays open meanwhile, and can be used again as soon as JDownloader is back, also
  when it restarts by itself.
- What JDownloader calls a pause is now the slow mode everywhere, as it goes on downloading.
- The extensions of JDownloader that are enabled have their own section in the settings, below
  the Extension Manager: how archives are extracted (with their passwords, that were in General),
  the scripts, the watched folders, the plans of the scheduler, and what to do once the downloads
  finish.
- The notification that tells that gJDownloader keeps running in the background has its setting.
- The priorities have their icons in the details too.
- The main menu has an option to close gJDownloader, also when it's kept in the background.
- JD Shutdown can be removed from the Extension Manager, like the other extensions.
- The GNOME Shell extension has a button to confirm the links automatically, next to that of the
  clipboard.
- The files of a package in the GNOME Shell extension are easier to read, with all their figures
  in sight, a thin bar and a summary of the package.
- The settings have two new sections: Plugins, with those of each hoster and of the services that
  solve captchas, and Advanced Settings, where any other of JDownloader can be searched and
  changed. Each one can go back to its default value.
- In the narrowest windows, the search has a line for itself.
- The settings have a section for the reconnection, with UPnP (it finds the router) or a script for
  the router, and another for the rules of the link filter, which leaves out links that aren't
  wanted.
- The rules of the Package Manager can depend on whether the links are online.
- The hash of a file can be set before its link goes to the downloads.
- The link of a format that has been added stands out for five seconds.
- All the keyboard shortcuts are in the same page.
- Several packages can be merged into one, and one split by where its links come from. The downloads
  can stop after a given link or package, which has a mark.
- The accounts can be turned off, and their user name and password changed. The Account Manager
  also has the logins of the sites that ask for them in the browser, and of FTP servers.
- The menu of the packages and links is shorter, with what's used less in a submenu.
- How many rows are selected is told next to the dot of JDownloader, which no longer grows.
- Ctrl+Space expands or collapses the selected packages.
- The buttons of the GNOME Shell extension tell what they do when they are pointed at, and the
  names that don't fit are shown whole.
- How archives are extracted is only offered when the extension that does it is enabled, and the
  formats of videos and music when JDownloader has ffmpeg. What was set is kept.
- Smoother animations: the search appears in its place instead of unrolling, and so do the links
  of a package that is expanded, the circles to select, the progress and the change of view.
- Updating the GNOME Shell extension no longer mixes up its texts until the next session.
- The Link Collector is now a list of cards like that of the downloads, with the same
  tools: search, filters, sorting, clean up, circles to select, dragging, and details
  that can be edited, also to set their passwords. After the name of each package there's
  how many of its links are online, and how many it has. Each package has a button to
  download it, and the one to start them all is in the header bar.
- Each hoster has a frame, with how many links of the package come from it if there are
  several.
- The emblem on the icons of packages and links now tells the priority, if it isn't the
  default one.
- There's a single window to add links, whatever they come from: they can be written,
  or taken from containers (DLC, CCF, RSDF, Metalink...) and text files, which can also
  be dropped on it. The links can get tags there too. The buttons of the Link Collector
  have no menus any more: what they had is in that window and in the menu of the list.
- Packages also have tags and a download password, those of their links. Changing them
  there changes them in all the links.
- The availability of the packages and links of the Link Collector can be checked again
  from their details. Those of a package tell how many of its links are in each state.
- The details in the Link Collector have buttons to see the addresses of the links of a
  package, to open that of a link in the browser, and one to download each link.
- The details of packages and links are in a panel at the side of the list, which opens
  with a click on them, instead of in the list. There, each thing is edited on its own.
- The menu of the packages and links only has what applies to those that are selected: to
  see their properties, show them in the file manager, copy their links, download them
  right away, enable or disable them, set their priority, check them again... It also
  opens with the menu key.
- That menu has icons, and can also open a downloaded file, change the name of a package or link, move
  what's selected to a new package and reset downloads. It shows the keyboard shortcuts,
  with new ones for the properties (Alt+Enter), to copy the links (Ctrl+C) and to rename
  (F2).
- The options of each view have their own menu again, next to its buttons, and the main
  one is always the same. In the downloads, it also opens a window to limit the speed,
  also while they are paused, and another one for the simultaneous downloads, as well as
  in the settings.
- The panel with the details grows with the window.
- The language of the audio formats is no longer repeated in their names.
- The notices of JDownloader, such as those of a captcha it can't solve, no longer come
  back once closed, nor after choosing not to see them again. Their links can be opened.
- How archives are extracted can be seen and changed from their links too, and in the
  Link Collector, before downloading them.
- The window can be much narrower: the details go over the list then, and the view is
  chosen in a box of the header bar that grows to have both.
- The Link Collector is now called Links in the window and in the settings.
- The dot that tells how JDownloader is opens a menu to restart it, or gJDownloader.
- JDownloader can be opened with its own window from the main menu.
- The main menu has the appearance: light, dark or as the system. And the language, which
  can be another than that of the system.
- The dates of the details take less space.
- The panel with the properties has buttons to move the package or link up and down in its
  list.
- Link containers (DLC, CCF, RSDF...) can be opened with it.
- Captchas with an image can be answered in a dialog, by writing their text or clicking on
  them. JDownloader only asks for them with an account of MyJDownloader, which can be set in
  the account manager.
- The passwords that are tried with every archive can be edited in the general settings.
- The computer isn't suspended by itself while there are downloads or extractions under way,
  which can be turned off in the general settings.
- It can start when logging in, from the general settings: without its window, which
  opening it again shows. `--hidden` does the same from a terminal.
- The general settings tell how JDownloader is, and have buttons to open and restart it.
- The silent mode of JDownloader is no longer in the settings: the notifications have their own.
- A DLC file can be created with the chosen links, from their menu or their properties.
- Closing the window can keep it running in the background: it's asked, and the answer can be
  remembered and reset in the general settings. Opening it again shows the window. Ctrl+Q exits.
- The main menu has what is about JDownloader in a section of its own.
- Notifications of many more things, each with its switch in the new Notifications section of
  the settings: downloads that start, stop, finish or fail, extractions, new and offline
  links, lack of disk space, questions of JDownloader, accounts with problems... They are shown
  by the system unless the window is in use, and have buttons to do what's needed without
  opening it: add the new links to the downloads, try again, show the files...
- It can be added to the applications menu from there, as GNOME needs it to show them.
- It has an icon of its own.
- Adding a format to a link tells whether it was added or the package already had it.
- There's an extension for GNOME Shell, in `extension/`, with an icon in the top bar, while the
  program is running, that opens a menu with the downloads: how they go, and buttons to start, pause and stop them and to open
  their folders. It also shows the links, to add more, also from DLC files,
  and to download them, and the files of each package. It grows and shrinks smoothly. With it, the program can also start hidden, and the clipboard
  is monitored while using other windows, which Wayland doesn't let the program do.
- GTK 4.18 and libadwaita 1.7 are enough.
- All the languages have all the texts.
- The hosters to filter by have their own page in the popover, which scrolls.
- What takes links to the downloads says so: "Add to Downloads", "Add to Downloads and Start"
  and, in the header bar, "Add to Downloads and Start All".
- The option that's on in a menu has a check after its text.
- The icons of what isn't checked and to open in the browser are clearer.
- The menu of the archives tells whether they are extracted automatically, also when it's
  because of the general setting.
- Rows can be dragged again after having clicked on one.
- The menu of the packages can clean them up, as is done with the whole list.
- In narrow windows the rows have two lines: the name has the whole width, and the rest goes
  below it.
- The context menu closes with a single click outside, also after opening a submenu, and no
  longer has the buttons to move packages, which can be dragged, nor the properties, which
  have their button in the header bar. That of the links doesn't open their folder, as
  there's nothing in it yet.
- What's selected is dragged together. Packages go between others, also when those show
  their links.
- Selecting something with Ctrl, Shift or the keyboard shows the circles to select.
- The tooltip of the button to pause tells the speed limit that it sets.
- The window is wider at first, for the details to fit next to the list.
- Only what is being downloaded and what fails have a color in the lists. The Link
  Collector tells the availability at the end of each row.
- The figures of each download are together at the end of its row, and shorter: the
  speed with the time left, how much there is of it and the percentage. The progress
  fills the whole row.
- The circles to select rows only show after pressing the new button to select, or with
  a double click on a row, which also selects it. Holding the click on a row opens its
  menu.
- There is a single menu, with the tools that were in the other one, and links can also
  be added from the downloads. The line at the bottom has fewer figures.
- The icons of the hosters are always those of JDownloader, which are no longer
  downloaded from their sites.
- The details of videos and songs tell the format they are downloaded in. In the Link
  Collector it can be changed there, or another one added.
- The button to pause the downloads is blue while they are paused.
- The details of a download, be it a package or a link, have a button to show it in the
  file manager. Their maximum of chunks can be changed there,
  for each link or for a whole package.
- Paused downloads are as blue as the active ones.
- There are no figures under the lists any more, for these to have more room. There's
  only a dot in the corner of the window that tells how JDownloader is, and how many
  rows are selected while selecting.
- This fork of gDownloader is now called gJDownloader, and so is its executable.
  It still uses the same folders, with the settings and JDownloader.
- Settings: every page is made of lists of preferences. Accounts, package rules
  and scripts are lists too: click one to edit it (or to see its details), and
  the rest is in the menu at its end. Scripts are enabled from their own page.
- Dialogs open inside the window, with their buttons in the header bar. The ones
  to delete no longer do it when pressing Enter by accident.
- Each link can be expanded in the list to see and edit its name, source,
  comment and priority, one per package at a time. This replaces the properties
  panel. In the Link Collector, so can the name, folder, priority and comment
  of packages. Links also have the hash that their file
  should have (CRC32, MD5 or SHA), which is checked once it's downloaded, tags,
  and the password to download it.
- The main menu has the options of the current view, and a window with the
  keyboard shortcuts (Ctrl+?). All menus are native ones.
- Instead of a splash screen, the window itself shows how the start goes. If
  JDownloader can't start, it tells why, and lets you try again.
- Opening gDownloader again shows its window, instead of a second one.
- The interface now follows the GNOME design guidelines. The menu bar, tool
  bar, tabs and status bar are replaced by a single header bar with a view
  switcher, a tools menu (clipboard monitoring, premium accounts, silent
  mode, reconnect) and a main menu. The window is at least 940 pixels
  wide, for everything to fit.
- Downloads list: a progress bar now fills each row's background, in blue while
  downloading, yellow when paused or stopped, green when finished and red on
  errors. Each package is a card of its own, together with its links when
  expanded.
- Downloads list: only the name, the size (downloaded / total), the status with
  the progress, or the speed and how many links of the package are running while
  downloading, and the time left are shown,
  without column titles or a menu to choose columns. The status icon is now an
  emblem on the row's icon.
- Downloads list: a search button in the header bar (or Ctrl+F). It highlights
  the names that match, and the arrows go from one to the next. Their rows have a border of the same color.
- Downloads list: a menu with filters by status, availability and hoster, at the
  end of the heading, and another one to sort the list by name, size, progress or
  date, without changing the order they are downloaded in. Before them,
  another one to clean up the list: the links that are finished, failed, disabled
  or offline, or all of them.
- Downloads list: a heading above it has a circle to select or unselect them all. Those of the packages are now
  before their cards, instead of inside.
- Downloads list: the size column is as narrow as its values allow, and the
  name is always 1.6 times as wide as the status.
- Downloads list: expanding a package also shows its details (hosters,
  availability...) before its links and its dates and duration after them, and
  lets you enable, disable or delete it and edit its name, folder, comment,
  priority, extraction password and automatic extraction, or extract it right
  away. After the name is how many of its files are finished, not counting
  mirrors.
- Downloads: clicking a row no longer selects it. It expands or collapses a
  package or link. The circles select, and
  so does clicking with Ctrl or Shift. The context menu acts on the row it's
  opened on, unless it's one of those selected.
- Downloads: a circle before the icon of each package and link selects several
  of them without the keyboard.
- Header bar: the button to add links only shows in the Link Collector, and
  start, stop and pause only in Downloads.
- Downloads: drag a package, or a link within its package, to change its order.
- Downloads: nothing is left selected after deleting.
- Downloads: percentages have no decimals.
- The button that expands a package is now at the right end of its row.
- Link Collector: column titles line up with the data below them.
- The speed limit moved to Settings > General, next to the other download
  limits, which are no longer repeated in the Downloads view.
- Icons are now symbolic, in the Adwaita style, and follow the light, dark
  and accent colours. Those missing from the Adwaita icon theme come from
  the GNOME Icon Development Kit (CC0).
- Settings opens as a dialog with a sidebar instead of a tab.
- Confirmation, donation and About dialogs use the standard GNOME ones.
- Keyboard shortcuts: Ctrl+L adds links, Ctrl+comma opens Settings, Ctrl+Q
  quits, and Alt+Home/Up/Down/End move the selected packages.

- Spanish: hosters are now called «Proveedor» instead of «Servidor».

### Removed
- The icon in the system tray: opening the program again shows its window, and the extension of GNOME
  Shell has one in the top bar.
- Controls that had no effect: the search fields, the filter and "Clear
  list" of the Downloads bottom bar, the sample filter sidebar of the Link
  Collector, and permanently disabled menu entries.

### Fixed
- Going back from a submenu with the keyboard closed the whole menu.
- With a fractional scale, the circles to select had lighter dots at their sides.
- Moving through the list with the keyboard left the last circle filled for a moment, and the
  switch of the properties faded as if it had been pressed.
- The lists no longer flicker and scroll back to the same place by themselves.
- The details of an expanded package no longer disappear when filtering its links or
  deleting the first one.
- Clicks on the details of an expanded package were sometimes lost while
  downloading.
- An expanded package could stop updating its progress and speed while its
  files kept downloading.
- Expanded packages no longer collapse by themselves when a download starts,
  stops or finishes.
- Adding, removing or moving a package or link no longer rebuilds the whole
  list, which made it jump to the top and lose the selection.
- «Downloads complete» is no longer shown when stopping the downloads, and only
  counts the files finished since the last time.
- The keyboard keeps working on the list after deleting from it.
- The properties panel no longer keeps showing a link after it is removed.
- Translations that showed the same sentence twice in 17 languages, and
  several wrong Spanish ones.
- The app no longer crashes when opening Settings from the menu, when
  toggling it closed, or when reopening it after closing its tab.
- The Download and Link Collector tabs can no longer be closed, which left
  no way to get them back short of restarting.
- Startup no longer hangs on the splash screen if JDownloader's log is read
  in the middle of an update message.
- The window no longer freezes for a few seconds while the tray icon blinks
  for newly captured links.
- A `config.json` that isn't a JSON object no longer crashes the app.

## [0.5.0] - 2026-11-14

### Added
- The plugins, the advanced settings and the extension manager tell that some options may have no
  effect, as JDownloader is used without its window.
- The extension has settings: its panels can be in the top bar, in the quick settings or hidden, for
  those who only want what is copied to be captured, and always light or dark. The top bar can also
  show the download speed beside the icon.
- A double click on a package expands or collapses it, instead of selecting it.
- The menu of the collected links can change their format, or add another one, if they have several.
- While the properties are in sight, moving through the lists with the keyboard shows those of each
  package or link.
- About gJDownloader tells what the GNOME Shell extension is for and installs it, and that the program
  began as a fork of gDownloader but has changed a lot since then.
- JDownloader.jar is now downloaded automatically on first launch when no
  copy is found, with progress shown on the splash screen.

## [0.4.0] - 2026-09-25

### Added
- Link Collector bottom bar: a category search field (File Name/Path,
  Hoster, Package Name, Comment, Comment (Package)), matching the
  Downloads panel's own search box.
- Quick Settings menus (Link Collector and Downloads panel) now show an
  icon next to each toggle, matching JDownloader's own quick-settings
  actions.

### Changed
- Link Collector bottom bar: "Clear" moved next to "Add Links", and
  "Download All"/"Download Selected" reworked into a single split button
  whose arrow opens per-scope submenus, matching JDownloader's own layout.
- README: personal APT repository moved from apt.serviam.cc to
  ppa.serviam.cc.

## [0.3.0] - 2026-09-14

### Added
- Main menu bar's Settings menu: "Max. chunks per download"/"Max.
  simultaneous downloads"/"Max. sim. Downloads per Hoster"/"Speed limit"
  are now working editors (previously inert placeholders), matching
  JDownloader's own main toolbar Settings menu — the same editors already
  used in the Downloads list's Quick Settings menu, sharing the same
  cached state so a change in either place shows up in both. "My.
  JDownloader" stays disabled — it's JDownloader's cloud pairing/remote
  access feature (my.jdownloader.org), unrelated to the local RemoteAPI
  gDownloader talks to, and out of scope here.
- A new "Add Links" dialog, matching JDownloader's own "Analyse and Add
  Links" window — opened from the File menu's "Analyse Text with Links"
  entry and the Link Collector's "+" button / right-click "Add New Links"
  entry. Lets you paste links/URLs/text, set a download destination (with a
  folder browser), package name, comment, extraction password, download
  password, priority, and Auto Extract, with a "Start Deep Link Analyse"
  option via a small arrow menu next to Continue. Pre-fills from
  JDownloader's own LinkgrabberSettings (last-used or default download
  folder, Auto Extract default, clipboard auto-fill on open) and
  auto-toggles "Information overwrites packagizer rules" when a custom
  field is set, mirroring JDownloader's own dialog behavior.
- Link Collector bottom bar: every button is now wired up, matching
  JDownloader's own (Clear, Delete disabled/offline/incomplete-archives,
  Confirm's Start/Add all/selected, and a Quick Settings menu for Add at
  top/Auto confirm/Auto start/Link filter plus Properties/Overview/Sidebar
  panel visibility toggles) — previously these were inert placeholders.
  "Add" also gained "Paste Links"/"Paste Links (Deep Analyse)", which submit
  the clipboard directly without opening the Add Links dialog, and the same
  "Add Links"/"Clear Downloadlist" buttons and menus (with JDownloader's own
  icons throughout) are now also in the Downloads list's bottom bar. Ctrl+L
  opens Add Links from anywhere, and Ctrl+V/Ctrl+Shift+V trigger Paste
  Links/Paste Links (Deep Analyse) while a links or downloads table has
  focus — the same shortcuts JDownloader uses, now also shown next to their
  menu entries (File menu, Link Collector right-click, both "Add" popovers)
  the way GTK shows native menu shortcuts. A few JDownloader actions
  ("Clear filtered links", "Add filtered stuff", "Add Container") stay
  disabled as they have no RemoteAPI equivalent reachable from a remote
  client, or aren't implemented yet.
- Downloads list bottom bar: the "Filter" field is now a category combobox
  (File Name/File Path/Hoster/Package Name/Comment/Comment(Package)/Status,
  each with JDownloader's own icon) linked to a text field whose
  placeholder changes with the selected category, and the "All Downloads"
  quick filter dropdown now shows JDownloader's own labels and icons for
  each view (Running/Failed/File exists/Offline/Skipped/Successful/
  Pending), matching `DownloadsTableSearchField`/`View`. Its Quick Settings
  menu now has working spinners for Max. chunks per download/Max.
  simultaneous downloads/Max. sim. downloads per hoster/Speed limit
  (matching JDownloader's own editors) plus Properties/Overview panel
  visibility toggles, in place of the previous inert placeholder rows.
- All bottom-bar arrow menu buttons (Add/Delete/Confirm/Quick Settings, in
  both the Link Collector and Downloads list) now point down, matching the
  usual GTK dropdown/combobox convention.
- Scripts page: JavaScript syntax highlighting in the script editor, and an
  "Example Scripts" menu offering JDownloader's own bundled example scripts
  (info file writer, play a sound, play a sound when inactive, reset a slow
  download) as a starting point.
- Settings sidebar: the Scripts tab now shows an enable/disable badge for
  the EventScripter extension itself, mirroring JDownloader's own settings
  tree.
- gDownloader now answers JDownloader's own dialogs (e.g. an EventScripter
  script asking to run an external program) with a native GTK Allow/Deny
  window instead of silently hanging — JDownloader runs headless, so it
  can't show these itself, but exposes them through its RemoteAPI for a
  client to answer on its behalf.
- JDownloader's "file already exists" dialog (for a plain download conflict
  or an archive-extraction conflict) now shows properly, with Skip/
  Overwrite/Rename choices, the relevant file/package/archive details, and
  a countdown, matching JDownloader's own dialog — previously it fell back
  to a generic Allow/Deny prompt that always silently skipped the file
  regardless of the choice made.
- Downloads list: right-click "Archive(s)" menu for extraction actions
  (Extract Now, Abort extraction, Auto Extract Enabled, Set Extraction
  Path, Set Archive Password, Validate Archive(s), Cleanup after
  Extraction), matching JDownloader's own context menu.
- Progress column now tracks archive-extraction progress (resetting to 0%
  and climbing as the archive decompresses) instead of staying frozen at
  100% from the finished download.

### Changed
- Scripts page: the "Run synchronously" and "Interval (ms)" fields are now
  only shown when the selected event trigger actually supports them
  (matching JDownloader), instead of being grayed out.
- Downloads list Size column shows a package's file count (e.g. "[3] 1.2
  GiB"), matching JDownloader.
- Downloads list Connection column no longer shows an icon for finished or
  disabled downloads, matching JDownloader (which leaves it blank there).
- Downloads list Speed column turns red while a global download speed
  limit is enabled, matching JDownloader.
- Toolbar Pause button (and its tray menu entry) now shows the same on/off
  checkbox indicator as the other toolbar toggles.

### Fixed
- Settings changed via the Downloads list's Quick Settings menu or
  Settings > General (Max. chunks/simultaneous downloads/per hoster, speed
  limit) could silently fail to survive an app restart: JDownloader running
  headless buffers its own config writes to disk and only flushes them when
  download or Link Collector activity happens to reschedule that flush,
  which a plain settings change never does. gDownloader now disables that
  buffering on startup, so every setting change is written to disk
  immediately, matching JDownloader's own desktop (non-headless) behavior.
- Those same settings could show a wrong, generic default value (e.g. "3"
  simultaneous downloads) right after startup instead of the real saved
  one, because they were read before JDownloader's RemoteAPI had actually
  finished starting up.
- A setting changed right before closing gDownloader (via the window's
  close button, which waits for JDownloader to shut down gracefully so it
  can flush its own delayed config writes) could still be lost: the change
  itself is saved on a detached background thread that isn't guaranteed to
  have even sent its request yet by the time JDownloader is asked to exit.
  Closing the window now waits (briefly) for every such pending write to
  actually complete first.
- "Max. chunks per download"/"Max. simultaneous downloads"/"Max. sim.
  Downloads per Hoster"/"Speed limit" are shown in three places (Settings >
  General, the Downloads list's own Quick Settings menu, and the main menu
  bar's Settings menu), each independently polling JDownloader — changing
  one saved correctly, but the others kept showing whatever value they'd
  loaded at startup, even after being reopened. All three now read and
  write a single shared, cached state and update live the moment any one
  of them changes it, even while another stays open on screen — free once
  loaded, since JDownloader never changes these on its own, so no repeated
  network polling either.
- Main menu bar's Settings menu: the new chunks/simultaneous/per-hoster/
  speed-limit rows didn't highlight on hover and had no padding around
  them, unlike every other row in the same menu; their per-hoster/speed
  checkboxes also rendered as a bare checkmark instead of a proper boxed
  checkbox, because GTK restyles checkboxes placed inside a menu bar's
  popover context differently than a plain popover (like the Downloads
  list's own Quick Settings menu, where they already looked right).
- Link Collector context menu: "Start Downloads" on a selected package did
  nothing (it silently skipped package rows instead of expanding them to
  their child links, so it only ever worked on individually selected
  files). "Start All Downloads" also did nothing when the download list was
  still empty, because it resumed the existing download queue instead of
  pushing the Link Collector's own links to it.
- An expanded package row in the Downloads/Link Grabber tree could still go
  visually stale in some cases (e.g. its only download finishing) even
  though it no longer collapsed on refresh — now always repaints.
- A headless JDownloader dialog that expired on its own (JDownloader
  abandons an unanswered dialog after a short delay while running
  headless) failed with an "Invalid ID" error instead of just being
  dismissed.
- Extension Manager: enable/disable now uses a proper checkbox column
  (locked and unchecked for extensions that aren't installed) followed by
  an Install/Remove button, matching JDownloader's own layout. Installing
  or removing an extension shows a modal indeterminate-progress dialog and
  restarts the local JDownloader process, as required for the change to
  take effect.
- Fixed a race condition where restarting the local JDownloader process
  (after installing/removing an extension, or on app close) could kill it
  before it finished flushing just-made changes (e.g. a newly added
  script) to disk, silently losing them.

## [0.2.0] - 2026-09-08

### Added
- Downloads and Link Grabber panels rebuilt on GTK4 `ColumnView`, with an
  expandable package/link tree, sortable/toggleable columns, and a
  properties panel for the current selection.
- Main toolbar fully wired to JDownloader: start/pause/stop downloads,
  move package top/up/down/bottom (acting on whichever tab is active),
  clipboard monitoring/auto-reconnect/premium/silent-mode toggles (with
  JDownloader-style on/off checkbox badges merged onto their icons),
  reconnect, and update-check — all reflecting live state via periodic
  status polling.
- Link Grabber: per-link variant selection (e.g. video resolution/format
  on YouTube and similar hosts), with background fetching of JDownloader's
  server-composited variant/status icons (opaque `kc.<hash>` keys with no
  static equivalent).
- Account manager UI and JDownloader favicon support for hoster icons.
- System tray icon and native/toast notifications (downloads complete,
  new links captured from the clipboard).
- Clipboard monitoring now mirrors JDownloader's own behavior: seeded from
  whatever's on the clipboard at startup (no spurious notification for
  pre-existing content), reset when monitoring is toggled off so
  re-enabling it re-evaluates the current clipboard, and notifies only
  once JDownloader confirms links were actually added (not silently
  dropped as duplicates).
- gDownloader-local settings store (`src/config.rs`) for preferences with
  no JDownloader config equivalent, such as per-package expand/collapse
  state.
- Full UI translation into 23 languages (Arabic, Czech, Danish, German,
  Greek, English, Spanish, Finnish, French, Hungarian, Indonesian, Italian,
  Japanese, Korean, Dutch, Norwegian, Polish, Portuguese, Russian, Swedish,
  Turkish, Ukrainian, Chinese), up from English/French only.
- Linux CI: automated build/test on every push and packaged `.deb` releases
  (amd64/arm64) attached to GitHub Releases on tag push.
- Published as a `.deb` package through a personal APT repository
  (`apt.serviam.cc`), updated automatically on every release.

### Fixed
- Link Grabber context menu's "Start Downloads" did nothing after the
  `ColumnView` migration (it was still unwrapping selection items as if
  the tree had no `TreeListRow` wrapper).
- Expanded packages in the Downloads and Link Grabber trees no longer
  collapse on every refresh — GTK's `TreeListModel` discards a row's
  expanded state whenever the underlying item is replaced, which happened
  on every tick a package's own fields changed (e.g. download progress,
  or a new link added to a linked package). Changed rows for an expanded
  package are now mutated in place instead of replaced.
- Download/package status icons no longer show as a broken/red icon while
  actively downloading (JDownloader hands out an opaque composited icon
  key for progress status, now fetched like variant icons).
- Link Grabber "Variant" column: dropdown arrow now uses JDownloader's
  actual combobox icon instead of a list-reorder icon, and variant
  thumbnail icons resolve correctly instead of failing to load.
- Delete/Suppr in the Downloads and Link Grabber lists no longer silently
  stops working a few seconds after the list is touched (the periodic
  refresh was tearing down the focused row without restoring keyboard
  focus).
- Deleting selected downloads/links now selects and focuses the row that
  slides into their place, instead of leaving nothing selected/focused.
- Download folder paths with accented characters (e.g. "Vidéos") were
  written to disk with `?` instead of the accented letter, because
  JDownloader's JVM was launched with an ASCII locale (`LANG=C`).
