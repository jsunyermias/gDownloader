use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::api::{deprecated, direct};
use super::connection::{self, Connection};

/// JVM marker used to identify internal JDownloader processes.
const JD_INTERNAL_FLAG: &str = "-Dgdownloader.internal=1";
const HEADLESS_FLAG: &str = "-Djava.awt.headless=true";
/// The variable that tells Java how many times bigger to draw.
const JAVA_SCALE: &str = "J2D_UISCALE";
/// How long it has to end by itself, after it's asked to or it starts another process to update.
const EXIT_TIME: Duration = Duration::from_secs(20);
/// The same once it's told to with a signal.
const TERM_TIME: Duration = Duration::from_secs(5);
/// How long it can go without doing anything while it installs an update, and how long that can take.
const INSTALL_PATIENCE: Duration = Duration::from_secs(60);
const INSTALL_TIME: Duration = Duration::from_secs(15 * 60);
/// What it still does once it's installed, such as writing down its version.
const INSTALL_END: Duration = Duration::from_secs(3);

/// Whether the JDownloader in `folder` has downloaded an update that isn't completely installed yet.
/// It deletes it afterwards.
pub fn has_update_to_install(folder: &Path) -> bool {
    let updates = folder.join("tmp/update");
    let has = |folder: &Path, is_one: fn(&Path) -> bool| {
        std::fs::read_dir(folder).is_ok_and(|files| files.flatten().any(|file| is_one(&file.path())))
    };
    has(&updates, |file| file.extension().is_some_and(|extension| extension == "awf"))
        // The one of its updater.
        || has(&updates.join("self/JDU"), |_| true)
}

/// Leaves on or off the deprecated API, as it was chosen.
fn set_up_api(cwd: &Path, connection: Connection) -> anyhow::Result<()> {
    let folder = cwd.join("cfg");
    std::fs::create_dir_all(&folder)?;
    let path = folder.join("org.jdownloader.api.RemoteAPIConfig.json");
    // It's written again if it was spoiled.
    let mut config = std::fs::read(&path)
        .ok()
        .and_then(|content| serde_json::from_slice::<serde_json::Value>(&content).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let is_deprecated = connection == Connection::DeprecatedApi;
    config["deprecatedapienabled"] = is_deprecated.into();
    config["deprecatedapiport"] = deprecated::PORT.into();
    config["deprecatedapilocalhostonly"] = true.into();
    config["headlessmyjdownloadermandatory"] = (!is_deprecated).into();
    gtk4::glib::file_set_contents_full(&path, &serde_json::to_vec(&config)?,
        gtk4::glib::FileSetContentsFlags::CONSISTENT, 0o600)?;
    Ok(())
}

/// Puts in the file of the options of Java, which JDownloader uses when it restarts itself, those to run
/// it from here, or takes them out. The others are of the user: they're left there, and returned if they
/// are to be given to Java. `None` opens JDownloader's own window.
fn set_up_options(cwd: &Path, headless: Option<Connection>) -> anyhow::Result<Vec<String>> {
    let path = cwd.join("JDownloader2.vmoptions");
    let old = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        text => text?,
    };
    let own = [JD_INTERNAL_FLAG, HEADLESS_FLAG];
    let others = old.lines().filter(|line| !own.contains(&line.trim()));
    let lines: Vec<&str> = others.clone().chain(own.into_iter().filter(|_| headless.is_some())).collect();
    let new = lines.iter().map(|line| format!("{line}\n")).collect::<String>();
    if new != old {
        gtk4::glib::file_set_contents(&path, new.as_bytes())?;
    }
    // The file may also have comments and what only its launcher understands, with which Java wouldn't start.
    const KNOWN: [&str; 11] = [
        "-X", "-D", "--add-opens=", "--add-exports=", "--add-reads=", "--add-modules=", "--enable-native-access=",
        "--illegal-access=", "-javaagent:", "-agentlib:", "-agentpath:",
    ];
    // With another value they would open a window from here, or not open it when it's what is asked.
    let is_ours = |line: &str| {
        let name = line.split('=').next();
        // Local startup supplies a private copy of the Java trust store with the localhost
        // certificate. Later -D arguments would replace its path or password.
        own.iter().any(|flag| flag.split('=').next() == name)
            || (headless == Some(Connection::Local)
                && matches!(name, Some("-Djavax.net.ssl.trustStore" | "-Djavax.net.ssl.trustStorePassword")))
    };
    let is_for_java = |line: &&str| KNOWN.iter().any(|option| line.starts_with(option)) && !is_ours(line);
    Ok(others.map(str::trim).filter(is_for_java).map(str::to_string).collect())
}

