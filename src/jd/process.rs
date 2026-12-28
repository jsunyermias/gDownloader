use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Internal API port used by the JDownloader instance launched by gDownloader.
pub const INTERNAL_JD_PORT: u16 = 5128;

/// JVM marker used to identify internal JDownloader processes.
const JD_INTERNAL_FLAG: &str = "-Dgdownloader.internal=1";
const HEADLESS_FLAG: &str = "-Djava.awt.headless=true";
/// The variable that tells Java how many times bigger to draw.
const JAVA_SCALE: &str = "J2D_UISCALE";
const JD_INTERNAL_PKILL: &str = r"^java.*gdownloader.internal=1";

/// Opens the same JDownloader with its own window. It must not be running.
pub fn window_command() -> anyhow::Result<Command> {
    let jar = super::find_jar().ok_or_else(|| anyhow::anyhow!("there is no JDownloader.jar"))?;
    let cwd = jar.parent().ok_or_else(|| anyhow::anyhow!("JDownloader.jar has no parent directory"))?;
    // Those to run it from here, which it would also use when it restarts itself.
    let options = cwd.join("JDownloader2.vmoptions");
    if let Ok(text) = std::fs::read_to_string(&options) {
        let own = [JD_INTERNAL_FLAG, HEADLESS_FLAG];
        let others: Vec<_> = text.lines().filter(|line| !own.contains(&line.trim())).collect();
        std::fs::write(&options, others.join("\n"))?;
    }
    let mut command = Command::new("java");
    command.current_dir(cwd).arg("-jar").arg(&jar).stdout(Stdio::null()).stderr(Stdio::null());
    if std::env::var_os(JAVA_SCALE).is_none() {
        if let Some(scale) = x11_scale() {
            command.env(JAVA_SCALE, scale.to_string());
        }
    }
    Ok(command)
}

/// How many times bigger the desktop wants the X11 windows, which Java doesn't look at.
fn x11_scale() -> Option<u32> {
    let output = Command::new("xrdb").arg("-query").stderr(Stdio::null()).output().ok()?;
    scale_in(&String::from_utf8_lossy(&output.stdout))
}

/// The scale in the X resources, if it isn't the normal one.
fn scale_in(resources: &str) -> Option<u32> {
    let dpi = resources.lines().find_map(|line| line.strip_prefix("Xft.dpi:"))?;
    let scale = (dpi.trim().parse::<f64>().ok()? / 96.0).round() as u32;
    (scale > 1).then_some(scale)
}

/// Whether the JDownloader in `folder` is running, other than by this program.
fn is_open_in(folder: &Path) -> bool {
    let Ok(folder) = folder.canonicalize() else { return false };
    let Ok(processes) = std::fs::read_dir("/proc") else { return false };
    processes.flatten().map(|process| process.path()).any(|process| {
        std::fs::read_link(process.join("cwd")).is_ok_and(|cwd| cwd == folder)
            && std::fs::read(process.join("cmdline")).is_ok_and(|command| {
                let command = String::from_utf8_lossy(&command);
                let mut args = command.split('\0');
                args.next().is_some_and(|program| program.rsplit('/').next() == Some("java"))
                    && args.all(|arg| arg != JD_INTERNAL_FLAG)
            })
    })
}

/// Controls the headless JDownloader process.
pub struct JdProcess {
    child: Option<Child>,
    started: Option<Instant>,
    /// It can't be started anymore, as the program is closing.
    closed: bool,
}

impl JdProcess {
    pub fn new() -> Self {
        Self { child: None, started: None, closed: false }
    }

    pub fn start(&mut self, jar: &Path) -> anyhow::Result<()> {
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
        if is_open_in(cwd) {
            anyhow::bail!("{}", tr!("JDownloader is open in its own window. Close it to use gJDownloader."));
        }

        let cfg_dir = cwd.join("cfg");
        std::fs::create_dir_all(&cfg_dir)?;
        let cfg_path = cfg_dir.join("org.jdownloader.api.RemoteAPIConfig.json");
        let mut cfg: serde_json::Value = if cfg_path.exists() {
            match std::fs::read_to_string(&cfg_path) {
                Ok(content) if !content.trim().is_empty() => {
                    serde_json::from_str(&content)
                        .unwrap_or(serde_json::Value::Object(serde_json::Map::new()))
                }
                _ => serde_json::Value::Object(serde_json::Map::new()),
            }
        } else {
            serde_json::Value::Object(serde_json::Map::new())
        };
        if let Some(obj) = cfg.as_object_mut() {
            obj.insert("deprecatedapienabled".to_string(), serde_json::Value::Bool(true));
            obj.insert(
                "deprecatedapiport".to_string(),
                (INTERNAL_JD_PORT as i64).into(),
            );
            obj.insert(
                "deprecatedapilocalhostonly".to_string(),
                serde_json::Value::Bool(true),
            );
            obj.insert(
                "headlessmyjdownloadermandatory".to_string(),
                serde_json::Value::Bool(false),
            );
        }
        std::fs::write(&cfg_path, serde_json::to_string(&cfg)?)?;

        let vmoptions_path = cwd.join("JDownloader2.vmoptions");
        let vmoptions = format!("{JD_INTERNAL_FLAG}\n{HEADLESS_FLAG}\n");
        std::fs::write(&vmoptions_path, vmoptions)?;

        let child = Command::new("java")
            .current_dir(cwd)
            .env("LANG", "C.UTF-8")
            .arg(JD_INTERNAL_FLAG)
            .arg(HEADLESS_FLAG)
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

        self.child = Some(child);
        self.started = Some(Instant::now());
        Ok(())
    }

    /// When it was last started, and whether it's still the same process, or `None`
    /// if it never was.
    pub fn run(&mut self) -> Option<(Instant, bool)> {
        let same = self.is_child_alive();
        self.started.map(|started| (started, same))
    }

    /// Whether it's running, maybe as another process: it starts a new one when it
    /// updates itself.
    pub fn is_alive(&mut self) -> bool {
        self.is_child_alive()
            || Command::new("pgrep")
                .arg("-f")
                .arg(JD_INTERNAL_PKILL)
                .stdout(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
    }

    fn is_child_alive(&mut self) -> bool {
        self.child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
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
    pub fn stop(&mut self, graceful: bool) -> anyhow::Result<()> {
        if let Some(mut child) = self.child.take() {
            let mut exited = false;
            if graceful {
                let natural_exit_deadline = Instant::now() + Duration::from_secs(8);
                while Instant::now() < natural_exit_deadline {
                    if child.try_wait()?.is_some() {
                        exited = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }

            if !exited {
                let _ = Command::new("pkill")
                    .arg("-TERM")
                    .arg("-f")
                    .arg(JD_INTERNAL_PKILL)
                    .output();
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(5) {
                    if child.try_wait()?.is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                if child.try_wait()?.is_none() {
                    let _ = child.kill();
                }
            }
            let _ = child.wait();
        }
        let _ = Command::new("pkill")
            .arg("-9")
            .arg("-f")
            .arg(JD_INTERNAL_PKILL)
            .output();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_of_the_x11_windows() {
        assert_eq!(scale_in("Xcursor.size:\t48\nXft.dpi:\t192\n"), Some(2));
        assert_eq!(scale_in("Xft.dpi:\t96\n"), None);
        assert_eq!(scale_in("Xcursor.size:\t24\n"), None);
    }
}
