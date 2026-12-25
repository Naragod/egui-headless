//! The wire between an app running off screen and the agent side.
//!
//! One loopback TCP connection carries newline-delimited JSON. Each line from the agent side
//! is an [`Envelope`]; each line back is a [`Reply`] with the same `id`. The app writes a
//! [`Ready`] record to the file named in [`READY_ENV`] once its port is open.

use serde::{Deserialize, Serialize};

/// Set to `1` to start an app off screen through `egui_headless::app(..).run()`.
pub const HEADLESS_ENV: &str = "EGUI_HEADLESS";
/// The file the app writes its [`Ready`] record to.
pub const READY_ENV: &str = "EGUI_HEADLESS_READY";
/// Window size in points, `WIDTHxHEIGHT`.
pub const SIZE_ENV: &str = "EGUI_HEADLESS_SIZE";
/// The system and screen a run tests, by a [`Surface`]'s name.
pub const SURFACE_ENV: &str = "EGUI_HEADLESS_SURFACE";
/// Points to pixels, like `2` for a Retina screen.
pub const PIXELS_PER_POINT_ENV: &str = "EGUI_HEADLESS_PIXELS_PER_POINT";
/// The host's light or dark mode as the app sees it: `light` or `dark`.
pub const THEME_ENV: &str = "EGUI_HEADLESS_THEME";
/// The wire version in [`Ready::egui_headless`]; a mismatch refuses to attach.
pub const PROTOCOL_VERSION: u32 = 1;

/// What the app writes to the ready file once its port is open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub egui_headless: u32,
    pub addr: String,
    pub token: String,
    pub pid: u32,
    pub app: String,
}

/// What a run tests: its system, its screen, and what points at it. A phone or tablet has a
/// finger, a Mac a mouse, and Windows both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    Mac,
    Windows,
    Phone,
    Tablet,
}

impl Surface {
    const ALL: [Self; 4] = [Self::Mac, Self::Windows, Self::Phone, Self::Tablet];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Windows => "windows",
            Self::Phone => "phone",
            Self::Tablet => "tablet",
        }
    }
}

impl std::str::FromStr for Surface {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let name = text.trim().to_lowercase();
        Self::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .ok_or_else(|| "expected mac, windows, phone, or tablet".to_owned())
    }
}

/// One request line.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Envelope {
    pub token: String,
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

/// Parses through a [`serde_json::Value`] first. `flatten` and the `op` tag make serde buffer
/// each field, and an app whose build turns on serde_json's `arbitrary_precision` buffers a
/// decimal like `80.5` as a map that no `f32` accepts. Read as a `Value` and written back in
/// its shortest form, a decimal reaches serde as a plain float with the feature on or off.
impl<'de> Deserialize<'de> for Envelope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            token: String,
            id: u64,
            #[serde(flatten)]
            request: Request,
        }
        let mut value = serde_json::Value::deserialize(deserializer)?;
        if let serde_json::Value::Object(fields) = &mut value {
            // An app command's args reach the app as sent, every digit kept.
            fields
                .iter_mut()
                .filter(|(name, _)| *name != "args")
                .for_each(|(_, field)| shortest_decimals(field));
        }
        let Wire { token, id, request } =
            serde_json::from_value(value).map_err(serde::de::Error::custom)?;
        Ok(Self { token, id, request })
    }
}

/// Rewrites every decimal in `value` as the shortest text of its `f64`, the form serde_json
/// hands on as a float. Whole numbers stay as they are, so a large `id` loses no digits.
fn shortest_decimals(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Number(n) if !n.is_u64() && !n.is_i64() => {
            if let Some(short) = n.as_f64().and_then(serde_json::Number::from_f64) {
                *n = short;
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(shortest_decimals),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(shortest_decimals),
        _ => {}
    }
}

/// What an action hands back after it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Observe {
    /// A one-line status: the scene number and settled or moving.
    None,
    /// Widgets that changed since the last read, keyed by ref.
    #[default]
    Diff,
    /// The whole scene in the default format.
    Scene,
}