/// Opens the same JDownloader with its own window. It must not be running.
pub fn window_command() -> anyhow::Result<Command> {
    let jar = super::find_jar().ok_or_else(|| anyhow::anyhow!("there is no JDownloader.jar"))?;
    let cwd = jar.parent().ok_or_else(|| anyhow::anyhow!("JDownloader.jar has no parent directory"))?;
    direct::local::recover(cwd)?;
    set_up_api(cwd, connection::current())?;
    let options = set_up_options(cwd, None)?;
    let mut command = Command::new("java");
    command.current_dir(cwd).args(options).arg("-jar").arg(&jar).stdout(Stdio::null()).stderr(Stdio::null());
    if std::env::var_os(JAVA_SCALE).is_none() {
        if let Some(scale) = x11_scale() {
            command.env(JAVA_SCALE, scale.to_string());
        }
    }
    Ok(command)
}

/// How many times bigger the desktop wants the X11 windows, which Java doesn't look at.
fn x11_scale() -> Option<u32> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};
    // Not with `xrdb`, which isn't in the Flatpak.
    let (x11, screen) = x11rb::connect(None).ok()?;
    let root = x11.setup().roots.get(screen)?.root;
    let (name, kind) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
    let resources = x11.get_property(false, root, name, kind, 0, u32::MAX / 4).ok()?.reply().ok()?.value;
    scale_in(&String::from_utf8_lossy(&resources))
}

/// The scale in the X resources, if it isn't the normal one.
fn scale_in(resources: &str) -> Option<u32> {
    let dpi = resources.lines().find_map(|line| line.strip_prefix("Xft.dpi:"))?;
    let scale = (dpi.trim().parse::<f64>().ok()? / 96.0).round() as u32;
    (scale > 1).then_some(scale)
}

/// The JDownloaders that run in `folder`: those that this program started, even if they have
/// replaced themselves to update, or the others. They are told apart by where they run, as how they
/// were started changes.
fn running_in(folder: &Path, ours: bool) -> Vec<u32> {
    let Ok(folder) = folder.canonicalize() else { return Vec::new() };
    let Ok(processes) = std::fs::read_dir("/proc") else { return Vec::new() };
    let is_one = |process: &Path| {
        std::fs::read_link(process.join("cwd")).is_ok_and(|cwd| cwd == folder)
            && std::fs::read(process.join("cmdline")).is_ok_and(|command| {
                let command = String::from_utf8_lossy(&command);
                let mut args = command.split('\0');
                args.next().is_some_and(|program| program.rsplit('/').next() == Some("java"))
                    && args.any(|arg| arg == JD_INTERNAL_FLAG) == ours
            })
    };
    processes
        .flatten()
        .filter_map(|process| process.file_name().to_str()?.parse().ok())
        .filter(|id: &u32| is_one(&Path::new("/proc").join(id.to_string())))
        .collect()
}

/// Whether JDownloader listens on that port, and not another program.
pub(super) fn owns_port(folder: &Path, port: u16) -> bool {
    owned_ports(folder).contains(&port)
}

/// Those where JDownloader listens.
pub(super) fn owned_ports(folder: &Path) -> Vec<u16> {
    let tables = ["/proc/net/tcp", "/proc/net/tcp6"].map(|table| std::fs::read_to_string(table).unwrap_or_default());
    let listeners: Vec<(u16, String)> = tables
        .iter()
        .flat_map(|table| table.lines().filter_map(listener))
        .map(|(port, id)| (port, format!("socket:[{id}]")))
        .collect();
    let mut ports = Vec::new();
    for id in running_in(folder, true) {
        let Ok(files) = std::fs::read_dir(format!("/proc/{id}/fd")) else { continue };
        for file in files.flatten().filter_map(|file| std::fs::read_link(file.path()).ok()) {
            ports.extend(listeners.iter().filter(|(_, socket)| file == Path::new(socket)).map(|(port, _)| *port));
        }
    }
    ports
}

