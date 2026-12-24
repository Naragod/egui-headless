//! Start-up settings: defaults, then what the app's code sets, then the environment.

use crate::protocol::{SIZE_ENV, SURFACE_ENV, Surface};
use crate::surface;
use std::net::SocketAddr;

/// Points to pixels, like `2` for a Retina screen.
pub const PIXELS_PER_POINT_ENV: &str = "EGUI_HEADLESS_PIXELS_PER_POINT";
/// Where the server listens, like `127.0.0.1:7878`. Loopback only.
pub const ADDR_ENV: &str = "EGUI_HEADLESS_ADDR";
/// The token every request must carry.
pub const TOKEN_ENV: &str = "EGUI_HEADLESS_TOKEN";
/// The host's light or dark mode as the app sees it: `light` or `dark`.
pub const THEME_ENV: &str = "EGUI_HEADLESS_THEME";

/// `none` runs a phone or tablet with no bars and no keyboard.
pub const BARS_ENV: &str = "EGUI_HEADLESS_BARS";

/// The largest side, in points, a window may have.
const MAX_SIDE: f32 = 16_384.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Window size in points.
    pub size: egui::Vec2,
    /// The smallest window the app allows, in points, as a window manager keeps it.
    pub min_size: Option<egui::Vec2>,
    /// The largest window the app allows, in points.
    pub max_size: Option<egui::Vec2>,
    pub pixels_per_point: f32,
    /// Where the server listens. A non-loopback address refuses to start.
    pub addr: SocketAddr,
    /// The token every request must carry. `None` draws a random one at start.
    pub token: Option<String>,
    /// The host's light or dark mode, for an app that follows the system theme. `None` tells
    /// the app nothing, and egui then picks dark.
    pub system_theme: Option<egui::Theme>,
    /// What the run tests. A phone or tablet sets its own size and scale over the ones here,
    /// and the app's smallest and largest window no longer count. `None` is this machine.
    pub surface: Option<Surface>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            size: egui::vec2(1280.0, 800.0),
            min_size: None,
            max_size: None,
            pixels_per_point: 1.0,
            addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            token: None,
            system_theme: None,
            surface: None,
        }
    }
}

impl Options {
    /// These options with every `EGUI_HEADLESS_*` setting that `var` finds laid over them.
    pub(crate) fn with_env(mut self, var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        if let Some(v) = var(SURFACE_ENV) {
            self.surface = Some(v.parse().map_err(|e| format!("{SURFACE_ENV}={v}: {e}"))?);
        }
        self = self.on_its_screen();
        if let Some(v) = var(SIZE_ENV) {
            self.size = parse_size(&v).map_err(|e| format!("{SIZE_ENV}={v}: {e}"))?;
        }
        if let Some(v) = var(PIXELS_PER_POINT_ENV) {
            self.pixels_per_point = parse_pixels_per_point(&v)
                .map_err(|e| format!("{PIXELS_PER_POINT_ENV}={v}: {e}"))?;
        }
        if let Some(v) = var(ADDR_ENV) {
            self.addr = v
                .parse()
                .map_err(|_| format!("{ADDR_ENV}={v}: expected an address like 127.0.0.1:7878"))?;
        }
        if let Some(v) = var(TOKEN_ENV) {
            self.token = Some(v).filter(|t| !t.is_empty());
        }
        if let Some(v) = var(THEME_ENV) {
            self.system_theme = Some(parse_theme(&v).map_err(|e| format!("{THEME_ENV}={v}: {e}"))?);
        }
        self.check()?;
        Ok(self)
    }

    /// These options on the surface's own screen, when it has one.
    fn on_its_screen(self) -> Self {
        match surface::screen(self.surface) {
            None => self,
            Some(screen) => Self {
                size: screen.size,
                pixels_per_point: screen.pixels_per_point,
                min_size: None,
                max_size: None,
                ..self
            },
        }
    }

    /// The same checks the environment's values get, for what the app's code set.
    fn check(&self) -> Result<(), String> {
        check_size(self.size.x, self.size.y).map_err(|e| format!("size: {e}"))?;
        check_pixels_per_point(self.pixels_per_point)
            .map_err(|e| format!("pixels_per_point: {e}"))?;
        if self.token.as_deref() == Some("") {
            return Err("token: must not be empty; leave it None to draw a random one".into());
        }
        Ok(())
    }
}

