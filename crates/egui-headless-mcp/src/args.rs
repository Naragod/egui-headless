//! Tool arguments and their mapping to one wire request each. Pure: no I/O.

use std::collections::BTreeMap;
use std::time::Duration;

use egui_headless::protocol::{
    self as wire, DEFAULT_HOLD_MS, DEFAULT_MAX_MS, DEFAULT_SWIPE_MAX_MS, MAX_WAIT_MS, Request,
    Target,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::apps::Spec;
use crate::logs::Stream;

/// Under the minute after which some clients give up on a call.
const DEFAULT_WAIT_S: u64 = 45;
const MAX_WAIT_S: u64 = 600;

/// A tool argument the agent got wrong, in words it can fix.
#[derive(Debug, PartialEq)]
pub struct ArgError(pub String);

/// Refuses argument names the schema does not list, which parsing would drop in silence:
/// `{"buton": "secondary"}` would click the primary button.
pub fn check_names<'a>(
    tool: &str,
    given: impl Iterator<Item = &'a String>,
    schema: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), ArgError> {
    let known = schema.get("properties").and_then(|p| p.as_object());
    let takes = |name: &str| known.is_some_and(|p| p.contains_key(name));
    let unknown: Vec<&str> = given.map(String::as_str).filter(|n| !takes(n)).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = known
        .into_iter()
        .flatten()
        .map(|(k, _)| k.as_str())
        .collect();
    Err(ArgError(format!(
        "{tool} takes no {}; it takes {}",
        unknown.join(", "),
        names.join(", ")
    )))
}

/// Arguments that become one wire request.
pub trait ToRequest {
    fn request(self) -> Result<Request, ArgError>;
}

/// Which app a tool talks to.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct Pick {
    /// The app's name. Default: the last one still running.
    #[serde(default)]
    pub app: Option<String>,
}

/// What an action points at: a ref from the scene, or a point.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct Spot {
    /// A widget ref from ui_scene or ui_find, like "w3f9ak2".
    #[serde(default, rename = "ref")]
    pub widget: Option<String>,
    /// Points from the window's left edge; use with y when there is no ref.
    #[serde(default)]
    pub x: Option<f32>,
    /// Points from the window's top edge.
    #[serde(default)]
    pub y: Option<f32>,
}

impl Spot {
    fn target(self) -> Result<Target, ArgError> {
        match (self.widget, self.x, self.y) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                Err(ArgError("give ref or x and y, not both".into()))
            }
            (Some(widget), None, None) => Ok(Target::Ref(widget)),
            (None, Some(x), Some(y)) => Ok(Target::Point([x, y])),
            _ => Err(ArgError("give ref, or both x and y".into())),
        }
    }
}

// A target given inline, for tools that take a list or two of them. A plain comment, so the
// tool list carries no description for it: the schema says string or pair.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a target is a ref like \"w3f9ak2\" or a point [x, y]"
)]
pub enum At {
    /// A widget ref, like "w3f9ak2".
    Ref(String),
    /// A point `[x, y]` in points.
    Point([f32; 2]),
}