/// The port and the socket that a line of `/proc/net/tcp` is about, if it listens.
fn listener(line: &str) -> Option<(u16, &str)> {
    const LISTENING: &str = "0A";
    let fields: Vec<&str> = line.split_whitespace().collect();
    let (_, port) = fields.get(1)?.rsplit_once(':')?;
    let id = fields.get(9).copied().filter(|_| fields.get(3) == Some(&LISTENING))?;
    Some((u16::from_str_radix(port, 16).ok()?, id))
}

fn signal(name: &str, processes: &[u32]) {
    if !processes.is_empty() {
        let _ = Command::new("kill").arg(name).args(processes.iter().map(u32::to_string)).stderr(Stdio::null()).status();
    }
}

/// Controls the headless JDownloader process.
pub struct JdProcess {
    child: Option<Child>,
    /// What it logs in to with the local connection.
    local: Option<direct::local::Service>,
    started: Option<Instant>,
    /// Where it runs, once it has been started.
    folder: Option<PathBuf>,
    /// It can't be started anymore, as the program is closing.
    closed: bool,
}

impl JdProcess {
    pub fn new() -> Self {
        Self { child: None, local: None, started: None, folder: None, closed: false }
    }

    /// It isn't started, and it's `false`, if it needs the user to log in.
    pub fn start(&mut self, jar: &Path, connection: Connection) -> anyhow::Result<bool> {
        anyhow::ensure!(connection != Connection::Remote, "Remote devices do not use a local engine");
        if self.closed {
            anyhow::bail!("the program is closing");
        }
        if self.child.is_some() {
            anyhow::bail!("{}", tr!("JDownloader is already running"));
        }

        let cwd = jar
            .parent()
            .ok_or_else(|| anyhow::anyhow!("{}", tr!("JDownloader.jar has no parent directory")))?;
        let jar_name = jar
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("{}", tr!("JDownloader.jar has no file name")))?;

        // Two of them would spoil the data that they share.
        if !running_in(cwd, false).is_empty() {
            anyhow::bail!("{}", tr!("JDownloader is open in its own window. Close it to use gJDownloader."));
        }

        self.folder = Some(cwd.to_path_buf());
        self.end_leftovers(cwd)?;

        // If the local connection didn't end well, before anything else reads the settings.
        self.local.take();
        direct::local::recover(cwd)?;
        set_up_api(cwd, connection)?;
        direct::forget_if_asked(cwd)?;

        let signed_in = if connection == Connection::MyJDownloader { direct::saved(cwd) } else { Ok(()) };
        if let Err(e) = signed_in {
            // The account may be right: it isn't asked for again.
            if e.downcast_ref() == Some(&super::MyJdError::Offline) {
                anyhow::bail!("{}", tr!("Can't connect with MyJDownloader. Check the Internet connection."));
            }
            return Ok(false);
        }

        let options = set_up_options(cwd, Some(connection))?;

        let mut java = Command::new("java");
        // Without it, it only fails to turn the computer off.
        let folder = gtk4::glib::user_data_dir().join("gdownloader/bin");
        match std::env::current_exe().map_err(Into::into).and_then(|program| crate::power::set_up(&folder, &program)) {
            Ok(path) => {
                java.env("PATH", path);
            }
            Err(e) => log::warn!("JDownloader won't be able to turn the computer off: {e:#}"),
        }

