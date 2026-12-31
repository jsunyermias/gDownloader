//! The captchas that JDownloader asks for, to answer them here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk4::{gdk, glib};

use crate::gui::notifications::{Kind, Notifier};
use crate::jd::connection::{self, Connection};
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

/// One to be answered, with what's needed to show it.
struct Pending {
    job: CaptchaJob,
    image: Option<gdk::Texture>,
    file: Option<String>,
}

struct Shown {
    id: i64,
    dialog: adw::AlertDialog,
    left: gtk4::Label,
    answered: Rc<Cell<bool>>,
}

/// Shows the captchas as JDownloader asks for them, one at a time.
pub fn start(api: Arc<JdApi>, window: adw::ApplicationWindow, notifier: Notifier) {
    let captchas = JdCaptchas::new(api.clone());
    let shown: Rc<RefCell<Option<Shown>>> = Rc::default();
    // Those that were answered while JDownloader still lists them, or left for later, with
    // until when.
    let done: Rc<RefCell<Vec<(i64, Option<Instant>)>>> = Rc::default();
    let checking = Rc::new(Cell::new(false));
    glib::timeout_add_local(INTERVAL, move || {
        // Without an account there's never any.
        if my_jdownloader::has_account() == Some(false) || checking.replace(true) {
            return glib::ControlFlow::Continue;
        }
        done.borrow_mut().retain(|(_, until)| until.is_none_or(|until| Instant::now() < until));
        let skip: Vec<i64> = done.borrow().iter().map(|(id, _)| *id).chain(shown.borrow().as_ref().map(|shown| shown.id)).collect();
        let is_showing = shown.borrow().is_some();
        let (api, captchas) = (api.clone(), captchas.clone());
        let (window, notifier) = (window.clone(), notifier.clone());
        let (shown, done, checking) = (shown.clone(), done.clone(), checking.clone());
        let for_answer = captchas.clone();
        crate::gui::spawn::api_call(
            move || check(api, &captchas, &skip, is_showing),
            move |found| {
                checking.set(false);
                let Some((jobs, next)) = found else {
                    return;
                };
                done.borrow_mut().retain(|(id, _)| jobs.iter().any(|job| job.id == *id));
                let current = shown.borrow().as_ref().map(|shown| shown.id);
                match jobs.iter().find(|job| Some(job.id) == current) {
                    Some(job) => {
                        if let Some(shown) = shown.borrow().as_ref() {
                            show_time_left(&shown.left, job.remaining);
                        }
                    }
                    // It was answered from another place, or it's too late.
                    None => {
                        if let Some(old) = shown.take() {
                            old.answered.set(true);
                            old.dialog.force_close();
                            notifier.withdraw(Kind::Captcha);
                        }
                    }
                }
                let Some(next) = next.filter(|_| shown.borrow().is_none()) else {
                    return;
                };
                let id = next.job.id;
                let on_answer = {
                    let (shown, done, notifier) = (shown.clone(), done.clone(), notifier.clone());
                    move |answer: Option<CaptchaAnswer>| {
                        let until = answer.is_none().then(|| Instant::now() + LATER);
                        done.borrow_mut().push((id, until));
                        shown.take();
                        notifier.withdraw(Kind::Captcha);
                        let Some(answer) = answer else {
                            return;
                        };
                        let captchas = for_answer.clone();
                        crate::gui::spawn::api_save("answering a captcha", move || captchas.answer(id, &answer));
                    }
                };
                notify(&notifier, &next);
                let dialog = show(&window, next, on_answer);
                shown.replace(Some(dialog));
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
    mut image: impl FnMut(i64) -> anyhow::Result<Vec<u8>>,
    file_of: impl Fn(i64) -> Option<String>,
) -> Option<Pending> {
    jobs.iter().filter(|job| !skip.contains(&job.id)).find_map(|job| {
        let image = if job.kind() == CaptchaKind::Web {
            None
        } else {
            let bytes = glib::Bytes::from_owned(image(job.id).ok()?);
            Some(gdk::Texture::from_bytes(&bytes).ok()?)
        };
        let file = (job.link > 0).then(|| file_of(job.link)).flatten();
        Some(Pending { job: job.clone(), image, file })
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
    let next = if is_showing {
        None
    } else {
        next_pending(&jobs, skip, |id| captchas.image(id), |link| file_of(&api, link))
    };
    Some((jobs, next))
}

fn file_of(api: &JdApi, link: i64) -> Option<String> {
    let (_, links) = api.query_downloads().ok()?;
    let link = links.iter().find(|other| other.get("uuid").and_then(|uuid| uuid.as_i64()) == Some(link))?;
    link.get("name")?.as_str().map(str::to_string)
}

fn notify(notifier: &Notifier, captcha: &Pending) {
    let body: Vec<&str> = [captcha.job.hoster.as_deref(), captcha.file.as_deref()].into_iter().flatten().collect();
    notifier.send(Kind::Captcha, &Kind::Captcha.title(), &body.join(": "), &[]);
}

fn show_time_left(label: &gtk4::Label, remaining: i64) {
    let is_little = (1..HURRY).contains(&remaining);
    label.set_visible(is_little);
    if is_little {
        label.set_text(tr!("{} s left", remaining / 1000).as_ref());
    }
}

/// `on_answer` is called once, with `None` if it's left for later.
fn show(
    window: &adw::ApplicationWindow,
    captcha: Pending,
    on_answer: impl Fn(Option<CaptchaAnswer>) + 'static,
) -> Shown {
    let Pending { job, image, file } = captcha;
    let kind = job.kind();
    // Then the site doesn't know about this JDownloader.
    let is_local = connection::current() == Connection::Local;
    let hoster = job.hoster.clone().unwrap_or_default();
    let dialog = crate::gui::dialogs::alert(Some(tr!("Captcha").as_ref()), None);
    let from: Vec<&str> = [Some(hoster.as_str()), file.as_deref()].into_iter().flatten().filter(|text| !text.is_empty()).collect();
    let task = match kind {
        CaptchaKind::Web if is_local => tr!("This one can only be answered with an account of MyJDownloader. The connection can be changed in Settings → Account Manager.").to_string(),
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
    if kind == CaptchaKind::Web && !is_local {
        let link = gtk4::LinkButton::with_label("https://my.jdownloader.org", tr!("Open MyJDownloader").as_ref());
        extra.append(&link);
    }
    let left = gtk4::Label::new(None);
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
    let answered = Rc::new(Cell::new(false));
    dialog.connect_response(None, {
        let answered = answered.clone();
        move |_, response| {
            if answered.replace(true) {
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
    Shown { id: job.id, dialog, left, answered }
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
                next_pending(&jobs, &[], |_| reply.take().unwrap(), |_| None)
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
    fn a_failed_image_does_not_block_a_web_captcha() {
        let jobs = [
            CaptchaJob { id: 1, ..Default::default() },
            CaptchaJob { id: 2, type_name: Some("HCaptchaChallenge".into()), ..Default::default() },
        ];
        let next = next_pending(&jobs, &[], |id| {
            assert_eq!(id, 1);
            anyhow::bail!("timeout")
        }, |_| None).unwrap();
        assert_eq!(next.job.kind(), CaptchaKind::Web);
        assert!(next.image.is_none());
        assert!(next_pending(&jobs, &[1, 2], |_| unreachable!(), |_| None).is_none());
    }

    #[test]
    fn images_fit() {
        assert_eq!(zoom_of(100.0, 40.0), 2.0);
        assert_eq!(zoom_of(840.0, 100.0), 0.5);
        assert_eq!(zoom_of(100.0, 680.0), 0.5);
    }
}