/// Whether a phone or tablet run has its bars and keyboard.
pub(crate) fn bars_shown(var: impl Fn(&str) -> Option<String>) -> Result<bool, String> {
    match var(BARS_ENV).as_deref() {
        None | Some("") => Ok(true),
        Some("none") => Ok(false),
        Some(v) => Err(format!("{BARS_ENV}={v}: expected none")),
    }
}

/// `1280x800` as points.
pub(crate) fn parse_size(text: &str) -> Result<egui::Vec2, String> {
    let bad = || "expected WIDTHxHEIGHT in points, like 1280x800".to_owned();
    let (w, h) = text.trim().split_once(['x', 'X']).ok_or_else(bad)?;
    let (w, h): (f32, f32) = (
        w.trim().parse().map_err(|_| bad())?,
        h.trim().parse().map_err(|_| bad())?,
    );
    check_size(w, h)?;
    Ok(egui::vec2(w, h))
}

pub(crate) fn check_size(width: f32, height: f32) -> Result<(), String> {
    let fits = |v: f32| (1.0..=MAX_SIDE).contains(&v);
    if !fits(width) || !fits(height) {
        return Err(format!(
            "each side must be 1 to {MAX_SIDE} points; got {width}x{height}"
        ));
    }
    Ok(())
}

fn parse_pixels_per_point(text: &str) -> Result<f32, String> {
    let ppp: f32 = text
        .trim()
        .parse()
        .map_err(|_| "expected a number like 1 or 2".to_owned())?;
    check_pixels_per_point(ppp)?;
    Ok(ppp)
}

fn check_pixels_per_point(ppp: f32) -> Result<(), String> {
    if !(0.25..=8.0).contains(&ppp) {
        return Err(format!("must be 0.25 to 8; got {ppp}"));
    }
    Ok(())
}

fn parse_theme(text: &str) -> Result<egui::Theme, String> {
    match text.trim().to_lowercase().as_str() {
        "light" => Ok(egui::Theme::Light),
        "dark" => Ok(egui::Theme::Dark),
        _ => Err("expected light or dark".into()),
    }
}