        let local = (connection == Connection::Local)
            .then(|| direct::local::Service::start(cwd, &mut java))
            .transpose()?;
        let child = java
            .current_dir(cwd)
            .env("LANG", "C.UTF-8")
            .arg(JD_INTERNAL_FLAG)
            .arg(HEADLESS_FLAG)
            .args(options)
            .arg("-Dfile.encoding=UTF-8")
            .arg("-Dsun.jnu.encoding=UTF-8")
            .arg("-jar")
            .arg(jar_name)
            .arg("-n")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => {
                    anyhow::anyhow!("{}", tr!("Java is needed to run JDownloader, and it isn't installed."))
                }
                _ => e.into(),
            })?;

        self.local = local;
        self.child = Some(child);
        self.started = Some(Instant::now());
        Ok(true)
    }

    /// When it was last started, and which process has replaced that one, if any, or 0 if there's
    /// none anymore. `None` if it never was.
    pub fn run(&mut self) -> Option<(Instant, Option<u32>)> {
        let replaced_by =
            (!self.is_child_alive()).then(|| self.processes().first().copied().unwrap_or_default());
        self.started.map(|started| (started, replaced_by))
    }

    /// Whether it's running, maybe as another process: it starts a new one when it
    /// updates itself.
    pub fn is_alive(&mut self) -> bool {
        self.is_child_alive() || !self.processes().is_empty()
    }

    fn is_child_alive(&mut self) -> bool {
        self.child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    fn processes(&self) -> Vec<u32> {
        self.folder.as_deref().map(|folder| running_in(folder, true)).unwrap_or_default()
    }

    /// Ends those that a previous run of the program left, as when the session ended without
    /// closing it.
    fn end_leftovers(&mut self, folder: &Path) -> anyhow::Result<()> {
        let leftovers = running_in(folder, true);
        if leftovers.is_empty() {
            return Ok(());
        }
        log::warn!("JDownloader was still running: {leftovers:?}");
        self.stop(false)?;
        anyhow::ensure!(running_in(folder, true).is_empty(), "{}", tr!("JDownloader is already running"));
        Ok(())
    }

    /// Whether they have all ended in `time`, that starts again when one replaces another.
    fn wait_for_end(&mut self, time: Duration) -> bool {
        let (mut since, mut last) = (Instant::now(), self.processes());
        while self.is_alive() {
            if since.elapsed() > time {
                return false;
            }
            std::thread::sleep(Duration::from_millis(200));
            let now = self.processes();
            if now.iter().any(|id| !last.contains(id)) {
                since = Instant::now();
            }
            last = now;
        }
        true
    }

    /// Lets it finish the update that it may be installing, which would be left halfway, as long as
    /// it does something.
    fn wait_for_install(&mut self) {
        let Some(folder) = self.folder.clone() else { return };
        if !has_update_to_install(&folder) {
            return;
        }
        let watcher = super::LogWatcher::new(folder.join("logs"));
        let (start, mut active, mut size) = (Instant::now(), Instant::now(), watcher.size());
        while self.is_alive() && has_update_to_install(&folder) {
            if active.elapsed() > INSTALL_PATIENCE || start.elapsed() > INSTALL_TIME {
                log::warn!("JDownloader doesn't finish installing its update");
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
            let now = watcher.size();
            if std::mem::replace(&mut size, now) != now {
                active = Instant::now();
            }
        }
        self.wait_for_end(INSTALL_END);
    }

    /// Where it runs, once it has been started.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Like [`Self::stop`], but for good: it may be about to be started from another thread.
    pub fn close(&mut self, graceful: bool) -> anyhow::Result<()> {
        self.closed = true;
        self.stop(graceful)
    }

    /// Stops the process. `graceful` should be `true` whenever the caller
    /// already asked JDownloader to shut down via the RemoteAPI
    /// (`JdApi::system_exit`) — that call returns almost immediately, since
    /// it only *starts* an internal async thread that flushes pending
    /// config writes (delayed writes are on by default when headless,
    /// which is how we launch JDownloader) before calling `System.exit()`
    /// itself.
    ///
    /// Sending our own SIGTERM right away, as this used to do
    /// unconditionally, races that thread: the JVM's default SIGTERM
    /// handling runs JDownloader's own shutdown hook too, but a guard flag
    /// makes it a no-op since the internal async exit already claimed it —
    /// so the JVM can halt while that internal thread is still mid-flush,
    /// silently dropping whatever was just saved (e.g. a script just added
    /// in the Scripts page). So when `graceful` is true, wait for
    /// JDownloader to exit *on its own* first, and only escalate to
    /// SIGTERM/SIGKILL if it doesn't. Pass `false` when no such graceful
    /// request was made (e.g. JDownloader never came up in the first
    /// place), where waiting could only add dead time.
    ///
    /// It isn't over until all of its processes end, as it may be updating itself, and it's never
    /// interrupted while it installs an update.
    pub fn stop(&mut self, graceful: bool) -> anyhow::Result<()> {
        if !(graceful && self.wait_for_end(EXIT_TIME)) && self.is_alive() {
            self.wait_for_install();
            signal("-TERM", &self.processes());
            if !self.wait_for_end(TERM_TIME) {
                self.wait_for_install();
                signal("-KILL", &self.processes());
                if let Some(child) = &mut self.child {
                    let _ = child.kill();
                }
                self.wait_for_end(TERM_TIME);
            }
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
        self.local.take();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_mode_cannot_launch_a_local_engine() {
        let root = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        let mut process = JdProcess::new();
        assert!(process.start(&root.join("JDownloader.jar"), Connection::Remote).is_err());
        assert!(process.folder().is_none());
        assert!(!root.exists());
    }

    #[test]
    fn keeps_the_options_of_the_user() {
        let folder = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("JDownloader2.vmoptions");
        let read = || std::fs::read_to_string(&path).unwrap();
        let own = format!("{JD_INTERNAL_FLAG}\n{HEADLESS_FLAG}\n");
        assert!(set_up_options(&folder, Some(Connection::MyJDownloader)).unwrap().is_empty());
        assert_eq!(read(), own);
        let users = "# Memory\n-Xmx1g\n-Djava.awt.headless=false\n-Djava.awt.headless\n-Dgdownloader.internal=0\n\
                     -Dgdownloader.internal=0\n-include-options x\n--add-opens=java.base/java.lang=ALL-UNNAMED\n";
        let given = ["-Xmx1g", "--add-opens=java.base/java.lang=ALL-UNNAMED"];
        std::fs::write(&path, users).unwrap();
        for _ in 0..2 {
            assert_eq!(set_up_options(&folder, Some(Connection::MyJDownloader)).unwrap(), given);
            assert_eq!(read(), format!("{users}{own}"));
        }
        // As they were left by other versions.
        std::fs::write(&path, format!("{own}{users}")).unwrap();
        assert_eq!(set_up_options(&folder, Some(Connection::MyJDownloader)).unwrap(), given);
        assert_eq!(read(), format!("{users}{own}"));
        assert_eq!(set_up_options(&folder, None).unwrap(), given);
        assert_eq!(read(), users);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_local_launches_reserve_the_trust_store() -> anyhow::Result<()> {
        let folder = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        std::fs::create_dir(&folder)?;
        let path = folder.join("JDownloader2.vmoptions");
        let users = "-Xmx1g\n-Djavax.net.ssl.trustStore=/custom/store\n-Djavax.net.ssl.trustStorePassword=custom\n\
                     -Djavax.net.ssl.trustStore=second\n-Djavax.net.ssl.trustStorePassword\n-Djavax.net.ssl.trustStoreExtra=1\n";
        std::fs::write(&path, users)?;
        for _ in 0..2 {
            let args = set_up_options(&folder, Some(Connection::Local))?;
            assert_eq!(args, ["-Xmx1g", "-Djavax.net.ssl.trustStoreExtra=1"]);
            assert_eq!(std::fs::read_to_string(&path)?, format!("{users}{JD_INTERNAL_FLAG}\n{HEADLESS_FLAG}\n"));
        }
        for mode in [Some(Connection::MyJDownloader), Some(Connection::DeprecatedApi), None] {
            assert_eq!(set_up_options(&folder, mode)?, users.lines().collect::<Vec<_>>());
        }
        assert_eq!(std::fs::read_to_string(path)?, users);
        std::fs::remove_dir_all(folder)?;
        Ok(())
    }

    #[test]
    fn the_deprecated_api_is_only_on_if_chosen() {
        let root = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        std::fs::create_dir_all(root.join("cfg")).unwrap();
        let path = root.join("cfg/org.jdownloader.api.RemoteAPIConfig.json");
        std::fs::write(&path, br#"{"deprecatedapienabled":true,"other":42}"#).unwrap();
        let read = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap();
        let mut process = JdProcess::new();
        // Without an account.
        assert!(!process.start(&root.join("JDownloader.jar"), Connection::MyJDownloader).unwrap());
        assert!(!process.is_alive());
        let config = read();
        assert_eq!((&config["deprecatedapienabled"], &config["headlessmyjdownloadermandatory"]), (&false.into(), &true.into()));
        assert_eq!(config["other"], 42);
        set_up_api(&root, Connection::DeprecatedApi).unwrap();
        let config = read();
        assert_eq!((&config["deprecatedapienabled"], &config["headlessmyjdownloadermandatory"]), (&true.into(), &false.into()));
        assert_eq!(config["deprecatedapilocalhostonly"], true);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scale_of_the_x11_windows() {
        assert_eq!(scale_in("Xcursor.size:\t48\nXft.dpi:\t192\n"), Some(2));
        assert_eq!(scale_in("Xft.dpi:\t96\n"), None);
        assert_eq!(scale_in("Xcursor.size:\t24\n"), None);
    }

    /// One that looks like JDownloader, in `folder`.
    fn fake(folder: &Path, program: &str, flags: &[&str]) -> Child {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new("sh");
        command.arg0(program).current_dir(folder).args(["-c", "while :; do sleep 0.1; done", "x"]).args(flags);
        let child = command.spawn().unwrap();
        // Until it's no longer a copy of this one.
        std::thread::sleep(Duration::from_millis(300));
        child
    }

    #[test]
    fn finds_and_ends_those_in_its_folder() {
        let folder = std::env::temp_dir().join(format!("gjdownloader-process-{}", std::process::id()));
        let other = folder.join("other");
        std::fs::create_dir_all(&other).unwrap();
        // As it restarts after an update.
        let mut updated = fake(&folder, "/usr/lib/jvm/bin/java", &[JD_INTERNAL_FLAG]);
        let mut windowed = fake(&folder, "java", &[]);
        let mut elsewhere = fake(&other, "java", &[JD_INTERNAL_FLAG]);
        assert_eq!(running_in(&folder, true), [updated.id()]);
        assert_eq!(running_in(&folder, false), [windowed.id()]);

        let mut process = JdProcess::new();
        process.folder = Some(folder.clone());
        assert!(process.is_alive());
        process.stop(false).unwrap();
        assert!(!process.is_alive());
        assert!(windowed.try_wait().unwrap().is_none() && elsewhere.try_wait().unwrap().is_none());
        updated.wait().unwrap();
        for mut child in [windowed, elsewhere] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn waits_for_an_update_to_be_installed() {
        let folder = std::env::temp_dir().join(format!("gjdownloader-update-{}", std::process::id()));
        let updates = folder.join("tmp/update");
        std::fs::create_dir_all(updates.join("self/JDU")).unwrap();
        // It's kept once it's installed.
        std::fs::write(updates.join("package_1.awf.info"), "").unwrap();
        assert!(!has_update_to_install(&folder));
        let package = updates.join("package_1.awf");
        std::fs::write(&package, "").unwrap();
        assert!(has_update_to_install(&folder));

        let mut java = fake(&folder, "java", &[JD_INTERNAL_FLAG]);
        let mut process = JdProcess::new();
        process.folder = Some(folder.clone());
        let stopping = std::thread::spawn(move || process.stop(false).unwrap());
        std::thread::sleep(Duration::from_secs(1));
        assert!(java.try_wait().unwrap().is_none());
        std::fs::remove_file(package).unwrap();
        let since = Instant::now();
        java.wait().unwrap();
        assert!(since.elapsed() >= INSTALL_END);
        stopping.join().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_who_listens_on_a_port() {
        let line = |state| format!("   3: 0100007F:1408 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  1001        0 987 1");
        assert_eq!(listener(&line("0A")), Some((5128, "987")));
        assert_eq!(listener(&line("01")), None);
        assert_eq!(listener("  sl  local_address rem_address   st tx_queue rx_queue"), None);
    }
}
