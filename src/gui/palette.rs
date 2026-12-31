// gDownloader
// Copyright (c) 2026. Xavier Fuentes <xfuentes-dev@serviam.cc>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! The colors of the program: those of GNOME or another palette, and whether it looks like paper. They're set
//! through the variables that libadwaita has for it, so everything follows them.

use std::cell::RefCell;

use adw::prelude::*;
use gtk4::{gdk, glib};

/// 0xRRGGBB
type Rgb = u32;

#[derive(Clone, Copy)]
struct Colors {
    window: Rgb,
    view: Rgb,
    header: Rgb,
    sidebar: Rgb,
    /// With how opaque it is.
    card: (Rgb, f64),
    /// Of dialogs and popovers.
    dialog: Rgb,
    text: Rgb,
    accent: Rgb,
    on_accent: Rgb,
    /// Of what's being downloaded.
    download: Rgb,
}

pub struct Palette {
    pub id: &'static str,
    pub name: &'static str,
    light: Colors,
    dark: Colors,
}

const WHITE: Rgb = 0xffffff;
/// Has no palette of its own, as it's what libadwaita has, except to turn it into paper.
pub const GNOME: &str = "gnome";
const ADWAITA: Palette = Palette {
    id: GNOME,
    name: "GNOME",
    light: Colors {
        window: 0xfafafb,
        view: WHITE,
        header: WHITE,
        sidebar: 0xebebed,
        card: (WHITE, 1.0),
        dialog: 0xfafafb,
        text: 0x323237,
        accent: 0x3584e4,
        on_accent: WHITE,
        download: 0x3584e4,
    },
    dark: Colors {
        window: 0x222226,
        view: 0x1d1d20,
        header: 0x2e2e32,
        sidebar: 0x2e2e32,
        card: (WHITE, 0.08),
        dialog: 0x36363a,
        text: WHITE,
        accent: 0x3584e4,
        on_accent: WHITE,
        download: 0x3584e4,
    },
};

pub const PALETTES: [Palette; 6] = [
    ADWAITA,
    // The green and the yellow of the icon.
    Palette {
        id: "gjdownloader",
        name: "gJDownloader",
        light: Colors {
            window: 0xf3f8f4,
            view: WHITE,
            header: 0xf3f8f4,
            sidebar: 0xe0ede4,
            card: (WHITE, 1.0),
            dialog: 0xf6faf7,
            text: 0x16291d,
            accent: 0x298854,
            on_accent: WHITE,
            download: 0xffcc00,
        },
        dark: Colors {
            window: 0x15201a,
            view: 0x101914,
            header: 0x1d2c23,
            sidebar: 0x1d2c23,
            card: (WHITE, 0.07),
            dialog: 0x26382d,
            text: 0xf0f7f2,
            accent: 0x298854,
            on_accent: WHITE,
            download: 0xffae00,
        },
    },
    Palette {
        id: "sepia",
        name: "Sepia",
        light: Colors {
            window: 0xf6efe2,
            view: 0xfdf9f0,
            header: 0xf6efe2,
            sidebar: 0xebe0cc,
            card: (0xfdf9f0, 1.0),
            dialog: 0xf8f2e6,
            text: 0x3b2f20,
            accent: 0x96601f,
            on_accent: WHITE,
            download: 0xc98a2b,
        },
        dark: Colors {
            window: 0x231d16,
            view: 0x1c1711,
            header: 0x2e271e,
            sidebar: 0x2e271e,
            card: (0xffe9c7, 0.07),
            dialog: 0x3a3126,
            text: 0xf0e5d2,
            accent: 0xa3692a,
            on_accent: WHITE,
            download: 0xc98a2b,
        },
    },
    Palette {
        id: "nord",
        name: "Nord",
        light: Colors {
            window: 0xeceff4,
            view: 0xf8f9fb,
            header: 0xeceff4,
            sidebar: 0xdfe4ed,
            card: (0xf8f9fb, 1.0),
            dialog: 0xeff2f6,
            text: 0x2e3440,
            accent: 0x5e81ac,
            on_accent: WHITE,
            download: 0x5e81ac,
        },
        dark: Colors {
            window: 0x2e3440,
            view: 0x292e39,
            header: 0x3b4252,
            sidebar: 0x3b4252,
            card: (WHITE, 0.07),
            dialog: 0x434c5e,
            text: 0xeceff4,
            accent: 0x5e81ac,
            on_accent: WHITE,
            download: 0x88c0d0,
        },
    },
    Palette {
        id: "solarized",
        name: "Solarized",
        light: Colors {
            window: 0xfdf6e3,
            view: 0xfffbf0,
            header: 0xfdf6e3,
            sidebar: 0xeee8d5,
            card: (0xfffcf4, 1.0),
            dialog: 0xfdf6e3,
            text: 0x073642,
            accent: 0x268bd2,
            on_accent: WHITE,
            download: 0x2aa198,
        },
        dark: Colors {
            window: 0x002b36,
            view: 0x00252f,
            header: 0x073642,
            sidebar: 0x073642,
            card: (WHITE, 0.06),
            dialog: 0x0d4351,
            text: 0xeee8d5,
            accent: 0x268bd2,
            on_accent: WHITE,
            download: 0x2aa198,
        },
    },
    Palette {
        id: "catppuccin",
        name: "Catppuccin",
        light: Colors {
            window: 0xeff1f5,
            view: 0xfafbfd,
            header: 0xeff1f5,
            sidebar: 0xe1e5ec,
            card: (0xfafbfd, 1.0),
            dialog: 0xf2f4f7,
            text: 0x4c4f69,
            accent: 0x8839ef,
            on_accent: WHITE,
            download: 0x8839ef,
        },
        dark: Colors {
            window: 0x1e1e2e,
            view: 0x181825,
            header: 0x2a2a3c,
            sidebar: 0x2a2a3c,
            card: (0xcdd6f4, 0.07),
            dialog: 0x363749,
            text: 0xcdd6f4,
            accent: 0xcba6f7,
            on_accent: 0x1e1e2e,
            download: 0xcba6f7,
        },
    },
];