/// The scene text formats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// One line per visual row, cells left to right. The default.
    #[default]
    Rows,
    /// One tab-separated line per widget with its full box.
    Table,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    #[default]
    Note,
    Warn,
    Error,
}

/// What an action points at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A ref from the last scene, like `wq3k7am`.
    Ref(String),
    /// A point in points from the window's top left.
    Point([f32; 2]),
    /// The one control with this name, as a row quotes it: a click, tap, hold, hover, or typed
    /// text finds it on the current frame, and is refused when none or several fit.
    Named {
        name: String,
        /// Only one of this role, like `button`.
        #[serde(default)]
        role: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers {
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    /// Command on macOS, Ctrl elsewhere.
    #[serde(default)]
    pub command: bool,
}

/// How long a read waits for the screen to settle when the request names no `max_ms`.
pub const DEFAULT_MAX_MS: u64 = 1500;
/// The longest `max_ms` a request may ask for; past it the request is refused as `BadRequest`.
pub const MAX_WAIT_MS: u64 = 60_000;
/// The most targets one `HoverMany` may hover: each waits out a tooltip, so the call stays
/// within a few minutes.
pub const MAX_HOVERS: usize = 60;

/// How long a `Hold` that names no `ms` lasts: past egui's long press, 800 ms.
pub const DEFAULT_HOLD_MS: u64 = 1000;
/// The least and the most one `Pinch` may zoom by.
pub const PINCH_SCALES: std::ops::RangeInclusive<f32> = 0.1..=10.0;
/// The longest a `Hold` may last.
pub const MAX_HOLD_MS: u64 = 10_000;

/// How long a swipe that names no `max_ms` waits for the screen to settle: a list coasts for
/// up to about 4 s after a flick.
pub const DEFAULT_SWIPE_MAX_MS: u64 = 5000;

fn default_swipe_max_ms() -> u64 {
    DEFAULT_SWIPE_MAX_MS
}

fn default_max_ms() -> u64 {
    DEFAULT_MAX_MS
}

fn default_hold_ms() -> u64 {
    DEFAULT_HOLD_MS
}

/// What a `Reveal` readies a control for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevealFor {
    /// A click, a tap, or a hold.
    #[default]
    Press,
    Hover,
    /// Typed text: a field alone has the name.
    Type,
}

