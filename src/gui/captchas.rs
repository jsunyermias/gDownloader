//! The captchas that JDownloader asks for, to answer them here.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk4::{gdk, gio, glib};

use crate::gui::notifications::{Button, Kind, Notifier, SOLVE_CAPTCHA};
use crate::jd::connection::{self, Connection};
use crate::jd::web_captcha::{self, firefox, WebCaptcha};
use crate::jd::{my_jdownloader, CaptchaAnswer, CaptchaJob, CaptchaKind, JdApi, JdCaptchas, MyJDownloader};

const INTERVAL: Duration = Duration::from_millis(1500);
/// How big the images are shown, at most. The small ones are enlarged.
const MAX_WIDTH: f64 = 420.0;
const MAX_HEIGHT: f64 = 340.0;
const MAX_ZOOM: f64 = 2.0;
/// How close to a point, in pixels of the screen, a click takes it back.
const NEAR: f64 = 12.0;
/// The time left is only shown when it's little.
const HURRY: i64 = 60_000;
/// When one that is left for later is shown again.
const LATER: Duration = Duration::from_secs(120);
/// How often there may be a new version of the Firefox of the captchas to look for.
const CHECK_FIREFOX: u32 = 60 * 60;
/// The seconds before each try, as the network may fail for a moment.
const RETRY_FIREFOX: [u64; 4] = [0, 5, 30, 120];

/// The dedicated browser can only have one owner at a time.
static CONFIGURING: AtomicBool = AtomicBool::new(false);

static OFFERED: Mutex<Option<Offered>> = Mutex::new(None);

/// Only count challenges that reached the user. Other jobs can expire in the queue.
#[derive(Default)]
struct Offered {
    links: HashSet<i64>,
    /// Those whose captchas the user doesn't want.
    hosters: HashSet<String>,
    /// By one of their links.
    packages: HashSet<i64>,
    all: bool,
}

impl Offered {
    /// The browser can become busy while the background request is in flight.
    fn offer(&mut self, next: Option<Pending>, showing: bool, configuring: bool) -> Option<Pending> {
        let next = next.filter(|next| !showing && (next.web.is_none() || !configuring))?;
        if next.job.link > 0 {
            self.links.insert(next.job.link);
        }
        Some(next)
    }

    fn note(&mut self, job: &CaptchaJob, answer: &CaptchaAnswer) {
        match answer {
            CaptchaAnswer::SkipHoster => {
                self.hosters.extend(job.hoster.clone());
            }
            CaptchaAnswer::SkipPackage => {
                self.packages.insert(job.link);
            }
            CaptchaAnswer::SkipAll => self.all = true,
            _ => {}
        }
    }

    /// `package` has all the links that are with it.
    fn take(&mut self, link: i64, hoster: &str, package: &[i64]) -> bool {
        // A later retry of this link can fail on a different, unsupported challenge.
        self.links.remove(&link) || self.all || self.hosters.contains(hoster) || package.iter().any(|link| self.packages.contains(link))
    }
}

fn with_offered<T>(act: impl FnOnce(&mut Offered) -> T) -> T {
    act(OFFERED.lock().unwrap().get_or_insert_default())
}

/// Whether the captcha of a download could be answered, or the user had chosen to skip it.
pub fn was_offered(link: i64, hoster: &str, package: &[i64]) -> bool {
    with_offered(|offered| offered.take(link, hoster, package))
}

/// Drop single-attempt markers when a transfer starts, finishes or disappears.
pub fn retain_waiting(waiting: impl Iterator<Item = i64>) {
    with_offered(|offered| {
        if !offered.links.is_empty() {
            let waiting: HashSet<_> = waiting.collect();
            offered.links.retain(|id| waiting.contains(id));
        }
    });
}

/// One to be answered, with what's needed to show it.
struct Pending {
    job: CaptchaJob,
    image: Option<gdk::Texture>,
    file: Option<String>,
    /// If it can be answered in a window of its own.
    web: Option<WebCaptcha>,
}

struct Shown {
    id: i64,
    /// Closes what is open now.
    close: Rc<RefCell<Box<dyn Fn()>>>,
    left: gtk4::Label,
    answered: Rc<Cell<bool>>,
}

/// One that waits, as this window isn't in use, for its notification to be answered. It's told
/// if that is why it's opened, or because of this window.
struct Announced {
    id: i64,
    open: Box<dyn FnOnce(bool) -> Shown>,
}