fn channels(color: Rgb) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from(color >> shift & 0xff))
}

/// As it's seen on paper: a bit less green, and much less blue.
fn on_paper(color: Rgb) -> Rgb {
    let [red, green, blue] = channels(color);
    (red as u32) << 16 | ((green * 0.955).round() as u32) << 8 | (blue * 0.84).round() as u32
}

impl Colors {
    fn on_paper(self) -> Self {
        let Self { window, view, header, sidebar, card: (card, opacity), dialog, text, accent, on_accent, download } =
            self;
        Self {
            window: on_paper(window),
            view: on_paper(view),
            header: on_paper(header),
            sidebar: on_paper(sidebar),
            // For the paper to be seen through it.
            card: (on_paper(card), opacity.min(0.55)),
            dialog: on_paper(dialog),
            text: on_paper(text),
            accent: on_paper(accent),
            on_accent: on_paper(on_accent),
            download: on_paper(download),
        }
    }

    /// How much of its color a row has while it's downloaded: a bit of yellow on something dark is olive green.
    fn download_strength(&self) -> u32 {
        let [red, green, blue] = channels(self.download);
        let [below, ..] = channels(self.window);
        if below < 128.0 && red.min(green) > 180.0 && blue < 80.0 { 42 } else { 25 }
    }

    fn css(&self) -> String {
        let hex = |color: Rgb| format!("#{color:06x}");
        let [red, green, blue] = channels(self.card.0);
        let card = format!("rgb({red} {green} {blue} / {}%)", self.card.1 * 100.0);
        let (text, dialog, sidebar) = (hex(self.text), hex(self.dialog), hex(self.sidebar));
        let mut css = String::from(":root {\n");
        for (name, value) in [
            ("window-bg-color", &hex(self.window)),
            ("window-fg-color", &text),
            ("view-bg-color", &hex(self.view)),
            ("view-fg-color", &text),
            ("headerbar-bg-color", &hex(self.header)),
            ("headerbar-backdrop-color", &hex(self.window)),
            ("headerbar-fg-color", &text),
            ("sidebar-bg-color", &sidebar),
            ("sidebar-backdrop-color", &sidebar),
            ("sidebar-fg-color", &text),
            ("secondary-sidebar-bg-color", &sidebar),
            ("secondary-sidebar-backdrop-color", &sidebar),
            ("secondary-sidebar-fg-color", &text),
            ("card-bg-color", &card),
            ("card-fg-color", &text),
            ("dialog-bg-color", &dialog),
            ("dialog-fg-color", &text),
            ("popover-bg-color", &dialog),
            ("popover-fg-color", &text),
            ("overview-bg-color", &sidebar),
            ("overview-fg-color", &text),
            ("accent-bg-color", &hex(self.accent)),
            ("accent-fg-color", &hex(self.on_accent)),
            ("download-color", &hex(self.download)),
            ("download-strength", &format!("{}%", self.download_strength())),
        ] {
            css += &format!("    --{name}: {value};\n");
        }
        css + "}\n"
    }
}