/// Every request the app answers.
///
/// `Reply::text` is what an agent reads. `Reply::data` carries the structured part:
/// - `Info`: `{"app": "todo", "protocol": 1, "commands": [{"name": "seed", "help": "..."}],
///   "surface": "phone"}`, the surface null when the run named none
/// - `Command`: `{"result": <what the command returned>}`
/// - `Screenshot` with no `path`: `{"png_base64": "..."}`; with a path: `{"path": "..."}`; both
///   add `"settled"` and `"after_scene"`, the number of the last scene read before the picture
/// - `SaveScene` adds `"path"` to what a read carries
/// - `UiBlocked` errors: `{"request": "dropped" | "running", "last_scene": 4}`
/// - `Log`: `{"records": [{"seq": 3, "kind": "panic", "text": "..."}], "next": 4}`
/// - `Hold` with a `path` adds `"path"` to what an action carries
/// - `Reveal` adds `"ref"` to what a read carries
/// - Actions and reads: `{"scene": 12, "settled": true}`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// App name, protocol version, the commands it offers.
    Info,
    /// Read the screen, after it settles or `max_ms` passes.
    Scene {
        #[serde(default)]
        format: Format,
        /// Only this widget and what it holds.
        #[serde(default)]
        root: Option<String>,
        /// Only what lies inside `[x, y, w, h]`.
        #[serde(default)]
        region: Option<[f32; 4]>,
        #[serde(default)]
        min_severity: Severity,
        /// Long words print whole rather than cut at 100 characters.
        #[serde(default)]
        full: bool,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Save the whole scene at `path` as JSON for a script, hidden widgets and whole words
    /// included. The next diff runs from where it would have without the save.
    SaveScene {
        path: String,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// The left and right edges the shown widgets and outlined boxes share, and the edges a
    /// few points off one.
    Edges {
        /// Only this widget and what it holds.
        #[serde(default)]
        root: Option<String>,
        /// Only what lies inside `[x, y, w, h]`.
        #[serde(default)]
        region: Option<[f32; 4]>,
    },
    /// The scene rows that hold `text`, hidden widgets included and marked.
    Find {
        text: String,
        /// Long words print whole rather than cut at 100 characters.
        #[serde(default)]
        full: bool,
    },
    Click {
        target: Target,
        #[serde(default)]
        button: ClickButton,
        #[serde(default)]
        modifiers: Modifiers,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// A finger down on the target for a moment, then up. No pointer stays behind.
    Tap {
        target: Target,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// A finger held still on the target for `ms`, then up: a long press, or a look at what
    /// shows under a finger. The reply says what changed while it was held, then after.
    Hold {
        target: Target,
        #[serde(default = "default_hold_ms")]
        ms: u64,
        /// Save a PNG here of the screen right before the lift.
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    Hover {
        target: Target,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Hover each target in turn, waiting out the tooltip delay at each, `max_ms` at most, and
    /// list what each shows: its tooltip, or `tooltip: none`, and the flags its hover raised.
    HoverMany {
        targets: Vec<Target>,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// A finger down on `from`, moved in a straight line over about 200 ms, then up. Give `to`
    /// or `delta`, not both. It lifts moving, so a list coasts on; with `rest` it stands still
    /// first and nothing coasts.
    Swipe {
        from: Target,
        #[serde(default)]
        to: Option<Target>,
        /// How far the finger moves in points; negative `dy` travels down a list.
        #[serde(default)]
        delta: Option<[f32; 2]>,
        #[serde(default)]
        rest: bool,
        /// As on `Drag`, the finger down at each stop. Takes `rest`, since each stop is one.
        #[serde(default)]
        frames_at: Vec<f32>,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_swipe_max_ms")]
        max_ms: u64,
    },
    /// Two fingers down around the target, moved apart or together so the zoom they make comes
    /// to `scale`, then up: above 1 spreads, below 1 closes.
    Pinch {
        target: Target,
        scale: f32,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Click the target to focus it, or tap it where a finger points, move the caret to the
    /// end of what it holds, then type. The text always lands after the field's existing
    /// text, however soon it follows a click.
    TypeText {
        target: Target,
        text: String,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// A key name as egui spells it: `Enter`, `Escape`, `A`, `ArrowDown`.
    PressKey {
        key: String,
        #[serde(default)]
        modifiers: Modifiers,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Wheel at the target; negative `dy` travels down a list.
    Scroll {
        target: Target,
        delta: [f32; 2],
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    Drag {
        from: Target,
        to: Target,
        /// Fractions of the way, each between 0 and 1, where the drag stops with the button
        /// down so the reply can say what the screen shows there, like `[0.5]`.
        #[serde(default)]
        frames_at: Vec<f32>,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Drop files on the window, at a point or its center.
    DropFiles {
        paths: Vec<String>,
        #[serde(default)]
        at: Option<[f32; 2]>,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// What a paste reads. The Mac's own clipboard is never touched.
    SetClipboard { text: String },
    /// Window size in points.
    Resize {
        width: f32,
        height: f32,
        #[serde(default)]
        observe: Observe,
    },
    /// Save a PNG at `path`, or return it as base64 in `data` when `path` is absent.
    Screenshot {
        #[serde(default)]
        path: Option<String>,
        /// Only what lies inside `[x, y, w, h]`, in points.
        #[serde(default)]
        region: Option<[f32; 4]>,
        /// Pixels scaled by this, like `0.5` for half the width and height. Default 1.
        #[serde(default)]
        scale: Option<f32>,
    },
    /// What changed since the last read, after the screen settles or `max_ms` passes. The next
    /// diff runs from here.
    Changes {
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Frames until a shown widget's words or name hold `text`, or `max_ms` passes. The reply
    /// is the rows that hold it; with `observe` as `none`, a status, and the next diff still
    /// runs from the last read; as `scene`, the whole screen.
    WaitFor {
        text: String,
        /// Only a widget of this role, like `button` or `window`.
        #[serde(default)]
        role: Option<String>,
        /// Only a widget whose shown middle lies inside `[x, y, w, h]`.
        #[serde(default)]
        region: Option<[f32; 4]>,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Frames until the screen settles with no widget, scrolled out ones too, whose words or
    /// value hold `text`, or `max_ms` passes. The reply names each list with rows not laid out.
    WaitGone {
        text: String,
        /// Only a widget of this role, so words left in a field can stay.
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Scroll the lists round the one control with this very name until `act` on it would land,
    /// looking down lists that lay out the rows in view alone too. The reply names its ref. For
    /// a run of saved steps, which cannot know how much of a list each screen shows.
    Reveal {
        name: String,
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        act: RevealFor,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Run an app command the app registered with `.command(..)`.
    Command {
        name: String,
        #[serde(default)]
        args: serde_json::Value,
        #[serde(default)]
        observe: Observe,
        #[serde(default = "default_max_ms")]
        max_ms: u64,
    },
    /// Panics, viewport commands, opened links, copied text, since a sequence number.
    Log {
        #[serde(default)]
        since: u64,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickButton {
    #[default]
    Primary,
    Secondary,
    Middle,
}

/// Why a request failed, for an agent to branch on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    BadToken,
    BadRequest,
    /// The ref names nothing in the current frame; `text` lists refs with the same words.
    RefGone,
    /// The app's own code held the UI thread for 2 s while the request waited: a modal dialog
    /// or a long task. `data.request` says whether the request was dropped unrun or is running.
    UiBlocked,
    UnknownCommand,
    CommandFailed,
    Timeout,
    Io,
}

/// One reply line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub id: u64,
    pub ok: bool,
    /// What the agent reads: a scene, a diff, a status line, or an error in words.
    pub text: String,
    /// Structured extras: command results, a base64 picture, log records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorKind>,
}

impl Reply {
    pub fn ok(id: u64, text: impl Into<String>) -> Self {
        Self {
            id,
            ok: true,
            text: text.into(),
            data: None,
            error: None,
        }
    }

    pub fn err(id: u64, kind: ErrorKind, text: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            text: text.into(),
            data: None,
            error: Some(kind),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_round_trips_through_json() {
        let env = Envelope {
            token: "t".into(),
            id: 7,
            request: Request::Click {
                target: Target::Ref("wq3k7a".into()),
                button: ClickButton::Primary,
                modifiers: Modifiers::default(),
                observe: Observe::Diff,
                max_ms: 1500,
            },
        };
        let line = serde_json::to_string(&env).expect("serialize");
        assert!(line.contains(r#""op":"click""#), "{line}");
        assert_eq!(serde_json::from_str::<Envelope>(&line).expect("parse"), env);
    }

    fn parse(rest: &str) -> Request {
        let line = format!(r#"{{"token":"t","id":1,{rest}}}"#);
        serde_json::from_str::<Envelope>(&line)
            .unwrap_or_else(|e| panic!("{line}: {e}"))
            .request
    }

    // An app whose build turns on serde_json's `arbitrary_precision` hands serde a decimal as a
    // map; every float on the wire must parse all the same. `tests/arbitrary_precision.rs` runs
    // this test again with that feature on.
    #[test]
    fn every_float_field_takes_a_decimal_point() {
        let point = Target::Point([80.5, 320.25]);
        let click = parse(r#""op":"click","target":{"point":[80.5,320.25]}"#);
        assert!(matches!(click, Request::Click { target, .. } if target == point));
        let tap = parse(r#""op":"tap","target":{"point":[80.5,320.25]}"#);
        assert!(matches!(tap, Request::Tap { target, max_ms: 1500, .. } if target == point));
        let hold = parse(r#""op":"hold","target":{"point":[80.5,320.25]}"#);
        assert!(matches!(hold, Request::Hold { target, ms: 1000, .. } if target == point));
        let hover = parse(r#""op":"hover","target":{"point":[80.5,320.25]}"#);
        assert!(matches!(hover, Request::Hover { target, .. } if target == point));
        let many = parse(r#""op":"hover_many","targets":[{"point":[80.5,320.25]},{"ref":"w1"}]"#);
        assert!(
            matches!(many, Request::HoverMany { targets, max_ms: 1500 } if targets[0] == point)
        );
        let typed = parse(r#""op":"type_text","target":{"point":[80.5,320.25]},"text":"a""#);
        assert!(matches!(typed, Request::TypeText { target, .. } if target == point));
        let scroll =
            parse(r#""op":"scroll","target":{"point":[80.5,320.25]},"delta":[0.5,-1.5e1]"#);
        assert!(
            matches!(scroll, Request::Scroll { target, delta, .. } if target == point && delta == [0.5, -15.0])
        );
        let drag = parse(r#""op":"drag","from":{"point":[80.5,320.25]},"to":{"point":[1.0,2.50]}"#);
        assert!(
            matches!(drag, Request::Drag { from, to, .. } if from == point && to == Target::Point([1.0, 2.5]))
        );
        let swipe = parse(r#""op":"swipe","from":{"point":[80.5,320.25]},"delta":[0.5,-1.5e1]"#);
        assert!(
            matches!(swipe, Request::Swipe { from, delta, max_ms: 5000, .. } if from == point && delta == Some([0.5, -15.0]))
        );
        let pinch = parse(r#""op":"pinch","target":{"point":[80.5,320.25]},"scale":1.5"#);
        assert!(matches!(pinch, Request::Pinch { target, scale: 1.5, .. } if target == point));
        let scene = parse(r#""op":"scene","region":[0.5,1.5,100.25,40.75]"#);
        assert!(
            matches!(scene, Request::Scene { region: Some(r), .. } if r == [0.5, 1.5, 100.25, 40.75])
        );
        let drop = parse(r#""op":"drop_files","paths":[],"at":[10.5,20.5]"#);
        assert!(matches!(drop, Request::DropFiles { at: Some(at), .. } if at == [10.5, 20.5]));
        let resize = parse(r#""op":"resize","width":640.5,"height":480.25"#);
        assert_eq!(
            resize,
            Request::Resize {
                width: 640.5,
                height: 480.25,
                observe: Observe::Diff,
            }
        );
    }

    #[test]
    fn a_wait_takes_an_optional_role_and_region() {
        let plain = parse(r#""op":"wait_for","text":"Saved""#);
        assert!(matches!(
            plain,
            Request::WaitFor {
                role: None,
                region: None,
                ..
            }
        ));
        let narrow = parse(r#""op":"wait_for","text":"Saved","role":"label","region":[0.5,1,2,3]"#);
        assert!(matches!(
            narrow,
            Request::WaitFor { role: Some(r), region: Some(g), .. } if r == "label" && g == [0.5, 1.0, 2.0, 3.0]
        ));
    }

    #[test]
    fn command_args_reach_the_app_as_sent() {
        let sent = r#"{"amount":12.10,"count":3}"#;
        let command = parse(&format!(r#""op":"command","name":"pay","args":{sent}"#));
        let as_sent: serde_json::Value = serde_json::from_str(sent).expect("args");
        assert!(matches!(command, Request::Command { args, .. } if args == as_sent));
    }

    #[test]
    fn a_surface_reads_by_the_name_it_has_on_the_wire() {
        for s in Surface::ALL {
            assert_eq!(s.name().parse(), Ok(s));
            assert_eq!(serde_json::json!(s), s.name());
        }
        let err = "watch".parse::<Surface>().expect_err("unknown");
        assert!(err.contains("mac, windows, phone, or tablet"), "{err}");
    }

    #[test]
    fn defaults_fill_a_short_request() {
        let env: Envelope =
            serde_json::from_str(r#"{"token":"t","id":1,"op":"scene"}"#).expect("parse");
        assert_eq!(
            env.request,
            Request::Scene {
                format: Format::Rows,
                root: None,
                region: None,
                min_severity: Severity::Note,
                full: false,
                max_ms: 1500
            }
        );
    }
}