/// Shows the captchas as JDownloader asks for them, one at a time.
pub fn start(api: Arc<JdApi>, window: adw::ApplicationWindow, notifier: Notifier) {
    let shown: Rc<RefCell<Option<Shown>>> = Rc::default();
    // Those that were answered while JDownloader still lists them, or left for later, with
    // until when.
    let done: Rc<RefCell<Vec<(i64, Option<Instant>)>>> = Rc::default();
    // Those whose window was closed: they are only reminded, without opening it again.
    let closed: Rc<RefCell<HashSet<i64>>> = Rc::default();
    let announced: Rc<RefCell<Option<Announced>>> = Rc::default();
    let checking = Rc::new(Cell::new(false));
    let open_announced = {
        let (announced, shown) = (announced.clone(), shown.clone());
        move |id: Option<i64>| {
            let Some(next) = announced.borrow_mut().take_if(|next| id.is_none_or(|id| id == next.id)) else {
                return;
            };
            let opened = (next.open)(id.is_some());
            shown.replace(Some(opened));
        }
    };
    window.connect_is_active_notify({
        let open_announced = open_announced.clone();
        move |window| if window.is_active() {
            open_announced(None);
        }
    });
    if let Some(app) = window.application() {
        let action = crate::gui::notifications::device_action(SOLVE_CAPTCHA, move |_, ids| {
            if let [id] = ids.as_slice() {
                open_announced(Some(*id));
            }
        });
        app.add_action(&action);
    }
    // Captcha IDs are only unique on the device that issued them.
    crate::gui::devices::on_change({
        let (shown, done, closed) = (shown.clone(), done.clone(), closed.clone());
        let (announced, notifier) = (announced.clone(), notifier.clone());
        move || {
            with_offered(|offered| *offered = Offered::default());
            announced.take();
            if let Some(old) = shown.take() {
                old.answered.set(true);
                (old.close.borrow())();
                notifier.withdraw(Kind::Captcha);
            }
            done.borrow_mut().clear();
            closed.borrow_mut().clear();
        }
    });
    keep_firefox();
    glib::timeout_add_local(INTERVAL, move || {
        // Without an account there's never any.
        if my_jdownloader::has_account() == Some(false) || checking.replace(true) {
            return glib::ControlFlow::Continue;
        }
        done.borrow_mut().retain(|(_, until)| until.is_none_or(|until| Instant::now() < until));
        let skip: Vec<i64> = done.borrow().iter().map(|(id, _)| *id).chain(shown.borrow().as_ref().map(|shown| shown.id)).collect();
        let is_showing = shown.borrow().is_some();
        let (api, captchas) = (api.clone(), JdCaptchas::new(api.clone()));
        let (window, notifier) = (window.clone(), notifier.clone());
        let (shown, done, closed, checking) = (shown.clone(), done.clone(), closed.clone(), checking.clone());
        let announced = announced.clone();
        let for_answer = captchas.clone();
        let asked = crate::gui::spawn::Unchanged::since_now();
        crate::gui::spawn::api_call(
            move || check(api, &captchas, &skip, is_showing),
            move |found| {
                checking.set(false);
                let Some((jobs, next)) = found.filter(|_| asked.is_current()) else {
                    return;
                };
                done.borrow_mut().retain(|(id, _)| jobs.iter().any(|job| job.id == *id));
                closed.borrow_mut().retain(|id| jobs.iter().any(|job| job.id == *id));
                let current = shown.borrow().as_ref().map(|shown| shown.id);
                match jobs.iter().find(|job| Some(job.id) == current) {
                    Some(job) => {
                        if let Some(shown) = shown.borrow().as_ref() {
                            show_time_left(&shown.left, job.remaining);
                        }
                    }
                    // It was answered from another place, or it's too late.
                    None => {
                        announced.take();
                        if let Some(old) = shown.take() {
                            old.answered.set(true);
                            (old.close.borrow())();
                            notifier.withdraw(Kind::Captcha);
                        }
                    }
                }
                let Some(next) = with_offered(|offered| {
                    offered.offer(next, shown.borrow().is_some(), CONFIGURING.load(Ordering::Relaxed))
                }) else {
                    return;
                };
                let id = next.job.id;
                let has_window = next.web.is_some() && firefox::is_installed();
                let opens_alone = has_window && !closed.borrow().contains(&id);
                let on_answer = {
                    let (shown, done, closed, notifier) = (shown.clone(), done.clone(), closed.clone(), notifier.clone());
                    let job = next.job.clone();
                    move |answer: Option<CaptchaAnswer>| {
                        let until = answer.is_none().then(|| Instant::now() + LATER);
                        done.borrow_mut().push((id, until));
                        shown.take();
                        notifier.withdraw(Kind::Captcha);
                        let Some(answer) = answer else {
                            closed.borrow_mut().insert(id);
                            return;
                        };
                        with_offered(|offered| offered.note(&job, &answer));
                        let captchas = for_answer.clone();
                        crate::gui::spawn::api_save("answering a captcha", move || captchas.answer(id, &answer));
                    }
                };
                if has_window && !window.is_active() && Kind::Captcha.is_enabled() {
                    notify(&notifier, &next, &[Button::SolveCaptcha(id)]);
                    // Nothing is open, but it's the one there is.
                    let waiting = Shown { id, close: Rc::new(RefCell::new(Box::new(|| ()))), left: gtk4::Label::new(None), answered: Rc::default() };
                    announced.replace(Some(Announced { id, open: Box::new(move |is_asked| {
                        notifier.withdraw(Kind::Captcha);
                        show(&window, next, is_asked || opens_alone, on_answer)
                    }) }));
                    shown.replace(Some(waiting));
                    return;
                }
                // Its window tells it by itself.
                if !opens_alone {
                    notify(&notifier, &next, &[]);
                }
                let opened = show(&window, next, opens_alone, on_answer);
                shown.replace(Some(opened));
            },
        );
        glib::ControlFlow::Continue
    });
}