/// The pixels of a side of the image of the paper.
const SIDE: usize = 256;

/// The relief of a sheet of paper lit from a corner, that can be repeated: how much lighter or darker each
/// pixel is, about -1 to 1.
fn relief() -> Vec<f64> {
    // The same each time.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut noise = || -> Vec<f64> {
        let random = |_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f64 / f64::from(1 << 24) - 0.5
        };
        (0..SIDE * SIDE).map(random).collect()
    };
    let at = |x: usize, y: usize| y % SIDE * SIDE + x % SIDE;
    let blurred = |values: Vec<f64>, across: usize, down: usize| -> Vec<f64> {
        let mean = |values: &[f64], width: usize, height: usize| -> Vec<f64> {
            let sum = |i: usize| -> f64 {
                let (x, y) = (i % SIDE, i / SIDE);
                (0..height).flat_map(|dy| (0..width).map(move |dx| (dx, dy))).map(|(dx, dy)| values[at(x + dx, y + dy)]).sum()
            };
            (0..SIDE * SIDE).map(sum).collect()
        };
        mean(&mean(&values, across, 1), 1, down)
    };
    let scaled = |values: Vec<f64>| -> Vec<f64> {
        let deviation = (values.iter().map(|value| value * value).sum::<f64>() / values.len() as f64).sqrt();
        values.into_iter().map(|value| value / deviation).collect()
    };
    // Grain, fibers in both directions, and lumps.
    let layers = [(2, 2, 1.0), (5, 2, 0.35), (2, 5, 0.35), (6, 6, 0.8)];
    let mut height = vec![0.0; SIDE * SIDE];
    for (across, down, weight) in layers {
        for (height, value) in height.iter_mut().zip(scaled(blurred(noise(), across, down))) {
            *height += value * weight;
        }
    }
    let slope = |i: usize| height[i] - height[at(i % SIDE + 1, i / SIDE + 1)];
    let slopes = scaled((0..SIDE * SIDE).map(slope).collect());
    slopes.into_iter().map(|slope| (slope / 2.5).clamp(-1.0, 1.0)).collect()
}

/// The image of the paper, for any color to be below it. Light only shows on dark colors, and shadows on the
/// light ones.
fn paper() -> String {
    const STRENGTH: f64 = 0.05;
    let pixel = |shade: f64| {
        let tone = if shade > 0.0 { 255 } else { 0 };
        [tone, tone, tone, (shade.abs() * STRENGTH * 255.0).round() as u8]
    };
    let pixels: Vec<u8> = relief().into_iter().flat_map(pixel).collect();
    let bytes = glib::Bytes::from_owned(pixels);
    let side = SIDE as i32;
    let texture = gdk::MemoryTexture::new(side, side, gdk::MemoryFormat::R8g8b8a8, &bytes, SIDE * 4);
    format!("url(\"data:image/png;base64,{}\")", glib::base64_encode(&texture.save_to_png_bytes()))
}

fn paper_css() -> String {
    thread_local! {
        static PAPER: std::cell::OnceCell<String> = const { std::cell::OnceCell::new() };
    }
    let image = PAPER.with(|css| css.get_or_init(paper).clone());
    // What has a background of its own. The rest lets it be seen.
    format!(
        "window.background:not(.solid-csd-popover), .sidebar-pane, .content-pane, .details-below, \
         dialog sheet, dialog-host > dialog sheet, popover:not(.bubble) > contents {{ \
         background-image: {image}; background-repeat: repeat; background-size: {SIDE}px {SIDE}px; }}\n"
    )
}

#[derive(Clone, Default)]
struct Chosen {
    palette: String,
    paper: bool,
}

struct Look {
    provider: gtk4::CssProvider,
    chosen: Chosen,
}

