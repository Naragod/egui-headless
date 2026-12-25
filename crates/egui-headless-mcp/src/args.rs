//! Tool arguments and their mapping to one wire request each. Pure: no I/O.

use std::collections::BTreeMap;
use std::time::Duration;

use egui_headless::protocol::{
    self as wire, DEFAULT_HOLD_MS, DEFAULT_MAX_MS, DEFAULT_SWIPE_MAX_MS, MAX_WAIT_MS, Request,
    Target,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::launch::Spec;
use crate::logs::Stream;

/// Under the minute after which some clients give up on a call.
const DEFAULT_WAIT_S: u64 = 45;
const MAX_WAIT_S: u64 = 600;

/// A tool argument the agent got wrong, in words it can fix.
#[derive(Debug, PartialEq)]
pub struct ArgError(pub String);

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

/// A control given by the words its row quotes, for the acts that find one.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ByName {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

impl ByName {
    /// The target of an act that takes a ref, a point, or a name.
    fn or(self, spot: Spot) -> Result<Target, ArgError> {
        let placed = spot.widget.is_some() || spot.x.is_some() || spot.y.is_some();
        match (self.name, self.role) {
            (Some(_), _) if placed => Err(ArgError("give ref, x and y, or name, not two".into())),
            (Some(name), role) => Ok(Target::Named { name, role }),
            (None, Some(_)) => Err(ArgError("role goes with name".into())),
            (None, None) if !placed => Err(ArgError("give ref, name, or both x and y".into())),
            (None, None) => spot.target(),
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
pub fn max_ms(given: Option<u64>) -> Result<u64, ArgError> {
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

pub fn modifiers(list: &[Modifier]) -> wire::Modifiers {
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
    /// Save all of it here as JSON, for a script.
    #[serde(default)]
    pub path: Option<String>,
    /// Most ms to wait for the screen to settle. Default 1500, at most 60000.
    #[serde(default)]
    pub max_ms: Option<u64>,
}

impl ToRequest for SceneArgs {
    fn request(self) -> Result<Request, ArgError> {
        let max_ms = max_ms(self.max_ms)?;
        if let Some(path) = self.path.clone() {
            if self.narrows() {
                return Err(ArgError(
                    "path saves the whole scene, so it goes with app and max_ms alone; filter the file".into(),
                ));
            }
            return Ok(Request::SaveScene {
                path: absolute(path),
                max_ms,
            });
        }
        Ok(Request::Scene {
            format: self.format.into(),
            root: self.root,
            region: self.region,
            min_severity: self.min_severity.into(),
            full: self.full,
            max_ms,
        })
    }
}

impl SceneArgs {
    /// Asks for part of the scene, or for its text in some form.
    fn narrows(&self) -> bool {
        self.root.is_some()
            || self.region.is_some()
            || self.full
            || wire::Format::from(self.format) != wire::Format::default()
            || wire::Severity::from(self.min_severity) != wire::Severity::default()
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
    #[serde(flatten)]
    pub named: ByName,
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
            target: self.named.or(self.spot)?,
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
    pub named: ByName,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for TapArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Tap {
            target: self.named.or(self.spot)?,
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
    #[serde(flatten)]
    pub named: ByName,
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
            target: self.named.or(self.spot)?,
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
    pub named: ByName,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for HoverArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::Hover {
            target: self.named.or(self.spot)?,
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
    #[serde(flatten)]
    pub named: ByName,
    pub text: String,
    #[serde(flatten)]
    pub then: Then,
}

impl ToRequest for TypeTextArgs {
    fn request(self) -> Result<Request, ArgError> {
        let (observe, max_ms) = self.then.parts()?;
        Ok(Request::TypeText {
            target: self.named.or(self.spot)?,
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
    // The tool's own description says what it does.
    #[serde(default)]
    pub gone: bool,
    #[serde(default)]
    pub max_ms: Option<u64>,
}

impl ToRequest for WaitForArgs {
    fn request(self) -> Result<Request, ArgError> {
        if self.text.trim().is_empty() {
            return Err(ArgError("text is empty; give words to wait for".into()));
        }
        if self.gone && self.region.is_some() {
            return Err(ArgError(
                "gone takes no region, as a row can scroll out of one; give a role".into(),
            ));
        }
        if self.gone {
            return Ok(Request::WaitGone {
                text: self.text,
                role: self.role,
                observe: wire::Observe::Diff,
                max_ms: max_ms(self.max_ms)?,
            });
        }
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

pub fn parse<T: ToRequest + serde::de::DeserializeOwned>(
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
    fn a_scene_with_a_path_is_saved_whole() {
        let Ok(Request::SaveScene { path, max_ms: 9 }) =
            parse::<SceneArgs>(json!({"path": "s.json", "max_ms": 9}))
        else {
            panic!("wrong request")
        };
        assert!(std::path::Path::new(&path).is_absolute(), "{path}");
        for part in [
            json!({"root": "w1"}),
            json!({"region": [1, 2, 3, 4]}),
            json!({"format": "table"}),
            json!({"full": true}),
            json!({"min_severity": "warn"}),
        ] {
            let mut args = part.clone();
            args["path"] = json!("s.json");
            let Err(ArgError(why)) = parse::<SceneArgs>(args) else {
                panic!("{part} should be refused")
            };
            assert!(why.starts_with("path saves the whole scene"), "{why}");
        }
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
            hold(300, Some(absolute("/tmp/held.png".into())))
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
    fn a_wait_for_no_words_is_refused() {
        assert!(parse::<WaitForArgs>(json!({"text": " "})).is_err());
        assert!(parse::<WaitForArgs>(json!({"text": "", "gone": true})).is_err());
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
    fn a_wait_for_words_to_go_maps_and_takes_no_region() {
        let args = json!({"text": "Milk", "role": "label", "gone": true});
        assert_eq!(
            parse::<WaitForArgs>(args),
            Ok(Request::WaitGone {
                text: "Milk".into(),
                role: Some("label".into()),
                observe: Observe::Diff,
                max_ms: DEFAULT_MAX_MS
            })
        );
        let boxed = json!({"text": "Milk", "gone": true, "region": [0, 0, 9, 9]});
        let ArgError(why) = parse::<WaitForArgs>(boxed).expect_err("a region");
        assert!(why.contains("gone takes no region"), "{why}");
    }

    #[test]
    fn five_acts_take_a_name_in_place_of_a_ref_or_a_point() {
        let target = |request: Result<Request, ArgError>| match request.expect("a request") {
            Request::Click { target, .. }
            | Request::Tap { target, .. }
            | Request::Hold { target, .. }
            | Request::Hover { target, .. }
            | Request::TypeText { target, .. } => target,
            other => panic!("no target in {other:?}"),
        };
        let args = json!({"name": "Save", "role": "button", "text": "x"});
        let mut args_less = args.clone();
        args_less.as_object_mut().expect("object").remove("text");
        let save = Target::Named {
            name: "Save".into(),
            role: Some("button".into()),
        };
        assert_eq!(target(parse::<ClickArgs>(args_less.clone())), save);
        assert_eq!(target(parse::<TapArgs>(args_less.clone())), save);
        assert_eq!(target(parse::<HoldArgs>(args_less.clone())), save);
        assert_eq!(target(parse::<HoverArgs>(args_less)), save);
        assert_eq!(target(parse::<TypeTextArgs>(args)), save);
    }

    #[test]
    fn an_act_takes_one_way_to_say_where() {
        for (args, why) in [
            (json!({"name": "Save", "ref": "w1"}), "not two"),
            (json!({"name": "Save", "x": 1}), "not two"),
            (json!({"role": "button"}), "role goes with name"),
            (
                json!({"ref": "w1", "role": "button"}),
                "role goes with name",
            ),
            (json!({}), "give ref, name, or both x and y"),
            (json!({"x": 1}), "give ref, or both x and y"),
        ] {
            let ArgError(said) = parse::<ClickArgs>(args.clone()).expect_err("refused");
            assert!(said.contains(why), "{args}: {said}");
        }
    }

    #[test]
    fn drop_files_maps_and_refuses_none() {
        let got = parse::<DropFilesArgs>(json!({"paths": ["/tmp/a.csv"], "at": [1, 2]}));
        assert_eq!(
            got,
            Ok(Request::DropFiles {
                paths: vec![absolute("/tmp/a.csv".into())],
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
}