/// Pick the first captcha we can show. A failed image stays eligible for the next poll
/// without blocking other jobs or changing the kind of answer JDownloader expects.
fn next_pending(
    jobs: &[CaptchaJob],
    skip: &[i64],
    is_firefox_free: bool,
    mut image: impl FnMut(i64) -> anyhow::Result<Vec<u8>>,
    web: impl Fn(&CaptchaJob) -> Option<WebCaptcha>,
    file_of: impl Fn(i64) -> Option<String>,
) -> Option<Pending> {
    jobs.iter().filter(|job| !skip.contains(&job.id)).find_map(|job| {
        let image = if job.kind() == CaptchaKind::Web {
            None
        } else {
            let bytes = glib::Bytes::from_owned(image(job.id).inspect_err(|err| log::warn!("captcha of type {:?} can't be shown: {err:#}", job.type_name)).ok()?);
            Some(gdk::Texture::from_bytes(&bytes).ok()?)
        };
        let web = if image.is_none() { web(job) } else { None };
        // Those after it may not need Firefox.
        if web.is_some() && !is_firefox_free {
            return None;
        }
        let file = (job.link > 0).then(|| file_of(job.link)).flatten();
        Some(Pending { job: job.clone(), image, file, web })
    })
}

/// List active jobs and prepare a dialog only when none is already open. Blocking.
fn check(
    api: Arc<JdApi>,
    captchas: &JdCaptchas,
    skip: &[i64],
    is_showing: bool,
) -> Option<(Vec<CaptchaJob>, Option<Pending>)> {
    if my_jdownloader::has_account().is_none() {
        MyJDownloader::new(api.clone()).status().ok()?;
    }
    let jobs = captchas.list().ok()?;
    let web = |job: &CaptchaJob| captchas.web(job).ok().filter(WebCaptcha::can_be_shown);
    let next = if is_showing {
        None
    } else {
        next_pending(&jobs, skip, !CONFIGURING.load(Ordering::Relaxed), |id| captchas.image(id), web, |link| file_of(&api, link))
    };
    Some((jobs, next))
}

fn file_of(api: &JdApi, link: i64) -> Option<String> {
    let (_, links) = api.query_downloads().ok()?;
    let link = links.iter().find(|other| other.get("uuid").and_then(|uuid| uuid.as_i64()) == Some(link))?;
    link.get("name")?.as_str().map(str::to_string)
}

fn notify(notifier: &Notifier, captcha: &Pending, buttons: &[Button]) {
    let body: Vec<&str> = [captcha.job.hoster.as_deref(), captcha.file.as_deref()].into_iter().flatten().collect();
    notifier.send(Kind::Captcha, &Kind::Captcha.title(), &body.join(": "), buttons);
}

fn show_time_left(label: &gtk4::Label, remaining: i64) {
    let is_little = (1..HURRY).contains(&remaining);
    label.set_visible(is_little);
    if is_little {
        label.set_text(tr!("{} s left", remaining / 1000).as_ref());
    }
}