thread_local! {
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
}

fn css(chosen: &Chosen, style: &adw::StyleManager) -> String {
    let palette = PALETTES.iter().find(|palette| palette.id == chosen.palette).unwrap_or(&ADWAITA);
    if palette.id == GNOME && !chosen.paper {
        return String::new();
    }
    let mut colors = if style.is_dark() { palette.dark } else { palette.light };
    if palette.id == GNOME {
        let accent = style.accent_color_rgba();
        let channel = |value: f32| (value * 255.0).round() as u32;
        colors.accent = channel(accent.red()) << 16 | channel(accent.green()) << 8 | channel(accent.blue());
    }
    if chosen.paper { colors.on_paper().css() + &paper_css() } else { colors.css() }
}

fn update() {
    LOOK.with_borrow(|look| {
        if let Some(Look { provider, chosen }) = look {
            provider.load_from_string(&css(chosen, &adw::StyleManager::default()));
        }
    });
}

/// Those of the Firefox of the captchas, with their places in it: of the chosen palette or, as the one of
/// GNOME is like that of any program, of the one of the icon.
pub fn for_captchas() -> Vec<(&'static str, String)> {
    let chosen = LOOK.with_borrow(|look| look.as_ref().map(|look| look.chosen.clone())).unwrap_or_default();
    let named = |id: &str| PALETTES.iter().find(|palette| palette.id == id);
    let palette = named(&chosen.palette).filter(|palette| palette.id != GNOME).or(named("gjdownloader")).unwrap_or(&ADWAITA);
    let colors = if adw::StyleManager::default().is_dark() { palette.dark } else { palette.light };
    let colors = if chosen.paper { colors.on_paper() } else { colors };
    let [red, green, blue] = channels(colors.card.0);
    let mut places: Vec<(&'static str, String)> = [
        ("WINDOW", colors.window),
        ("STRIP", colors.sidebar),
        ("FIELD", colors.view),
        ("TEXT", colors.text),
        ("ACCENT", colors.accent),
        ("DOWNLOAD", colors.download),
    ]
    .map(|(place, color)| (place, format!("#{color:06x}")))
    .to_vec();
    places.push(("CARD", format!("rgba({red}, {green}, {blue}, {})", colors.card.1)));
    places
}

/// Applies them to the whole program, also when the system changes to dark or light.
pub fn show(palette: &str, paper: bool) {
    let chosen = Chosen { palette: palette.to_string(), paper };
    let is_new = LOOK.with_borrow_mut(|look| match look {
        Some(look) => {
            look.chosen = chosen.clone();
            false
        }
        None => {
            let provider = gtk4::CssProvider::new();
            if let Some(display) = gdk::Display::default() {
                // Over what the rest of the styles have by default.
                let priority = gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1;
                gtk4::style_context_add_provider_for_display(&display, &provider, priority);
            }
            *look = Some(Look { provider, chosen: chosen.clone() });
            true
        }
    });
    if is_new {
        let style = adw::StyleManager::default();
        style.connect_dark_notify(|_| update());
        style.connect_accent_color_rgba_notify(|_| update());
    }
    update();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Rgb) -> f64 {
        let linear = |value: f64| {
            let value = value / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        let [red, green, blue] = channels(color).map(linear);
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn everything_can_be_read() {
        for palette in PALETTES {
            for colors in [palette.light, palette.dark] {
                for colors in [colors, colors.on_paper()] {
                    for below in [colors.window, colors.view, colors.header, colors.sidebar, colors.dialog] {
                        assert!(contrast(colors.text, below) >= 6.0, "{} on {below:06x}", palette.name);
                    }
                    // That of GNOME has 3.8.
                    assert!(contrast(colors.on_accent, colors.accent) >= 3.4, "{}", palette.name);
                }
            }
        }
    }

    #[test]
    fn paper_has_less_blue() {
        assert_eq!(on_paper(WHITE), 0xfff4d6);
        assert_eq!(on_paper(0), 0);
    }

    #[test]
    fn the_paper_is_even() {
        let relief = relief();
        assert!((relief.iter().sum::<f64>() / relief.len() as f64).abs() < 0.01);
        assert!(relief.iter().any(|shade| *shade > 0.5) && relief.iter().any(|shade| *shade < -0.5));
    }
}