impl From<At> for Target {
    fn from(at: At) -> Self {
        match at {
            At::Ref(widget) => Target::Ref(widget),
            At::Point(point) => Target::Point(point),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ObserveArg {
    None,
    #[default]
    Diff,
    Scene,
}

impl From<ObserveArg> for wire::Observe {
    fn from(observe: ObserveArg) -> Self {
        match observe {
            ObserveArg::None => wire::Observe::None,
            ObserveArg::Diff => wire::Observe::Diff,
            ObserveArg::Scene => wire::Observe::Scene,
        }
    }
}

/// What an action reads back.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct Then {
    /// Read after acting: none, diff (default; changes since your last read), or scene.
    #[serde(default)]
    pub observe: ObserveArg,
    /// Most ms to wait for the screen to settle. Default 1500, at most 60000.
    #[serde(default)]
    pub max_ms: Option<u64>,
}

impl Then {
    fn parts(&self) -> Result<(wire::Observe, u64), ArgError> {
        Ok((self.observe.into(), max_ms(self.max_ms)?))
    }
}

/// A wait in ms: the default when none is given, refused past the ceiling.
fn max_ms(given: Option<u64>) -> Result<u64, ArgError> {
    max_ms_or(given, DEFAULT_MAX_MS)
}

fn max_ms_or(given: Option<u64>, default: u64) -> Result<u64, ArgError> {
    match given.unwrap_or(default) {
        ms if ms > MAX_WAIT_MS => Err(ArgError(format!(
            "max_ms is at most {MAX_WAIT_MS}; got {ms}"
        ))),
        ms => Ok(ms),
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    Shift,
    Ctrl,
    Alt,
    Command,
}

fn modifiers(list: &[Modifier]) -> wire::Modifiers {
    let has = |m: fn(&Modifier) -> bool| list.iter().any(m);
    wire::Modifiers {
        shift: has(|m| matches!(m, Modifier::Shift)),
        ctrl: has(|m| matches!(m, Modifier::Ctrl)),
        alt: has(|m| matches!(m, Modifier::Alt)),
        command: has(|m| matches!(m, Modifier::Command)),
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ButtonArg {
    #[default]
    Primary,
    Secondary,
    Middle,
}

impl From<ButtonArg> for wire::ClickButton {
    fn from(button: ButtonArg) -> Self {
        match button {
            ButtonArg::Primary => wire::ClickButton::Primary,
            ButtonArg::Secondary => wire::ClickButton::Secondary,
            ButtonArg::Middle => wire::ClickButton::Middle,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FormatArg {
    #[default]
    Rows,
    Table,
}

impl From<FormatArg> for wire::Format {
    fn from(format: FormatArg) -> Self {
        match format {
            FormatArg::Rows => wire::Format::Rows,
            FormatArg::Table => wire::Format::Table,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeverityArg {
    #[default]
    Note,
    Warn,
    Error,
}

impl From<SeverityArg> for wire::Severity {
    fn from(severity: SeverityArg) -> Self {
        match severity {
            SeverityArg::Note => wire::Severity::Note,
            SeverityArg::Warn => wire::Severity::Warn,
            SeverityArg::Error => wire::Severity::Error,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceArg {
    Mac,
    Windows,
    Phone,
    Tablet,
}

impl From<SurfaceArg> for wire::Surface {
    fn from(surface: SurfaceArg) -> Self {
        match surface {
            SurfaceArg::Mac => wire::Surface::Mac,
            SurfaceArg::Windows => wire::Surface::Windows,
            SurfaceArg::Phone => wire::Surface::Phone,
            SurfaceArg::Tablet => wire::Surface::Tablet,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct StartArgs {
    /// Default: cargo's --example, --bin, or -p, else the program.
    #[serde(default)]
    pub app: Option<String>,
    /// Like "cargo".
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// phone, tablet: a finger; mac: a mouse; windows: both. Default this machine.
    #[serde(default)]
    #[schemars(with = "SurfaceArg")]
    pub surface: Option<SurfaceArg>,
    /// [width, height] in points.
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    /// Seconds before "building". Default 45.
    #[serde(default)]
    pub wait_s: Option<u64>,
}

impl StartArgs {
    /// The app's name, how to launch it, and how long to wait for it, capped at 10 minutes.
    pub fn into_launch(self) -> (Option<String>, Spec, Duration) {
        let spec = Spec {
            command: self.command,
            args: self.args,
            cwd: self.cwd,
            env: self.env,
            size: self.size,
            surface: self.surface.map(Into::into),
        };
        let wait_s = self.wait_s.unwrap_or(DEFAULT_WAIT_S).min(MAX_WAIT_S);
        (self.app, spec, Duration::from_secs(wait_s))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AttachArgs {
    #[serde(default)]
    pub app: Option<String>,
    /// The app's EGUI_HEADLESS_READY file.
    pub ready_file: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LogArgs {
    #[serde(flatten)]
    pub pick: Pick,
    /// Default all.
    #[serde(default)]
    pub stream: Stream,
    /// The "next" an earlier read of one stream gave.
    #[serde(default)]
    pub since: Option<u64>,
}

impl LogArgs {
    /// `since` counts bytes in stdout and stderr and records in app, so one number cannot
    /// serve all three.
    pub fn since(&self) -> Result<Option<u64>, ArgError> {
        match (self.stream, self.since) {
            (Stream::All, Some(_)) => Err(ArgError(
                "since needs one stream: stdout, stderr, or app".into(),
            )),
            (_, since) => Ok(since),
        }
    }
}

/// Properties most tools share, described once in the server's instructions instead.
const SHARED: [&str; 8] = [
    "app", "ref", "x", "y", "region", "root", "observe", "max_ms",
];
/// Schema words an agent can do without: the server checks them, or a description says them.
const NOISE: [&str; 7] = [
    "$schema",
    "format",
    "default",
    "minimum",
    "minItems",
    "maxItems",
    "additionalProperties",
];

type Map = serde_json::Map<String, serde_json::Value>;

/// A tool schema cut to what an agent reads: `$defs` inlined, no `null` types, none of
/// [`NOISE`], and a [`SHARED`] property left as a bare name, so its schema can still refuse a
/// misspelt one. Agents read every tool's schema each session.
pub fn slim_schema(value: &mut serde_json::Value) {
    let serde_json::Value::Object(schema) = value else {
        return;
    };
    let defs = schema.remove("$defs");
    slim(schema, defs.as_ref().and_then(|d| d.as_object()));
}

fn slim(node: &mut Map, defs: Option<&Map>) {
    if let Some(serde_json::Value::String(path)) = node.remove("$ref") {
        let def = defs.and_then(|d| d.get(path.trim_start_matches("#/$defs/")));
        for (key, v) in def.and_then(|d| d.as_object()).into_iter().flatten() {
            node.entry(key.clone()).or_insert_with(|| v.clone());
        }
    }
    for key in NOISE {
        node.remove(key);
    }
    if let Some(serde_json::Value::Array(types)) = node.get_mut("type") {
        types.retain(|t| t != "null");
        if let [one] = types.as_slice() {
            let one = one.clone();
            node.insert("type".into(), one);
        }
    }
    if let Some(serde_json::Value::Object(props)) = node.get_mut("properties") {
        for (name, prop) in props.iter_mut() {
            let Some(prop) = prop.as_object_mut() else {
                continue;
            };
            match SHARED.contains(&name.as_str()) {
                true => prop.clear(),
                false => slim(prop, defs),
            }
        }
    }
    if let Some(items) = node.get_mut("items").and_then(|i| i.as_object_mut()) {
        slim(items, defs);
    }
    // A branch of a choice repeats what its property's own description says.
    let branches = node.get_mut("anyOf").and_then(|b| b.as_array_mut());
    for branch in branches
        .into_iter()
        .flatten()
        .filter_map(|b| b.as_object_mut())
    {
        branch.remove("description");
        slim(branch, defs);
    }
}

/// Relative paths resolve against this server's working directory, as the app's may differ.
fn absolute(path: String) -> String {
    std::path::absolute(&path)
        .map(|p| p.display().to_string())
        .unwrap_or(path)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneArgs {
    #[serde(flatten)]
    pub pick: Pick,
    /// table: one line per widget.
    #[serde(default)]
    pub format: FormatArg,
    /// Only this ref and what it holds.
    #[serde(default)]
    pub root: Option<String>,
    /// [x, y, width, height] in points.
    #[serde(default)]
    pub region: Option<[f32; 4]>,
    /// Hide flags below this.
    #[serde(default)]
    pub min_severity: SeverityArg,
    /// Words whole, not cut at 100 characters.
    #[serde(default)]
    pub full: bool,
    /// Most ms to wait for the screen to settle. Default 1500, at most 60000.
    #[serde(default)]
    pub max_ms: Option<u64>,
}

impl ToRequest for SceneArgs {
    fn request(self) -> Result<Request, ArgError> {
        Ok(Request::Scene {
            format: self.format.into(),
            root: self.root,
            region: self.region,
            min_severity: self.min_severity.into(),
            full: self.full,
            max_ms: max_ms(self.max_ms)?,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FindArgs {
    #[serde(flatten)]
    pub pick: Pick,
    /// Case is ignored.
    pub text: String,
    /// Words whole, not cut at 100 characters.
    #[serde(default)]
    pub full: bool,
}

impl ToRequest for FindArgs {
    fn request(self) -> Result<Request, ArgError> {
        Ok(Request::Find {
            text: self.text,
            full: self.full,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EdgesArgs {
    #[serde(flatten)]
    pub pick: Pick,
    /// Only this ref and what it holds.
    #[serde(default)]
    pub root: Option<String>,
    /// [x, y, width, height] in points.
    #[serde(default)]
    pub region: Option<[f32; 4]>,
}

impl ToRequest for EdgesArgs {
    fn request(self) -> Result<Request, ArgError> {
        Ok(Request::Edges {
            root: self.root,
            region: self.region,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScreenshotArgs {
    #[serde(flatten)]
    pub pick: Pick,
    /// Save the PNG here; costs no image tokens.
    #[serde(default)]
    pub path: Option<String>,
    /// Only [x, y, width, height] in points.
    #[serde(default)]
    pub region: Option<[f32; 4]>,
    /// Size times this, like 0.5. Default 1, at most 4.
    #[serde(default)]
    pub scale: Option<f32>,
}

impl ToRequest for ScreenshotArgs {
    fn request(self) -> Result<Request, ArgError> {
        Ok(Request::Screenshot {
            path: self.path.map(absolute),
            region: self.region,
            scale: self.scale,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClickArgs {
    #[serde(flatten)]
    pub pick: Pick,
    #[serde(flatten)]
    pub spot: Spot,
    /// Default primary.
    #[serde(default)]
    pub button: ButtonArg,
    /// command: Cmd on a mac, else Ctrl.
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for ClickArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Click {
            target: self.spot.target()?,
            button: self.button.into(),
            modifiers: modifiers(&self.modifiers),
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TapArgs {
    #[serde(flatten)]
    pub pick: Pick,
    #[serde(flatten)]
    pub spot: Spot,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for TapArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Tap {
            target: self.spot.target()?,
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct HoldArgs {
    #[serde(flatten)]
    pub pick: Pick,
    #[serde(flatten)]
    pub spot: Spot,
    /// Default 1000.
    #[serde(default)]
    pub ms: Option<u64>,
    /// A PNG from before the lift.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for HoldArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Hold {
            target: self.spot.target()?,
            ms: self.ms.unwrap_or(DEFAULT_HOLD_MS),
            path: self.path.map(absolute),
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SwipeArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub from: At,
    #[serde(default)]
    #[schemars(with = "At")]
    pub to: Option<At>,
    #[serde(default)]
    pub dx: f32,
    #[serde(default)]
    pub dy: f32,
    /// Lift at rest: no coast.
    #[serde(default)]
    pub rest: bool,
    // As on ui_drag. The app refuses it without rest, which keeps the tool list short.
    #[serde(default)]
    pub frames_at: Vec<f32>,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for SwipeArgs {
    fn request(self) -> Result<Request, ArgError> {
        let delta = Some([self.dx, self.dy]).filter(|d| *d != [0.0, 0.0]);
        if self.to.is_some() == delta.is_some() {
            return Err(ArgError("give to, or dx and dy, not both".into()));
        }
        Ok(Request::Swipe {
            from: self.from.into(),
            to: self.to.map(Target::from),
            delta,
            rest: self.rest,
            frames_at: self.frames_at,
            observe: self.then.observe.into(),
            max_ms: max_ms_or(self.then.max_ms, DEFAULT_SWIPE_MAX_MS)?,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinchArgs {
    #[serde(flatten)]
    pub pick: Pick,
    #[serde(flatten)]
    pub spot: Spot,
    pub scale: f32,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for PinchArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Pinch {
            target: self.spot.target()?,
            scale: self.scale,
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct HoverArgs {
    #[serde(flatten)]
    pub pick: Pick,
    #[serde(flatten)]
    pub spot: Spot,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for HoverArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Hover {
            target: self.spot.target()?,
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct HoverManyArgs {
    #[serde(flatten)]
    pub pick: Pick,
    // 1 to 60; the refusal names the limit, which keeps the tool list short.
    pub targets: Vec<At>,
    /// Most ms to wait at each for its tooltip. Default 1500, at most 60000.
    #[serde(default)]
    pub max_ms: Option<u64>,
}

impl ToRequest for HoverManyArgs {
    fn request(self) -> Result<Request, ArgError> {
        let count = self.targets.len();
        if count == 0 || count > wire::MAX_HOVERS {
            return Err(ArgError(format!(
                "targets takes 1 to {} refs or points; got {count}",
                wire::MAX_HOVERS
            )));
        }
        Ok(Request::HoverMany {
            targets: self.targets.into_iter().map(Target::from).collect(),
            max_ms: max_ms(self.max_ms)?,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TypeTextArgs {
    #[serde(flatten)]
    pub pick: Pick,
    #[serde(flatten)]
    pub spot: Spot,
    pub text: String,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for TypeTextArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::TypeText {
            target: self.spot.target()?,
            text: self.text,
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PressKeyArgs {
    #[serde(flatten)]
    pub pick: Pick,
    /// As egui names it: Enter, Tab, ArrowDown, A.
    pub key: String,
    /// command: Cmd on a mac, else Ctrl.
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for PressKeyArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::PressKey {
            key: self.key,
            modifiers: modifiers(&self.modifiers),
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScrollArgs {
    #[serde(flatten)]
    pub pick: Pick,
    #[serde(flatten)]
    pub spot: Spot,
    #[serde(default)]
    pub dx: f32,
    #[serde(default)]
    pub dy: f32,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for ScrollArgs {
    fn request(self) -> Result<Request, ArgError> {
        if self.dx == 0.0 && self.dy == 0.0 {
            return Err(ArgError("give dx or dy; a scroll of 0 does nothing".into()));
        }
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Scroll {
            target: self.spot.target()?,
            delta: [self.dx, self.dy],
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DragArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub from: At,
    pub to: At,
    /// Like [0.5]: pause there for a diff.
    #[serde(default)]
    pub frames_at: Vec<f32>,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for DragArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Drag {
            from: self.from.into(),
            to: self.to.into(),
            frames_at: self.frames_at,
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ResizeArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub width: f32,
    pub height: f32,
}

impl ToRequest for ResizeArgs {
    fn request(self) -> Result<Request, ArgError> {
        Ok(Request::Resize {
            width: self.width,
            height: self.height,
            observe: wire::Observe::Diff,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WaitForArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub text: String,
    /// Like button or window.
    #[serde(default)]
    pub role: Option<String>,
    /// [x, y, width, height] in points.
    #[serde(default)]
    pub region: Option<[f32; 4]>,
    #[serde(default)]
    pub max_ms: Option<u64>,
}

impl ToRequest for WaitForArgs {
    fn request(self) -> Result<Request, ArgError> {
        Ok(Request::WaitFor {
            text: self.text,
            role: self.role,
            region: self.region,
            observe: wire::Observe::Diff,
            max_ms: max_ms(self.max_ms)?,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DropFilesArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub paths: Vec<String>,
    /// [x, y]. Default the center.
    #[serde(default)]
    pub at: Option<[f32; 2]>,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for DropFilesArgs {
    fn request(self) -> Result<Request, ArgError> {
        if self.paths.is_empty() {
            return Err(ArgError("paths is empty; give at least one file".into()));
        }
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::DropFiles {
            paths: self.paths.into_iter().map(absolute).collect(),
            at: self.at,
            observe,
            max_ms,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetClipboardArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub text: String,
}

impl ToRequest for SetClipboardArgs {
    fn request(self) -> Result<Request, ArgError> {
        Ok(Request::SetClipboard { text: self.text })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CommandArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub name: String,
    #[serde(default)]
    pub args: serde_json::Value,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for CommandArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Command {
            name: self.name,
            args: self.args,
            observe,
            max_ms,
        })
    }
}

// One step of ui_batch: a tool name and that tool's arguments, side by side.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Step {
    /// An act tool, like ui_click; the step's other keys are its arguments.
    pub tool: String,
    #[serde(flatten)]
    pub args: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BatchArgs {
    #[serde(flatten)]
    pub pick: Pick,
    pub steps: Vec<Step>,
    #[serde(flatten)]
    pub then: Then,
}

/// The batch's requests. Every step but the last reads nothing back; the last reads what the
/// batch asks for, so one call returns one observation. A wait's own reply is the rows it
/// found, which would drop what the steps before it changed, so even a last one reads nothing.
pub fn batch_requests(batch: BatchArgs) -> Result<Vec<Request>, ArgError> {
    if batch.steps.is_empty() {
        return Err(ArgError("steps is empty".into()));
    }
    let last = batch.steps.len() - 1;
    batch
        .steps
        .into_iter()
        .enumerate()
        .map(|(i, step)| {
            let observe = match i == last {
                true => batch.then.observe,
                false => ObserveArg::None,
            };
            step_request(step, observe, batch.then.max_ms)
                .map(|request| quiet(request, i == last))
                .map_err(|ArgError(why)| ArgError(format!("step {}: {why}; no step ran", i + 1)))
        })
        .collect()
}

/// The request with no read of its own, for the two acts whose tools take no `observe`.
fn quiet(mut request: Request, last: bool) -> Request {
    match &mut request {
        Request::WaitFor { observe, .. } => *observe = wire::Observe::None,
        Request::Resize { observe, .. } if !last => *observe = wire::Observe::None,
        _ => {}
    }
    request
}

/// The read that shows what a batch's steps changed, as its `observe` asks, when its last
/// step gave none. It waits the default time whatever the batch's own `max_ms`.
pub fn batch_read(batch: &BatchArgs) -> Option<Request> {
    match batch.then.observe {
        ObserveArg::None => None,
        ObserveArg::Diff => Some(Request::Changes {
            max_ms: DEFAULT_MAX_MS,
        }),
        ObserveArg::Scene => Some(Request::Scene {
            format: wire::Format::Rows,
            root: None,
            region: None,
            min_severity: wire::Severity::Note,
            full: false,
            max_ms: DEFAULT_MAX_MS,
        }),
    }
}

fn step_request(step: Step, observe: ObserveArg, max_ms: Option<u64>) -> Result<Request, ArgError> {
    if let Some(name) = ["app", "observe"]
        .iter()
        .find(|n| step.args.contains_key(**n))
    {
        return Err(ArgError(format!(
            "{name} belongs on the batch, not on a step"
        )));
    }
    match step.tool.as_str() {
        "ui_click" => parse_step::<ClickArgs>(step, observe, max_ms),
        "ui_tap" => parse_step::<TapArgs>(step, observe, max_ms),
        "ui_hold" => parse_step::<HoldArgs>(step, observe, max_ms),
        "ui_swipe" => parse_step::<SwipeArgs>(step, observe, max_ms),
        "ui_pinch" => parse_step::<PinchArgs>(step, observe, max_ms),
        "ui_hover" => parse_step::<HoverArgs>(step, observe, max_ms),
        "ui_type_text" => parse_step::<TypeTextArgs>(step, observe, max_ms),
        "ui_press_key" => parse_step::<PressKeyArgs>(step, observe, max_ms),
        "ui_scroll" => parse_step::<ScrollArgs>(step, observe, max_ms),
        "ui_drag" => parse_step::<DragArgs>(step, observe, max_ms),
        "ui_resize" => parse_step::<ResizeArgs>(step, observe, max_ms),
        "ui_wait_for" => parse_step::<WaitForArgs>(step, observe, max_ms),
        "ui_drop_files" => parse_step::<DropFilesArgs>(step, observe, max_ms),
        "ui_set_clipboard" => parse_step::<SetClipboardArgs>(step, observe, max_ms),
        other => Err(ArgError(format!(
            "{other} cannot run in a batch; use an act tool like ui_click"
        ))),
    }
}

/// One step as tool `T`, with the batch's observe and its max_ms unless the step names one.
fn parse_step<T: ToRequest + serde::de::DeserializeOwned + JsonSchema + 'static>(
    step: Step,
    observe: ObserveArg,
    max_ms: Option<u64>,
) -> Result<Request, ArgError> {
    let schema = rmcp::handler::server::common::schema_for_type::<T>();
    check_names(&step.tool, step.args.keys(), &schema)?;
    let mut args = step.args;
    args.insert("observe".into(), observe_name(observe).into());
    if let Some(ms) = max_ms {
        args.entry("max_ms").or_insert(ms.into());
    }
    parse::<T>(serde_json::Value::Object(args))
}

fn observe_name(observe: ObserveArg) -> &'static str {
    match observe {
        ObserveArg::None => "none",
        ObserveArg::Diff => "diff",
        ObserveArg::Scene => "scene",
    }
}

fn parse<T: ToRequest + serde::de::DeserializeOwned>(
    args: serde_json::Value,
) -> Result<Request, ArgError> {
    serde_json::from_value::<T>(args)
        .map_err(|e| ArgError(e.to_string()))?
        .request()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wire::{ClickButton, Format, Modifiers, Observe, Severity, Surface};

    /// Every wire value reads back as itself through the copy, and the defaults agree.
    fn pinned<A, W>(every: &[W])
    where
        A: serde::de::DeserializeOwned + Default + Into<W>,
        W: serde::Serialize + PartialEq + std::fmt::Debug + Default + Copy,
    {
        for wire in every {
            let name = serde_json::to_value(wire).expect("name");
            let copy: A = serde_json::from_value(name.clone()).expect("the copy lacks a name");
            assert_eq!(copy.into(), *wire, "{name}");
        }
        assert_eq!(A::default().into(), W::default());
    }

    #[test]
    fn the_copied_wire_enums_match_the_wire() {
        // A new wire variant or field fails these matches, which sends it to the lists below.
        let _ = |o: Observe| match o {
            Observe::None | Observe::Diff | Observe::Scene => (),
        };
        let _ = |b: ClickButton| match b {
            ClickButton::Primary | ClickButton::Secondary | ClickButton::Middle => (),
        };
        let _ = |f: Format| match f {
            Format::Rows | Format::Table => (),
        };
        let _ = |s: Severity| match s {
            Severity::Note | Severity::Warn | Severity::Error => (),
        };
        let _ = |m: Modifiers| {
            let Modifiers {
                shift,
                ctrl,
                alt,
                command,
            } = m;
            [shift, ctrl, alt, command]
        };
        pinned::<ObserveArg, _>(&[Observe::None, Observe::Diff, Observe::Scene]);
        pinned::<ButtonArg, _>(&[
            ClickButton::Primary,
            ClickButton::Secondary,
            ClickButton::Middle,
        ]);
        pinned::<FormatArg, _>(&[Format::Rows, Format::Table]);
        let _ = |s: Surface| match s {
            Surface::Mac | Surface::Windows | Surface::Phone | Surface::Tablet => (),
        };
        for wire in [
            Surface::Mac,
            Surface::Windows,
            Surface::Phone,
            Surface::Tablet,
        ] {
            let copy: SurfaceArg =
                serde_json::from_value(json!(wire.name())).expect("the copy lacks a name");
            assert_eq!(Surface::from(copy), wire);
        }
        pinned::<SeverityArg, _>(&[Severity::Note, Severity::Warn, Severity::Error]);
        let all: Vec<Modifier> =
            serde_json::from_value(json!(["shift", "ctrl", "alt", "command"])).expect("names");
        let want = Modifiers {
            shift: true,
            ctrl: true,
            alt: true,
            command: true,
        };
        assert_eq!(modifiers(&all), want);
    }

    #[test]
    fn start_answers_within_a_minute_by_default_and_ten_at_most() {
        let start = |args| {
            serde_json::from_value::<StartArgs>(args)
                .expect("parse")
                .into_launch()
        };
        let (name, spec, wait) = start(json!({"command": "cargo", "args": ["run"]}));
        assert_eq!(name, None);
        let want = Spec {
            command: "cargo".into(),
            args: vec!["run".into()],
            ..Default::default()
        };
        assert_eq!(spec, want);
        assert_eq!(wait, Duration::from_secs(45));
        let (_, _, wait) = start(json!({"command": "cargo", "wait_s": 9999}));
        assert_eq!(wait, Duration::from_secs(600));
        let (_, spec, _) = start(json!({"command": "cargo", "surface": "phone"}));
        assert_eq!(spec.surface, Some(Surface::Phone));
    }

    #[test]
    fn scene_maps_every_field() {
        let got = parse::<SceneArgs>(json!({"format": "table", "root": "w1", "region": [1, 2, 3, 4], "min_severity": "warn", "full": true, "max_ms": 9})).expect("map");
        assert_eq!(
            got,
            Request::Scene {
                format: Format::Table,
                root: Some("w1".into()),
                region: Some([1.0, 2.0, 3.0, 4.0]),
                min_severity: Severity::Warn,
                full: true,
                max_ms: 9
            }
        );
        let bare = parse::<SceneArgs>(json!({})).expect("map");
        assert_eq!(
            bare,
            Request::Scene {
                format: Format::Rows,
                root: None,
                region: None,
                min_severity: Severity::Note,
                full: false,
                max_ms: DEFAULT_MAX_MS
            }
        );
    }

    #[test]
    fn find_maps() {
        assert_eq!(
            parse::<FindArgs>(json!({"text": "Save"})),
            Ok(Request::Find {
                text: "Save".into(),
                full: false
            })
        );
        assert_eq!(
            parse::<FindArgs>(json!({"text": "Save", "full": true})),
            Ok(Request::Find {
                text: "Save".into(),
                full: true
            })
        );
    }

    #[test]
    fn edges_maps() {
        assert_eq!(
            parse::<EdgesArgs>(json!({"root": "w1", "region": [0, 0, 640, 200]})),
            Ok(Request::Edges {
                root: Some("w1".into()),
                region: Some([0.0, 0.0, 640.0, 200.0])
            })
        );
    }

    #[test]
    fn screenshot_maps_a_region_a_scale_and_an_absolute_path() {
        let Ok(Request::Screenshot {
            path: Some(path), ..
        }) = parse::<ScreenshotArgs>(json!({"path": "shot.png"}))
        else {
            panic!("wrong request")
        };
        assert!(std::path::Path::new(&path).is_absolute(), "{path}");
        assert_eq!(
            parse::<ScreenshotArgs>(json!({})),
            Ok(Request::Screenshot {
                path: None,
                region: None,
                scale: None
            })
        );
        assert_eq!(
            parse::<ScreenshotArgs>(json!({"region": [8, 8, 300, 200], "scale": 0.5})),
            Ok(Request::Screenshot {
                path: None,
                region: Some([8.0, 8.0, 300.0, 200.0]),
                scale: Some(0.5)
            })
        );
    }

    #[test]
    fn click_maps_ref_button_modifiers_and_observe() {
        let got = parse::<ClickArgs>(
            json!({"ref": "w3f9a", "button": "secondary", "modifiers": ["shift", "command"], "observe": "scene", "max_ms": 200, "app": "todo"}),
        );
        let modifiers = Modifiers {
            shift: true,
            command: true,
            ..Default::default()
        };
        assert_eq!(
            got,
            Ok(Request::Click {
                target: Target::Ref("w3f9a".into()),
                button: ClickButton::Secondary,
                modifiers,
                observe: Observe::Scene,
                max_ms: 200
            })
        );
    }

    #[test]
    fn click_takes_a_point_and_defaults_to_diff() {
        let got = parse::<ClickArgs>(json!({"x": 10, "y": 20.5}));
        assert_eq!(
            got,
            Ok(Request::Click {
                target: Target::Point([10.0, 20.5]),
                button: ClickButton::Primary,
                modifiers: Modifiers::default(),
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn a_target_needs_ref_or_both_coordinates() {
        assert!(parse::<ClickArgs>(json!({})).is_err());
        assert!(parse::<ClickArgs>(json!({"x": 1})).is_err());
        assert!(parse::<ClickArgs>(json!({"ref": "w1", "x": 1, "y": 2})).is_err());
    }

    #[test]
    fn tap_maps() {
        assert_eq!(
            parse::<TapArgs>(json!({"x": 10, "y": 20, "observe": "none"})),
            Ok(Request::Tap {
                target: Target::Point([10.0, 20.0]),
                observe: Observe::None,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn hold_maps_and_lasts_a_long_press_by_default() {
        let hold = |ms, path| {
            Ok(Request::Hold {
                target: Target::Ref("w1".into()),
                ms,
                path,
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS,
            })
        };
        assert_eq!(parse::<HoldArgs>(json!({"ref": "w1"})), hold(1000, None));
        assert_eq!(
            parse::<HoldArgs>(json!({"ref": "w1", "ms": 300, "path": "/tmp/held.png"})),
            hold(300, Some("/tmp/held.png".into()))
        );
    }

    #[test]
    fn swipe_takes_an_end_or_a_distance_and_waits_out_a_coast() {
        let swipe = |to, delta, rest, frames_at, max_ms| {
            Ok(Request::Swipe {
                from: Target::Ref("w1".into()),
                to,
                delta,
                rest,
                frames_at,
                observe: Observe::Diff,
                max_ms,
            })
        };
        assert_eq!(
            parse::<SwipeArgs>(json!({"from": "w1", "dy": -300})),
            swipe(None, Some([0.0, -300.0]), false, vec![], 5000)
        );
        assert_eq!(
            parse::<SwipeArgs>(
                json!({"from": "w1", "to": [5, 6], "rest": true, "frames_at": [0.5], "max_ms": 9})
            ),
            swipe(Some(Target::Point([5.0, 6.0])), None, true, vec![0.5], 9)
        );
        for wrong in [
            json!({"from": "w1"}),
            json!({"from": "w1", "to": "w2", "dx": 5}),
            json!({"from": "w1", "dx": 5, "max_ms": 60_001}),
        ] {
            assert!(parse::<SwipeArgs>(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn pinch_maps() {
        assert_eq!(
            parse::<PinchArgs>(json!({"ref": "w1", "scale": 1.5})),
            Ok(Request::Pinch {
                target: Target::Ref("w1".into()),
                scale: 1.5,
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
        assert!(parse::<PinchArgs>(json!({"ref": "w1"})).is_err());
    }

    #[test]
    fn a_batch_runs_every_finger_act() {
        let batch: BatchArgs = serde_json::from_value(json!({"steps": [
            {"tool": "ui_tap", "ref": "w1"},
            {"tool": "ui_hold", "ref": "w1"},
            {"tool": "ui_swipe", "from": "w1", "dy": -9},
            {"tool": "ui_pinch", "ref": "w1", "scale": 2}
        ]}))
        .expect("parse");
        let ops: Vec<String> = batch_requests(batch)
            .expect("map")
            .iter()
            .map(|r| json!(r)["op"].as_str().expect("an op").to_owned())
            .collect();
        assert_eq!(ops, ["tap", "hold", "swipe", "pinch"]);
    }

    #[test]
    fn hover_maps() {
        assert_eq!(
            parse::<HoverArgs>(json!({"ref": "w1", "observe": "none"})),
            Ok(Request::Hover {
                target: Target::Ref("w1".into()),
                observe: Observe::None,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn hover_many_maps_refs_and_points_and_refuses_an_empty_list() {
        assert_eq!(
            parse::<HoverManyArgs>(json!({"targets": ["w1", [10.5, 20]], "max_ms": 900})),
            Ok(Request::HoverMany {
                targets: vec![Target::Ref("w1".into()), Target::Point([10.5, 20.0])],
                max_ms: 900
            })
        );
        let empty = parse::<HoverManyArgs>(json!({"targets": []}));
        assert_eq!(
            empty,
            Err(ArgError(
                "targets takes 1 to 60 refs or points; got 0".into()
            ))
        );
    }

    #[test]
    fn type_text_maps() {
        assert_eq!(
            parse::<TypeTextArgs>(json!({"ref": "w1", "text": "Milk"})),
            Ok(Request::TypeText {
                target: Target::Ref("w1".into()),
                text: "Milk".into(),
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn press_key_maps() {
        let modifiers = Modifiers {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            parse::<PressKeyArgs>(json!({"key": "A", "modifiers": ["ctrl", "alt"]})),
            Ok(Request::PressKey {
                key: "A".into(),
                modifiers,
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn scroll_maps() {
        assert_eq!(
            parse::<ScrollArgs>(json!({"ref": "w1", "dy": -120})),
            Ok(Request::Scroll {
                target: Target::Ref("w1".into()),
                delta: [0.0, -120.0],
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn drag_takes_a_ref_and_a_point() {
        assert_eq!(
            parse::<DragArgs>(json!({"from": "w1", "to": [5, 6]})),
            Ok(Request::Drag {
                from: Target::Ref("w1".into()),
                to: Target::Point([5.0, 6.0]),
                frames_at: Vec::new(),
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
        assert_eq!(
            parse::<DragArgs>(json!({"from": [1, 2], "to": [5, 6], "frames_at": [0.5]})),
            Ok(Request::Drag {
                from: Target::Point([1.0, 2.0]),
                to: Target::Point([5.0, 6.0]),
                frames_at: vec![0.5],
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn resize_maps() {
        assert_eq!(
            parse::<ResizeArgs>(json!({"width": 800, "height": 600})),
            Ok(Request::Resize {
                width: 800.0,
                height: 600.0,
                observe: Observe::Diff
            })
        );
    }

    #[test]
    fn max_ms_stops_at_a_minute() {
        assert!(parse::<WaitForArgs>(json!({"text": "x", "max_ms": 60_000})).is_ok());
        assert!(parse::<WaitForArgs>(json!({"text": "x", "max_ms": 60_001})).is_err());
        assert!(parse::<ClickArgs>(json!({"ref": "w1", "max_ms": 600_000})).is_err());
        assert!(parse::<SceneArgs>(json!({"max_ms": 600_000})).is_err());
    }

    #[test]
    fn a_scroll_needs_a_distance() {
        assert!(parse::<ScrollArgs>(json!({"ref": "w1"})).is_err());
    }

    #[test]
    fn wait_for_maps() {
        assert_eq!(
            parse::<WaitForArgs>(json!({"text": "Saved", "max_ms": 5000})),
            Ok(Request::WaitFor {
                text: "Saved".into(),
                role: None,
                region: None,
                observe: Observe::Diff,
                max_ms: 5000
            })
        );
        assert_eq!(
            parse::<WaitForArgs>(
                json!({"text": "Saved", "role": "label", "region": [0, 0, 300, 40]})
            ),
            Ok(Request::WaitFor {
                text: "Saved".into(),
                role: Some("label".into()),
                region: Some([0.0, 0.0, 300.0, 40.0]),
                observe: Observe::Diff,
                max_ms: 1500
            })
        );
    }

    #[test]
    fn drop_files_maps_and_refuses_none() {
        let got = parse::<DropFilesArgs>(json!({"paths": ["/tmp/a.csv"], "at": [1, 2]}));
        assert_eq!(
            got,
            Ok(Request::DropFiles {
                paths: vec!["/tmp/a.csv".into()],
                at: Some([1.0, 2.0]),
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
        assert!(parse::<DropFilesArgs>(json!({"paths": []})).is_err());
    }

    #[test]
    fn set_clipboard_maps() {
        assert_eq!(
            parse::<SetClipboardArgs>(json!({"text": "hi"})),
            Ok(Request::SetClipboard { text: "hi".into() })
        );
    }

    #[test]
    fn command_maps() {
        let got =
            parse::<CommandArgs>(json!({"name": "seed", "args": {"n": 3}, "observe": "none"}));
        assert_eq!(
            got,
            Ok(Request::Command {
                name: "seed".into(),
                args: json!({"n": 3}),
                observe: Observe::None,
                max_ms: DEFAULT_MAX_MS
            })
        );
    }

    #[test]
    fn log_since_needs_one_stream() {
        let log = |args| {
            serde_json::from_value::<LogArgs>(args)
                .expect("parse")
                .since()
        };
        assert_eq!(log(json!({"stream": "stderr", "since": 9})), Ok(Some(9)));
        assert_eq!(log(json!({})), Ok(None));
        assert!(log(json!({"since": 9})).is_err());
    }

    #[test]
    fn a_batch_observes_on_its_last_step_alone() {
        let batch: BatchArgs = serde_json::from_value(json!({"steps": [
            {"tool": "ui_type_text", "ref": "w1", "text": "Milk"},
            {"tool": "ui_press_key", "key": "Enter"}
        ], "observe": "scene", "max_ms": 300}))
        .expect("parse");
        let got = batch_requests(batch).expect("map");
        assert_eq!(
            got[0],
            Request::TypeText {
                target: Target::Ref("w1".into()),
                text: "Milk".into(),
                observe: Observe::None,
                max_ms: 300
            }
        );
        assert_eq!(
            got[1],
            Request::PressKey {
                key: "Enter".into(),
                modifiers: Modifiers::default(),
                observe: Observe::Scene,
                max_ms: 300
            }
        );
    }

    fn batch(args: serde_json::Value) -> BatchArgs {
        serde_json::from_value(args).expect("parse")
    }

    #[test]
    fn a_wait_or_resize_inside_a_batch_takes_no_earlier_changes() {
        let wait = json!({"tool": "ui_wait_for", "text": "Saved"});
        let resize = json!({"tool": "ui_resize", "width": 800, "height": 600});
        let observes = |steps: serde_json::Value| -> Vec<Observe> {
            let requests = batch_requests(batch(json!({"steps": steps}))).expect("map");
            let observe = |r: &Request| match r {
                Request::WaitFor { observe, .. } | Request::Resize { observe, .. } => *observe,
                other => panic!("{other:?}"),
            };
            requests.iter().map(observe).collect()
        };
        let (none, diff) = (Observe::None, Observe::Diff);
        assert_eq!(observes(json!([wait, resize, resize])), [none, none, diff]);
        assert_eq!(observes(json!([resize, wait])), [none, none]);
    }

    #[test]
    fn a_batch_read_follows_observe() {
        let read = |observe: &str| {
            batch_read(&batch(
                json!({"steps": [], "observe": observe, "max_ms": 9}),
            ))
        };
        assert_eq!(read("diff"), Some(Request::Changes { max_ms: 1500 }));
        assert!(matches!(
            read("scene"),
            Some(Request::Scene {
                root: None,
                region: None,
                max_ms: 1500,
                ..
            })
        ));
        assert_eq!(read("none"), None);
    }

    #[test]
    fn a_slim_schema_drops_nulls_noise_and_shared_schemas() {
        let mut schema = json!({
            "$schema": "x",
            "$defs": {"FormatArg": {"enum": ["rows", "table"], "type": "string"}},
            "properties": {
                "app": {"default": null, "type": ["string", "null"], "description": "d"},
                "max_ms": {"default": null, "format": "uint64", "minimum": 0, "type": ["integer", "null"]},
                "dx": {"default": 0.0, "format": "float", "type": "number", "description": "d"},
                "format": {"$ref": "#/$defs/FormatArg", "description": "f"},
                "to": {"anyOf": [{"description": "a ref", "type": "string"},
                    {"items": {"type": "number"}, "maxItems": 2, "minItems": 2, "type": "array"}]},
                "steps": {"items": {"additionalProperties": true, "type": "object"}, "type": "array"}
            }
        });
        slim_schema(&mut schema);
        assert_eq!(
            schema,
            json!({"properties": {
                "app": {},
                "max_ms": {},
                "dx": {"type": "number", "description": "d"},
                "format": {"enum": ["rows", "table"], "type": "string", "description": "f"},
                "to": {"anyOf": [{"type": "string"}, {"items": {"type": "number"}, "type": "array"}]},
                "steps": {"items": {"type": "object"}, "type": "array"}
            }})
        );
    }

    #[test]
    fn unknown_argument_names_are_refused() {
        let schema = json!({"properties": {"ref": {}, "button": {}}});
        let schema = schema.as_object().expect("object");
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert!(check_names("ui_click", names(&["ref", "button"]).iter(), schema).is_ok());
        let Err(ArgError(why)) = check_names("ui_click", names(&["ref", "buton"]).iter(), schema)
        else {
            panic!("should refuse")
        };
        assert_eq!(why, "ui_click takes no buton; it takes button, ref");
    }

    #[test]
    fn a_batch_step_refuses_unknown_and_batch_level_names() {
        for (step, want) in [
            (
                json!({"tool": "ui_click", "ref": "w1", "buton": "secondary"}),
                "takes no buton",
            ),
            (
                json!({"tool": "ui_click", "ref": "w1", "observe": "scene"}),
                "observe belongs on the batch",
            ),
            (
                json!({"tool": "ui_click", "ref": "w1", "app": "demo"}),
                "app belongs on the batch",
            ),
        ] {
            let batch: BatchArgs = serde_json::from_value(json!({"steps": [step]})).expect("parse");
            let Err(ArgError(why)) = batch_requests(batch) else {
                panic!("should refuse")
            };
            assert!(why.contains(want), "{why}");
        }
    }

    #[test]
    fn a_batch_names_its_bad_step() {
        let batch: BatchArgs = serde_json::from_value(
            json!({"steps": [{"tool": "ui_click", "ref": "w1"}, {"tool": "app_stop"}]}),
        )
        .expect("parse");
        let Err(ArgError(why)) = batch_requests(batch) else {
            panic!("should fail")
        };
        assert!(why.starts_with("step 2: app_stop"), "{why}");
        assert!(why.ends_with("; no step ran"), "{why}");
    }
}