/// `on_answer` is called once, with `None` if it's left for later. If it `opens_alone`, its
/// window is shown without asking.
fn show(
    window: &adw::ApplicationWindow,
    captcha: Pending,
    opens_alone: bool,
    on_answer: impl Fn(Option<CaptchaAnswer>) + 'static,
) -> Shown {
    let Pending { job, image, file, web } = captcha;
    let kind = job.kind();
    let on_answer = Rc::new(on_answer);
    let answered = Rc::new(Cell::new(false));
    let close: Rc<RefCell<Box<dyn Fn()>>> = Rc::new(RefCell::new(Box::new(|| ())));
    let left = gtk4::Label::new(None);
    if let (true, Some(web)) = (opens_alone, &web) {
        *close.borrow_mut() = solve(window, web.clone(), answered.clone(), on_answer);
        return Shown { id: job.id, close, left, answered };
    }
    // Then the site doesn't know about this JDownloader.
    let is_local = connection::current() == Connection::Local;
    let hoster = job.hoster.clone().unwrap_or_default();
    let dialog = crate::gui::dialogs::alert(Some(tr!("Captcha").as_ref()), None);
    let from: Vec<&str> = [Some(hoster.as_str()), file.as_deref()].into_iter().flatten().filter(|text| !text.is_empty()).collect();
    let task = match kind {
        CaptchaKind::Web if web.is_some() && firefox::is_installed() => tr!("It's solved in a window of its own").to_string(),
        CaptchaKind::Web if web.is_some() => tr!("It's solved in a window of its own. The first time, Firefox and the extension of MyJDownloader are downloaded for it, about 100 MB. They are only used for captchas.").to_string(),
        CaptchaKind::Web if is_local => tr!("This one can only be answered with an account of MyJDownloader. The mode can be changed in Settings → Operation Mode and MyJDownloader.").to_string(),
        CaptchaKind::Web => tr!("This one can only be answered in the site of MyJDownloader").to_string(),
        CaptchaKind::Text => job.explain.clone().filter(|text| !text.trim().is_empty()).unwrap_or_else(|| tr!("Enter the text of the image").to_string()),
        CaptchaKind::Point | CaptchaKind::Points => job.explain.clone().filter(|text| !text.trim().is_empty()).unwrap_or_else(|| tr!("Click where the image tells").to_string()),
    };
    dialog.set_body(&format!("{}\n\n{}", from.join("\n"), task.trim()));

    let extra = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let answer: Rc<RefCell<Option<CaptchaAnswer>>> = Rc::default();
    let set_answer: Rc<dyn Fn(Option<CaptchaAnswer>)> = Rc::new({
        let (answer, dialog) = (answer.clone(), dialog.downgrade());
        move |value| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_response_enabled("send", value.is_some());
            }
            answer.replace(value);
        }
    });
    if let Some(image) = &image {
        extra.append(&image_view(image, kind, set_answer.clone()));
    }
    let entry = (kind == CaptchaKind::Text).then(|| {
        let entry = gtk4::Entry::new();
        entry.set_activates_default(true);
        entry.update_property(&[gtk4::accessible::Property::Label(task.trim())]);
        entry.connect_changed(move |entry| {
            let text = entry.text().trim().to_string();
            set_answer((!text.is_empty()).then_some(CaptchaAnswer::Text(text)));
        });
        extra.append(&entry);
        entry
    });
    if kind == CaptchaKind::Web && web.is_none() && !is_local {
        let link = gtk4::LinkButton::with_label("https://my.jdownloader.org", tr!("Open MyJDownloader").as_ref());
        extra.append(&link);
    }
    left.add_css_class("dim-label");
    left.add_css_class("numeric");
    show_time_left(&left, job.remaining);
    extra.append(&left);
    let all = gtk4::CheckButton::with_label(tr!("If skipped, skip all those of {}", hoster).as_ref());
    all.set_halign(gtk4::Align::Center);
    extra.append(&all);
    dialog.set_extra_child(Some(&extra));

    // Closing it isn't skipping it, as the download would be too.
    dialog.add_response("later", tr!("Later").as_ref());
    dialog.add_response("skip", tr!("Skip").as_ref());
    dialog.set_close_response("later");
    if kind != CaptchaKind::Web {
        dialog.add_response("send", tr!("Send").as_ref());
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("send", false);
        dialog.set_default_response(Some("send"));
    }
    if web.is_some() {
        dialog.add_response("solve", tr!("Solve").as_ref());
        dialog.set_response_appearance("solve", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("solve"));
    }
    *close.borrow_mut() = Box::new({
        let dialog = dialog.clone();
        move || dialog.force_close()
    });
    dialog.connect_response(None, {
        let (answered, close) = (answered.clone(), Rc::downgrade(&close));
        let window = window.downgrade();
        move |_, response| {
            if answered.replace(true) {
                return;
            }
            if let ("solve", Some(web), Some(window), Some(close)) = (response, &web, window.upgrade(), close.upgrade()) {
                answered.set(false);
                *close.borrow_mut() = solve(&window, web.clone(), answered.clone(), on_answer.clone());
                return;
            }
            on_answer(match response {
                "send" => answer.take(),
                "skip" if all.is_active() => Some(CaptchaAnswer::SkipHoster),
                "skip" => Some(CaptchaAnswer::Skip),
                _ => None,
            });
        }
    });
    dialog.present(Some(window));
    if let Some(entry) = entry {
        entry.grab_focus();
    }
    Shown { id: job.id, close, left, answered }
}