/// 128 bits from the system's random source, as hex.
pub(crate) fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random source for the token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn defaults_hold_with_no_environment() {
        assert_eq!(
            Options::default().with_env(env(&[])),
            Ok(Options::default())
        );
    }

    #[test]
    fn the_environment_wins_over_code() {
        let code = Options {
            size: egui::vec2(400.0, 300.0),
            ..Options::default()
        };
        let got = code
            .with_env(env(&[
                (SIZE_ENV, "900x600"),
                (PIXELS_PER_POINT_ENV, "2"),
                (ADDR_ENV, "127.0.0.1:7878"),
                (TOKEN_ENV, "abc"),
            ]))
            .expect("valid");
        assert_eq!(got.size, egui::vec2(900.0, 600.0));
        assert_eq!(got.pixels_per_point, 2.0);
        assert_eq!(got.addr.to_string(), "127.0.0.1:7878");
        assert_eq!(got.token.as_deref(), Some("abc"));
    }

    /// An app with a desktop window: its size, scale, and limits.
    fn desktop() -> Options {
        Options {
            size: egui::vec2(1400.0, 900.0),
            pixels_per_point: 2.0,
            min_size: Some(egui::vec2(900.0, 600.0)),
            max_size: Some(egui::vec2(2000.0, 1500.0)),
            ..Options::default()
        }
    }

    #[test]
    fn a_phone_or_tablet_sets_its_screen_over_the_apps_own() {
        for (name, pixels) in [("phone", [1080.0, 2340.0]), ("tablet", [1600.0, 2560.0])] {
            let got = desktop()
                .with_env(env(&[(SURFACE_ENV, name)]))
                .expect("valid");
            let px = got.size * got.pixels_per_point;
            assert_eq!([px.x.round(), px.y.round()], pixels, "{name}");
            assert_eq!((got.min_size, got.max_size), (None, None), "{name}");
        }
    }

    #[test]
    fn a_surface_set_in_code_counts_too() {
        let code = Options {
            surface: Some(Surface::Phone),
            ..desktop()
        };
        let got = code.with_env(env(&[])).expect("valid");
        assert_eq!(got.size, egui::vec2(360.0, 780.0));
    }

    #[test]
    fn size_and_scale_settings_win_over_the_surface() {
        let got = desktop()
            .with_env(env(&[
                (SURFACE_ENV, "phone"),
                (SIZE_ENV, "412x915"),
                (PIXELS_PER_POINT_ENV, "2.5"),
            ]))
            .expect("valid");
        assert_eq!(got.size, egui::vec2(412.0, 915.0));
        assert_eq!(got.pixels_per_point, 2.5);
    }

    #[test]
    fn a_mac_or_windows_surface_keeps_the_apps_window() {
        for (name, surface) in [("mac", Surface::Mac), ("windows", Surface::Windows)] {
            let got = desktop()
                .with_env(env(&[(SURFACE_ENV, name)]))
                .expect("valid");
            let want = Options {
                surface: Some(surface),
                ..desktop()
            };
            assert_eq!(got, want);
        }
    }

    #[test]
    fn an_unknown_surface_lists_the_names() {
        let err = Options::default()
            .with_env(env(&[(SURFACE_ENV, "watch")]))
            .expect_err("unknown");
        assert_eq!(
            err,
            "EGUI_HEADLESS_SURFACE=watch: expected mac, windows, phone, or tablet"
        );
    }

    #[test]
    fn a_bad_value_names_the_variable() {
        let err = Options::default()
            .with_env(env(&[(SIZE_ENV, "big")]))
            .expect_err("bad size");
        assert!(err.starts_with("EGUI_HEADLESS_SIZE=big"), "{err}");
        assert!(
            Options::default()
                .with_env(env(&[(PIXELS_PER_POINT_ENV, "0")]))
                .is_err()
        );
        assert!(
            Options::default()
                .with_env(env(&[(ADDR_ENV, "localhost")]))
                .is_err()
        );
    }

    #[test]
    fn sizes_parse_and_refuse_nonsense() {
        assert_eq!(parse_size("1280x800"), Ok(egui::vec2(1280.0, 800.0)));
        assert_eq!(parse_size(" 640 X 480 "), Ok(egui::vec2(640.0, 480.0)));
        assert!(parse_size("0x800").is_err());
        assert!(parse_size("1280").is_err());
        assert!(parse_size("99999x10").is_err());
    }

    #[test]
    fn settings_from_code_get_the_same_checks() {
        let tiny = Options {
            size: egui::vec2(0.0, 0.0),
            ..Options::default()
        };
        assert!(
            tiny.with_env(env(&[]))
                .expect_err("zero size")
                .starts_with("size")
        );
        let flat = Options {
            pixels_per_point: 0.0,
            ..Options::default()
        };
        assert!(flat.with_env(env(&[])).is_err());
        let empty = Options {
            token: Some(String::new()),
            ..Options::default()
        };
        assert!(
            empty
                .with_env(env(&[]))
                .expect_err("empty token")
                .contains("token")
        );
    }

    #[test]
    fn the_theme_reads_light_or_dark() {
        let got = Options::default()
            .with_env(env(&[(THEME_ENV, "Light")]))
            .expect("valid");
        assert_eq!(got.system_theme, Some(egui::Theme::Light));
        assert!(
            Options::default()
                .with_env(env(&[(THEME_ENV, "sepia")]))
                .is_err()
        );
    }

    #[test]
    fn the_bars_show_unless_the_setting_says_none() {
        let shown = |v: &'static str| bars_shown(env(&[(BARS_ENV, v)]));
        assert_eq!(bars_shown(env(&[])), Ok(true));
        assert_eq!([shown(""), shown("none")], [Ok(true), Ok(false)]);
        assert_eq!(
            shown("off"),
            Err("EGUI_HEADLESS_BARS=off: expected none".into())
        );
    }

    #[test]
    fn tokens_are_long_and_fresh() {
        let (a, b) = (
            random_token().expect("random"),
            random_token().expect("random"),
        );
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