/// What is being done to show one of the web.
enum Step {
    /// How much there is, or `None` while it's unpacked.
    Downloading(Option<f64>),
    Installed,
    Done(anyhow::Result<Option<web_captcha::Answer>>),
}

fn look(configuring: bool) -> web_captcha::Look {
    let language = glib::language_names().first().map(|name| name.split(['_', '.', '@']).next().unwrap_or_default().to_string());
    let is_reversed = gtk4::Widget::default_direction() == gtk4::TextDirection::Rtl;
    web_captcha::Look {
        is_dark: adw::StyleManager::default().is_dark(),
        colors: crate::gui::palette::for_captchas(),
        icon: include_str!("../../data/resources/icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg"),
        texts: vec![
            ("LANG", language.filter(|name| name != "C").unwrap_or_else(|| "en".to_string())),
            ("DIR", if is_reversed { "rtl" } else { "ltr" }.to_string()),
            ("TITLE", tr!("This Window Is for Captchas").to_string()),
            ("WHAT", tr!("gJDownloader opens it when a site wants to check that you aren't a robot before a download. Once it's solved, it closes by itself and the download goes on.").to_string()),
            ("SOLVE", tr!("What to do").to_string()),
            ("SOLVE_TEXT", tr!("Tick the box, or choose the images that it asks for.").to_string()),
            ("CLOSE", tr!("If you don't want to solve it").to_string()),
            ("CLOSE_TEXT", tr!("Close the window and it will be left for later. With “Cancel” or the “Skip” buttons, those downloads are skipped.").to_string()),
            ("OWN", tr!("It isn't your usual Firefox").to_string()),
            ("OWN_TEXT", tr!("It's another one only for this, with its own cookies and history, and it's kept up to date by itself. Yours isn't touched.").to_string()),
            ("EXTENSIONS", tr!("Its extensions").to_string()),
            ("EXTENSIONS_TEXT", if configuring {
                tr!("To sign in, select MyJDownloader in the Firefox toolbar and use the same account as in gJDownloader. Close this window when you finish.").to_string()
            } else {
                tr!("MyJDownloader shows the captcha and takes the answer, without logging in. uBlock Origin blocks the ads.").to_string()
            }),
        ],
    }
}

/// The extension owns its login. Never copy passwords or relay tokens into Firefox preferences.
pub fn configure_extension(parent: &impl IsA<gtk4::Widget>) {
    if !connection::is_remote() || CONFIGURING.swap(true, Ordering::Relaxed) {
        return;
    }
    let dialog = crate::gui::dialogs::alert(
        Some(&tr!("MyJDownloader in Firefox")), Some(&tr!("Preparing Firefox…")),
    );
    dialog.add_response("cancel", &tr!("Cancel"));
    dialog.set_close_response("cancel");
    let cancelled = Arc::new(AtomicBool::new(false));
    dialog.connect_response(None, {
        let cancelled = cancelled.clone();
        move |_, _| cancelled.store(true, Ordering::Relaxed)
    });
    dialog.present(Some(parent));
    let look = look(true);
    let (tx, rx) = async_channel::bounded(1);
    let status = dialog.clone();
    glib::spawn_future_local(async move {
        if rx.recv().await.is_ok() {
            status.set_body(&tr!("Sign in from the MyJDownloader icon in the Firefox toolbar, then close Firefox."));
            status.set_response_label("cancel", &tr!("Close"));
        }
    });
    crate::gui::spawn::api_call(
        move || {
            if !firefox::is_installed() {
                firefox::install(|_| (), &cancelled)?;
            }
            let _ = tx.try_send(());
            web_captcha::configure_extension(&look, &cancelled)
        },
        move |result| {
            CONFIGURING.store(false, Ordering::Relaxed);
            if dialog.is_mapped() {
                dialog.force_close();
                if let Err(error) = result {
                    crate::gui::spawn::failed("preparing Firefox", error);
                }
            }
        },
    );
}

/// Opens its window. If Firefox is missing it's downloaded before, and only that is told here.
/// If it's closed, it's left for later. Returns what closes it.
fn solve(
    window: &adw::ApplicationWindow,
    captcha: WebCaptcha,
    answered: Rc<Cell<bool>>,
    on_answer: Rc<impl Fn(Option<CaptchaAnswer>) + 'static>,
) -> Box<dyn Fn()> {
    let dialog = crate::gui::dialogs::alert(Some(tr!("Captcha").as_ref()), Some(tr!("Downloading Firefox…").as_ref()));
    let bar = gtk4::ProgressBar::new();
    dialog.set_extra_child(Some(&bar));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.set_close_response("cancel");
    let cancelled = Arc::new(AtomicBool::new(false));
    let is_open = Rc::new(Cell::new(!firefox::is_installed()));
    dialog.connect_response(None, {
        let (cancelled, is_open) = (cancelled.clone(), is_open.clone());
        move |_, _| if is_open.replace(false) {
            cancelled.store(true, Ordering::Relaxed);
        }
    });
    if is_open.get() {
        dialog.present(Some(window));
    }

    let look = look(false);
    let (steps, received) = async_channel::unbounded();
    std::thread::spawn({
        let cancelled = cancelled.clone();
        move || {
            let result = (|| {
                if !firefox::is_installed() {
                    firefox::install(|done| drop(steps.try_send(Step::Downloading(done))), &cancelled)?;
                }
                let _ = steps.try_send(Step::Installed);
                web_captcha::solve(&captcha, &look, &cancelled)
            })();
            let _ = steps.try_send(Step::Done(result));
        }
    });
    let close = {
        let (dialog, cancelled, is_open) = (dialog.clone(), cancelled.clone(), is_open.clone());
        move || {
            cancelled.store(true, Ordering::Relaxed);
            if is_open.replace(false) {
                dialog.force_close();
            }
        }
    };
    glib::spawn_future_local(async move {
        while let Ok(step) = received.recv().await {
            match step {
                Step::Downloading(Some(done)) => bar.set_fraction(done),
                Step::Downloading(None) => {
                    dialog.set_body(tr!("Preparing Firefox…").as_ref());
                    bar.pulse();
                }
                Step::Installed => {
                    if is_open.replace(false) {
                        dialog.force_close();
                    }
                }
                Step::Done(result) => {
                    let was_cancelled = cancelled.swap(true, Ordering::Relaxed);
                    // It was answered from another place, or it's too late.
                    if answered.replace(true) {
                        return;
                    }
                    if is_open.replace(false) {
                        dialog.force_close();
                    }
                    let answer = result.unwrap_or_else(|e| {
                        if !was_cancelled {
                            crate::gui::spawn::failed("showing a captcha", format!("{e:#}"));
                        }
                        None
                    });
                    on_answer(answer.map(|answer| match answer {
                        web_captcha::Answer::Token(token) => CaptchaAnswer::Token(token),
                        web_captcha::Answer::Skip => CaptchaAnswer::Skip,
                        web_captcha::Answer::SkipHoster => CaptchaAnswer::SkipHoster,
                        web_captcha::Answer::SkipPackage => CaptchaAnswer::SkipPackage,
                        web_captcha::Answer::SkipAll => CaptchaAnswer::SkipAll,
                    }));
                }
            }
        }
    });
    Box::new(close)
}

/// Installs it with the program, when it's first opened, and looks for a new one once a day. Not
/// with a connection that is paid by what is used: then it's asked with the first captcha.
fn keep_firefox() {
    if let Err(e) = crate::gui::launcher::add_captchas() {
        log::warn!("the icon of the window of the captchas couldn't be added: {e:#}");
    }
    let keep = || {
        if gio::NetworkMonitor::default().is_network_metered() {
            return;
        }
        std::thread::spawn(|| {
            for wait in RETRY_FIREFOX {
                std::thread::sleep(Duration::from_secs(wait));
                match firefox::keep() {
                    Ok(()) => return,
                    Err(e) => log::warn!("the Firefox of the captchas couldn't be installed or updated: {e:#}"),
                }
            }
        });
    };
    keep();
    glib::timeout_add_seconds_local(CHECK_FIREFOX, move || {
        keep();
        glib::ControlFlow::Continue
    });
}

/// How many times bigger than it is an image is shown.
fn zoom_of(width: f64, height: f64) -> f64 {
    (MAX_WIDTH / width).min(MAX_HEIGHT / height).min(MAX_ZOOM)
}

/// The image, with the points that are clicked, if it's answered so.
fn image_view(image: &gdk::Texture, kind: CaptchaKind, set_answer: Rc<dyn Fn(Option<CaptchaAnswer>)>) -> gtk4::Widget {
    let (width, height) = (f64::from(image.width()), f64::from(image.height()));
    let zoom = zoom_of(width, height);
    let picture = gtk4::Picture::for_paintable(image);
    picture.set_content_fit(gtk4::ContentFit::Fill);
    picture.set_can_shrink(true);
    picture.set_alternative_text(Some(tr!("Image of the captcha").as_ref()));
    picture.set_size_request((width * zoom) as i32, (height * zoom) as i32);
    picture.add_css_class("captcha");
    picture.set_overflow(gtk4::Overflow::Hidden);
    let overlay = gtk4::Overlay::new();
    overlay.set_halign(gtk4::Align::Center);
    overlay.set_child(Some(&picture));
    if !matches!(kind, CaptchaKind::Point | CaptchaKind::Points) {
        return overlay.upcast();
    }

    // In pixels of the image.
    let points: Rc<RefCell<Vec<(f64, f64)>>> = Rc::default();
    let marks = gtk4::DrawingArea::new();
    marks.set_cursor_from_name(Some("crosshair"));
    marks.set_draw_func({
        let points = points.clone();
        move |_, context, shown_width, shown_height| {
            let accent = adw::StyleManager::default().accent_color_rgba();
            for (number, (x, y)) in points.borrow().iter().enumerate() {
                let (x, y) = (x * f64::from(shown_width) / width, y * f64::from(shown_height) / height);
                context.new_path();
                context.arc(x, y, 9.0, 0.0, std::f64::consts::TAU);
                context.set_source_rgba(accent.red().into(), accent.green().into(), accent.blue().into(), 0.85);
                let _ = context.fill_preserve();
                context.set_source_rgb(1.0, 1.0, 1.0);
                context.set_line_width(2.0);
                let _ = context.stroke();
                if kind == CaptchaKind::Points {
                    let text = (number + 1).to_string();
                    context.set_font_size(11.0);
                    if let Ok(size) = context.text_extents(&text) {
                        context.move_to(x - size.x_advance() / 2.0, y + size.height() / 2.0);
                        let _ = context.show_text(&text);
                    }
                }
            }
        }
    });
    let click = gtk4::GestureClick::new();
    click.connect_released({
        let marks = marks.downgrade();
        move |_, _, x, y| {
            let Some(marks) = marks.upgrade() else {
                return;
            };
            let (scale_x, scale_y) = (f64::from(marks.width()) / width, f64::from(marks.height()) / height);
            let point = ((x / scale_x).clamp(0.0, width - 1.0), (y / scale_y).clamp(0.0, height - 1.0));
            let mut points = points.borrow_mut();
            let near = points.iter().position(|(other_x, other_y)| {
                ((other_x * scale_x - x).powi(2) + (other_y * scale_y - y).powi(2)).sqrt() < NEAR
            });
            match (kind, near) {
                (CaptchaKind::Points, Some(near)) => {
                    points.remove(near);
                }
                (CaptchaKind::Points, None) => points.push(point),
                _ => *points = vec![point],
            }
            let whole: Vec<(i32, i32)> = points.iter().map(|(x, y)| (x.round() as i32, y.round() as i32)).collect();
            set_answer(match (kind, whole.first()) {
                (_, None) => None,
                (CaptchaKind::Points, _) => Some(CaptchaAnswer::Points(whole)),
                (_, Some((x, y))) => Some(CaptchaAnswer::Point(*x, *y)),
            });
            marks.queue_draw();
        }
    });
    marks.add_controller(click);
    overlay.add_overlay(&marks);
    overlay.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_that_were_offered_are_known() {
        let job = |link, hoster: &str| CaptchaJob { link, hoster: Some(hoster.to_string()), ..Default::default() };
        let mut offered = Offered::default();
        assert!(!offered.take(1, "a.com", &[1, 2]));
        offered.links.insert(1);
        offered.note(&job(1, "a.com"), &CaptchaAnswer::Skip);
        assert!(offered.take(1, "a.com", &[1, 2]));
        assert!(!offered.take(2, "a.com", &[1, 2]));
        offered.note(&job(1, "a.com"), &CaptchaAnswer::SkipPackage);
        assert!(offered.take(2, "a.com", &[1, 2]));
        assert!(!offered.take(3, "a.com", &[3]));
        offered.note(&job(1, "a.com"), &CaptchaAnswer::SkipHoster);
        assert!(offered.take(3, "a.com", &[3]));
        assert!(!offered.take(4, "b.com", &[4]));
        offered.note(&job(1, "a.com"), &CaptchaAnswer::SkipAll);
        assert!(offered.take(4, "b.com", &[4]));
    }

    #[test]
    fn skipped_alerts_only_suppress_the_attempt_that_was_shown() {
        let jobs = [
            CaptchaJob { id: 1, link: 101, ..Default::default() },
            CaptchaJob { id: 2, link: 102, type_name: Some("HCaptchaChallenge".into()), ..Default::default() },
        ];
        let next = || next_pending(&jobs, &[], true, |_| Ok(vec![0]), |_| Some(WebCaptcha::default()), |_| None);
        let mut offered = Offered::default();
        assert!(offered.offer(next(), true, false).is_none());
        assert!(offered.offer(next(), false, true).is_none());
        assert!(offered.links.is_empty());
        assert_eq!(offered.offer(next(), false, false).unwrap().job.id, 2);
        // The first job was listed but its image could not be decoded.
        assert!(!offered.take(101, "a.com", &[101, 102]));
        assert!(offered.take(102, "a.com", &[101, 102]));
        assert!(!offered.take(102, "a.com", &[101, 102]));
    }

    #[test]
    fn retries_missing_and_invalid_images_with_the_original_controls() {
        let png = include_bytes!("../../data/resources/jd/images/add.png");
        for (name, kind) in [
            ("BasicCaptchaChallenge", CaptchaKind::Text),
            ("ClickCaptchaChallenge", CaptchaKind::Point),
            ("MultiClickCaptchaChallenge", CaptchaKind::Points),
        ] {
            let jobs = [CaptchaJob { id: 7, type_name: Some(name.into()), ..Default::default() }];
            let poll = |result| {
                let mut reply = Some(result);
                next_pending(&jobs, &[], true, |_| reply.take().unwrap(), |_| None, |_| None)
            };
            assert!(poll(Err(anyhow::anyhow!("timeout"))).is_none());
            assert!(poll(Ok(vec![0, 1, 2])).is_none());
            let next = poll(Ok(png.to_vec())).unwrap();
            assert_eq!(next.job.id, 7);
            assert_eq!(next.job.kind(), kind);
            assert!(next.image.is_some());
        }
    }

    #[test]
    fn image_captchas_are_shown_while_firefox_is_configured() {
        let png = include_bytes!("../../data/resources/jd/images/add.png");
        let jobs = [
            CaptchaJob { id: 1, type_name: Some("HCaptchaChallenge".into()), ..Default::default() },
            CaptchaJob { id: 2, type_name: Some("BasicCaptchaChallenge".into()), ..Default::default() },
        ];
        let web = |_: &CaptchaJob| Some(serde_json::from_str::<WebCaptcha>("{}").unwrap());
        let next = |is_free| next_pending(&jobs, &[], is_free, |_| Ok(png.to_vec()), web, |_| None).unwrap().job.id;
        assert_eq!(next(true), 1);
        assert_eq!(next(false), 2);
    }

    #[test]
    fn a_failed_image_does_not_block_a_web_captcha() {
        let jobs = [
            CaptchaJob { id: 1, ..Default::default() },
            CaptchaJob { id: 2, type_name: Some("HCaptchaChallenge".into()), ..Default::default() },
        ];
        let next = next_pending(&jobs, &[], true, |id| {
            assert_eq!(id, 1);
            anyhow::bail!("timeout")
        }, |_| None, |_| None).unwrap();
        assert_eq!(next.job.kind(), CaptchaKind::Web);
        assert!(next.image.is_none());
        assert!(next_pending(&jobs, &[1, 2], true, |_| unreachable!(), |_| None, |_| None).is_none());
    }

    #[test]
    fn images_fit() {
        assert_eq!(zoom_of(100.0, 40.0), 2.0);
        assert_eq!(zoom_of(840.0, 100.0), 0.5);
        assert_eq!(zoom_of(100.0, 680.0), 0.5);
    }
}
