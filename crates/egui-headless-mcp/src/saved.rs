//! A saved test: a file of steps and the screens to run them on, read and checked whole, so
//! what is wrong with it is said before any app starts. Pure.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use egui_headless::protocol::{
    ClickButton, DEFAULT_HOLD_MS, Modifiers, PIXELS_PER_POINT_ENV, Request, RevealFor, Surface,
    THEME_ENV, Target,
};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::args::{ArgError, CommandArgs, ObserveArg, SurfaceArg};
use crate::batch::{Step, parse_step, step_request};
use crate::launch::Spec;

/// What stands for a folder of the screen's own in the app's arguments and environment.
const SCRATCH: &str = "{scratch}";
/// How long a control is looked for down its lists.
const REVEAL_MS: u64 = 20_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    app: Program,
    screens: Option<Vec<Value>>,
    steps: Vec<Written>,
    #[serde(default)]
    allow: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Program {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: Option<PathBuf>,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// A step as the file has it: a tool, its arguments, and the screens it is for.
#[derive(Clone, Deserialize)]
struct Written {
    tool: String,
    #[serde(default)]
    only: Vec<String>,
    #[serde(flatten)]
    args: Map<String, Value>,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Theme {
    Light,
    Dark,
}

/// A screen the file describes itself.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Described {
    name: String,
    surface: SurfaceArg,
    size: Option<[u32; 2]>,
    scale: Option<f32>,
    theme: Option<Theme>,
}

/// One of the screens a test runs on, each with a fresh app.
#[derive(Clone)]
struct Look {
    name: String,
    surface: Surface,
    size: Option<[u32; 2]>,
    scale: Option<f32>,
    theme: Theme,
}

pub struct Saved {
    program: Program,
    pub screens: Vec<Screen>,
    /// A line for each step that no screen runs.
    pub idle: Vec<String>,
    pub allow: Vec<Allow>,
}

pub struct Screen {
    look: Look,
    pub acts: Vec<Act>,
}

/// A step as one screen runs it.
#[derive(Debug, PartialEq)]
pub struct Act {
    /// Its place in the file, from 1.
    pub number: usize,
    /// The step in words, like `ui_click "Add"`.
    pub words: String,
    /// What brings the control it names into view first.
    pub reveal: Option<Request>,
    pub request: Request,
}

/// A fault the file lets pass: a flag's kind, then words its line holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Allow {
    pub kind: String,
    pub words: String,
}

impl std::fmt::Display for Allow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.words.is_empty() {
            true => f.write_str(&self.kind),
            false => write!(f, "{} {}", self.kind, self.words),
        }
    }
}

impl Saved {
    /// The test in `text`, whose own relative paths start at `folder`.
    pub fn parse(text: &str, folder: &Path) -> Result<Self, String> {
        let file: File = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if file.steps.is_empty() {
            return Err("steps is empty".into());
        }
        let looks = looks(file.screens)?;
        for (i, step) in file.steps.iter().enumerate() {
            check_step(step, &looks).map_err(|why| at_step(i, &why))?;
        }
        let runs = |s: &Written| looks.iter().any(|l| l.runs(s));
        let idle = file.steps.iter().enumerate().filter(|(_, s)| !runs(s));
        let idle = idle
            .map(|(i, s)| format!("step {} {} is for no screen here", i + 1, s.words()))
            .collect();
        let steps: Vec<Written> = file.steps.into_iter().map(|s| s.based(folder)).collect();
        let screens = looks
            .into_iter()
            .map(|look| Screen::new(look, &steps))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            program: file.app.based(folder),
            screens,
            idle,
            allow: file
                .allow
                .iter()
                .map(|a| Allow::parse(a))
                .collect::<Result<_, _>>()?,
        })
    }

    /// How to start the app for `screen`, with `scratch` as the folder it alone gets.
    pub fn spec(&self, screen: &Screen, scratch: &str) -> Spec {
        let filled = |text: &String| text.replace(SCRATCH, scratch);
        let look = &screen.look;
        let theme = match look.theme {
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        let program = self.program.env.iter();
        let mut env: BTreeMap<String, String> =
            program.map(|(k, v)| (k.clone(), filled(v))).collect();
        env.insert(THEME_ENV.into(), theme.into());
        if let Some(scale) = look.scale {
            env.insert(PIXELS_PER_POINT_ENV.into(), scale.to_string());
        }
        Spec {
            command: self.program.command.clone(),
            args: self.program.args.iter().map(filled).collect(),
            cwd: self.program.cwd.as_ref().map(|c| c.display().to_string()),
            env,
            size: look.size,
            surface: Some(look.surface),
        }
    }
}

impl Program {
    /// The program with its folder found from `folder`, and its own path from there on. A
    /// bare name, like `cargo`, is looked up as a shell does.
    fn based(self, folder: &Path) -> Self {
        let cwd = self.cwd.map(|cwd| folder.join(cwd));
        let is_path = Path::new(&self.command).components().count() > 1;
        let command = match is_path {
            true => {
                let from = cwd.as_deref().unwrap_or(folder);
                from.join(&self.command).display().to_string()
            }
            false => self.command,
        };
        Self {
            command,
            cwd,
            ..self
        }
    }
}

impl Screen {
    fn new(look: Look, steps: &[Written]) -> Result<Self, String> {
        let on = steps.iter().enumerate().filter(|(_, s)| look.runs(s));
        let acts = on
            .map(|(i, step)| act(i + 1, step, &look).map_err(|why| at_step(i, &why)))
            .collect::<Result<Vec<_>, _>>()?;
        match acts.is_empty() {
            true => Err(format!("screen {:?} has no step to run", look.name)),
            false => Ok(Self { look, acts }),
        }
    }

    pub fn name(&self) -> &str {
        &self.look.name
    }
}

impl Look {
    fn of(name: &str, surface: Surface) -> Self {
        Self {
            name: name.into(),
            surface,
            size: None,
            scale: None,
            theme: Theme::Dark,
        }
    }

    fn runs(&self, step: &Written) -> bool {
        step.only.is_empty() || step.only.iter().any(|o| self.is_called(o))
    }

    /// `name` is the screen's own, or its surface's.
    fn is_called(&self, name: &str) -> bool {
        self.name == name || self.surface.name() == name
    }
}

impl Allow {
    fn parse(text: &str) -> Result<Self, String> {
        let (kind, words) = text.split_once(' ').unwrap_or((text, ""));
        let is_kind = !kind.is_empty() && kind.chars().all(|c| c.is_ascii_uppercase() || c == '_');
        match is_kind {
            true => Ok(Self {
                kind: kind.into(),
                words: words.trim().into(),
            }),
            false => Err(format!(
                "allow {text:?} starts with no kind of flag; write it like \"LOW_CONTRAST v0.1\""
            )),
        }
    }
}

impl Written {
    /// The step with the files it names found from `folder`.
    fn based(mut self, folder: &Path) -> Self {
        let from = |v: &mut Value| {
            if let Value::String(path) = v {
                *path = folder.join(&*path).display().to_string();
            }
        };
        self.args.get_mut("path").into_iter().for_each(from);
        let paths = self.args.get_mut("paths").and_then(Value::as_array_mut);
        paths.into_iter().flatten().for_each(from);
        self
    }

    /// Its tool, and the words it acts on or waits for.
    fn words(&self) -> String {
        let said = ["name", "key"].iter().find_map(|k| self.args.get(*k));
        let said = said
            .or_else(|| self.args.get("text"))
            .and_then(Value::as_str);
        said.map_or(self.tool.clone(), |said| format!("{} {said:?}", self.tool))
    }
}

fn at_step(index: usize, why: &str) -> String {
    format!("step {}: {why}", index + 1)
}

/// The screens a file that names none runs on: each differs from another in one thing.
fn all_looks() -> Vec<Look> {
    use Surface::{Mac, Phone, Tablet, Windows};
    let scaled = |name: &str, scale: f32| Look {
        scale: Some(scale),
        ..Look::of(name, Windows)
    };
    let sized = |name: &str, surface: Surface, size: [u32; 2]| Look {
        size: Some(size),
        ..Look::of(name, surface)
    };
    vec![
        Look::of("mac", Mac),
        Look {
            theme: Theme::Light,
            ..Look::of("mac-light", Mac)
        },
        sized("mac-small", Mac, [800, 600]),
        Look::of("windows", Windows),
        scaled("windows-125", 1.25),
        scaled("windows-150", 1.5),
        Look::of("phone", Phone),
        sized("phone-sideways", Phone, [780, 360]),
        Look::of("tablet", Tablet),
    ]
}

fn looks(given: Option<Vec<Value>>) -> Result<Vec<Look>, String> {
    let Some(given) = given else {
        return Ok(all_looks());
    };
    if given.is_empty() {
        return Err("screens is empty; leave it out for all of them".into());
    }
    let looks: Vec<Look> = given.into_iter().map(look).collect::<Result<_, _>>()?;
    let mut names = HashSet::new();
    match looks.iter().find(|l| !names.insert(&l.name)) {
        Some(twice) => Err(format!("two screens are named {:?}", twice.name)),
        None => Ok(looks),
    }
}

fn look(given: Value) -> Result<Look, String> {
    if let Value::String(name) = given {
        let known = all_looks();
        let names: Vec<&str> = known.iter().map(|l| l.name.as_str()).collect();
        let unknown = format!("no screen {name:?}; the ones by name: {}", names.join(", "));
        return known.into_iter().find(|l| l.name == name).ok_or(unknown);
    }
    let d: Described = serde_json::from_value(given).map_err(|e| format!("a screen: {e}"))?;
    let fits = |side: &u32| (1..=16_384).contains(side);
    if d.size.is_some_and(|size| !size.iter().all(fits)) {
        return Err(format!("screen {:?}: a side is 1 to 16384 points", d.name));
    }
    if d.scale.is_some_and(|scale| !(0.25..=8.0).contains(&scale)) {
        return Err(format!("screen {:?}: scale is 0.25 to 8", d.name));
    }
    Ok(Look {
        name: d.name,
        surface: d.surface.into(),
        size: d.size,
        scale: d.scale,
        theme: d.theme.unwrap_or(Theme::Dark),
    })
}

/// What a step may not say in a file that runs on many screens and many days.
fn check_step(step: &Written, looks: &[Look]) -> Result<(), String> {
    let holds = |key: &str| step.args.contains_key(key);
    let words = |key: &str| step.args.get(key).is_some_and(Value::is_string);
    if holds("ref") || words("from") || words("to") {
        return Err("a ref changes from run to run; give the control's name".into());
    }
    let name = step.args.get("name").and_then(Value::as_str);
    if name.is_some_and(|name| name.trim().is_empty()) {
        return Err("name is empty".into());
    }
    if let Some(key) = ["app", "observe"].into_iter().find(|k| holds(k)) {
        return Err(format!("a saved step takes no {key}"));
    }
    let point = ["x", "y", "at", "from", "to", "region"];
    if let Some(key) = point
        .into_iter()
        .find(|k| holds(k))
        .filter(|_| step.only.is_empty())
    {
        return Err(format!(
            "{key} is a point, which differs from screen to screen; give a name, or say which screens it is for with only"
        ));
    }
    let known = |o: &&String| o.parse::<Surface>().is_ok() || looks.iter().any(|l| l.is_called(o));
    match step.only.iter().find(|o| !known(o)) {
        Some(stray) => Err(format!(
            "only names {stray:?}, which is no surface or screen here"
        )),
        None => Ok(()),
    }
}

fn act(number: usize, step: &Written, look: &Look) -> Result<Act, String> {
    let request = as_surface(request(step)?, look)?;
    Ok(Act {
        number,
        words: step.words(),
        reveal: reveal(&request),
        request,
    })
}

fn request(step: &Written) -> Result<Request, String> {
    let given = Step {
        tool: step.tool.clone(),
        args: step.args.clone(),
    };
    let request = match given.tool.as_str() {
        "app_command" => parse_step::<CommandArgs>(given, ObserveArg::Diff, None),
        "reveal" => return reveal_step(step),
        _ => step_request(given, ObserveArg::Diff, None),
    };
    request.map_err(|ArgError(why)| why)
}

/// A step that brings a control into view and leaves it at that.
fn reveal_step(step: &Written) -> Result<Request, String> {
    let words = |key: &str| {
        step.args
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    if let Some(stray) = step
        .args
        .keys()
        .find(|k| !["name", "role"].contains(&k.as_str()))
    {
        return Err(format!("reveal takes no {stray}; it takes name, role"));
    }
    let name = words("name").ok_or("reveal takes the name of a control")?;
    if step.args.contains_key("role") && words("role").is_none() {
        return Err("role is a word, like button".into());
    }
    Ok(Request::Reveal {
        name,
        role: words("role"),
        act: RevealFor::Press,
        max_ms: REVEAL_MS,
    })
}

/// The act as what points at the screen does it: a click is a tap to a finger. An act with no
/// such twin is refused.
fn as_surface(request: Request, look: &Look) -> Result<Request, String> {
    let finger = matches!(look.surface, Surface::Phone | Surface::Tablet);
    let mouse = look.surface == Surface::Mac;
    let plain = Modifiers::default();
    let twin = match request {
        Request::Click {
            target,
            button: ClickButton::Primary,
            modifiers,
            observe,
            max_ms,
        } if finger && modifiers == plain => Request::Tap {
            target,
            observe,
            max_ms,
        },
        Request::Click {
            target,
            button: ClickButton::Secondary,
            modifiers,
            observe,
            max_ms,
        } if finger && modifiers == plain => Request::Hold {
            target,
            ms: DEFAULT_HOLD_MS,
            path: None,
            observe,
            max_ms,
        },
        Request::Tap {
            target,
            observe,
            max_ms,
        } if mouse => Request::Click {
            target,
            button: ClickButton::Primary,
            modifiers: plain,
            observe,
            max_ms,
        },
        Request::Hold {
            target,
            path: None,
            observe,
            max_ms,
            ..
        } if mouse => Request::Click {
            target,
            button: ClickButton::Secondary,
            modifiers: plain,
            observe,
            max_ms,
        },
        other => other,
    };
    let lacks = match &twin {
        Request::Click { .. }
        | Request::Hover { .. }
        | Request::Scroll { .. }
        | Request::Drag { .. }
            if finger =>
        {
            "mouse"
        }
        Request::Hold { .. } | Request::Swipe { .. } | Request::Pinch { .. } if mouse => "finger",
        _ => return Ok(twin),
    };
    Err(format!(
        "this takes a {lacks}, and screen {:?} has none; say which screens it is for with only",
        look.name
    ))
}

/// What brings the control an act names into view.
fn reveal(request: &Request) -> Option<Request> {
    let (target, act) = match request {
        Request::Click { target, .. }
        | Request::Tap { target, .. }
        | Request::Hold { target, .. } => (target, RevealFor::Press),
        Request::Hover { target, .. } => (target, RevealFor::Hover),
        Request::TypeText { target, .. } => (target, RevealFor::Type),
        _ => return None,
    };
    let Target::Named { name, role } = target else {
        return None;
    };
    Some(Request::Reveal {
        name: name.clone(),
        role: role.clone(),
        act,
        max_ms: REVEAL_MS,
    })
}

impl Act {
    /// The act on the control at `found`, the ref its reveal gave.
    pub fn on(&self, found: String) -> Request {
        let mut request = self.request.clone();
        if let Request::Click { target, .. }
        | Request::Tap { target, .. }
        | Request::Hold { target, .. }
        | Request::Hover { target, .. }
        | Request::TypeText { target, .. } = &mut request
        {
            *target = Target::Ref(found);
        }
        request
    }

    /// It waits, and changes nothing itself.
    pub fn waits(&self) -> bool {
        matches!(
            self.request,
            Request::WaitFor { .. } | Request::WaitGone { .. } | Request::Reveal { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_headless::protocol::Observe;
    use serde_json::json;

    fn file(screens: Value, steps: Value) -> Value {
        json!({ "app": { "command": "todo" }, "screens": screens, "steps": steps })
    }

    fn parse(file: &Value) -> Result<Saved, String> {
        Saved::parse(&file.to_string(), Path::new("/tests"))
    }

    fn why(file: &Value) -> String {
        parse(file).err().expect("must be refused")
    }

    /// The request each screen sends for one step.
    fn sent(screens: Value, step: Value) -> Vec<Request> {
        let saved = parse(&file(screens, json!([step]))).expect("a test");
        let acts = saved.screens.into_iter().flat_map(|s| s.acts);
        acts.map(|a| a.request).collect()
    }

    fn op(r: &Request) -> String {
        json!(r)["op"].as_str().expect("an op").to_owned()
    }

    #[test]
    fn a_file_with_no_screens_runs_on_nine_that_differ_in_one_thing() {
        let mut plain = file(json!([]), json!([{ "tool": "ui_click", "name": "Add" }]));
        plain.as_object_mut().expect("an object").remove("screens");
        let saved = parse(&plain).expect("a test");
        let names: Vec<&str> = saved.screens.iter().map(Screen::name).collect();
        assert_eq!(names.len(), 9, "{names:?}");
        let spec = |name: &str| {
            let screen = saved.screens.iter().find(|s| s.name() == name);
            saved.spec(screen.expect("a screen"), "/s")
        };
        assert_eq!(spec("mac").env[THEME_ENV], "dark");
        assert_eq!(spec("mac-light").env[THEME_ENV], "light");
        assert_eq!(spec("mac-small").size, Some([800, 600]));
        assert_eq!(spec("windows-125").env[PIXELS_PER_POINT_ENV], "1.25");
        assert_eq!(spec("phone").surface, Some(Surface::Phone));
        assert_eq!(spec("phone").env.get(PIXELS_PER_POINT_ENV), None);
        assert_eq!(spec("phone-sideways").size, Some([780, 360]));
    }

    #[test]
    fn a_screen_of_the_files_own_sets_what_it_says() {
        let own = json!({ "name": "wide", "surface": "windows", "size": [1920, 1080], "scale": 1.5, "theme": "light" });
        let saved = parse(&file(
            json!([own]),
            json!([{ "tool": "ui_press_key", "key": "A" }]),
        ));
        let saved = saved.expect("a test");
        let spec = saved.spec(&saved.screens[0], "/s");
        assert_eq!(spec.size, Some([1920, 1080]));
        assert_eq!(
            [&spec.env[THEME_ENV], &spec.env[PIXELS_PER_POINT_ENV]],
            ["light", "1.5"]
        );
    }

    #[test]
    fn the_app_gets_a_folder_of_its_own_and_paths_start_at_the_file() {
        let test = json!({
            "app": { "command": "todo", "cwd": "..", "args": ["--data", "{scratch}/db"], "env": { "HOME_DIR": "{scratch}" } },
            "screens": ["mac"],
            "steps": [{ "tool": "ui_drop_files", "paths": ["cat.png", "/abs.png"] }]
        });
        let saved = parse(&test).expect("a test");
        let spec = saved.spec(&saved.screens[0], "/s");
        assert_eq!(spec.args, ["--data", "/s/db"]);
        assert_eq!(spec.env["HOME_DIR"], "/s");
        assert_eq!(spec.cwd.map(PathBuf::from), Some("/tests/..".into()));
        let Request::DropFiles { paths, .. } = &saved.screens[0].acts[0].request else {
            panic!("a drop");
        };
        // Windows puts the drive in front and joins by its own mark.
        let whole = |path| std::path::absolute(path).expect("a path");
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        assert_eq!(paths, ["/tests/cat.png", "/abs.png"].map(whole));
    }

    #[test]
    fn a_program_given_by_its_path_starts_at_the_apps_folder_or_the_files() {
        let command = |app: Value| {
            let test = json!({ "app": app, "screens": ["mac"], "steps": [{ "tool": "ui_press_key", "key": "A" }] });
            let saved = parse(&test).expect("a test");
            PathBuf::from(saved.spec(&saved.screens[0], "/s").command)
        };
        assert_eq!(command(json!({ "command": "cargo" })), Path::new("cargo"));
        assert_eq!(
            command(json!({ "command": "bin/todo" })),
            Path::new("/tests/bin/todo")
        );
        assert_eq!(
            command(json!({ "command": "bin/todo", "cwd": ".." })),
            Path::new("/tests/../bin/todo")
        );
        assert_eq!(
            command(json!({ "command": "/bin/todo" })),
            Path::new("/bin/todo")
        );
    }

    #[test]
    fn a_click_is_a_tap_to_a_finger_and_a_hold_a_right_click_to_a_mouse() {
        let all = json!(["mac", "windows", "phone", "tablet"]);
        let ops = |step: Value| -> Vec<String> { sent(all.clone(), step).iter().map(op).collect() };
        let named = |tool: &str| json!({ "tool": tool, "name": "Add" });
        assert_eq!(ops(named("ui_click")), ["click", "click", "tap", "tap"]);
        assert_eq!(ops(named("ui_tap")), ["click", "tap", "tap", "tap"]);
        assert_eq!(ops(named("ui_hold")), ["click", "hold", "hold", "hold"]);
        let right = json!({ "tool": "ui_click", "name": "Add", "button": "secondary" });
        assert_eq!(ops(right), ["click", "click", "hold", "hold"]);
        let Request::Click { button, .. } = &sent(json!(["mac"]), named("ui_hold"))[0] else {
            panic!("a click");
        };
        assert_eq!(*button, ClickButton::Secondary);
    }

    #[test]
    fn an_act_a_screen_has_no_pointer_for_names_the_way_out() {
        let on = |screen: &str, step: Value| why(&file(json!([screen]), json!([step])));
        let hover = json!({ "tool": "ui_hover", "name": "Help" });
        let said = on("phone", hover.clone());
        assert!(said.starts_with("step 1: this takes a mouse"), "{said}");
        assert!(said.contains("with only"), "{said}");
        let shift = json!({ "tool": "ui_click", "name": "Add", "modifiers": ["shift"] });
        assert!(on("tablet", shift).contains("takes a mouse"));
        let pinch = json!({ "tool": "ui_pinch", "x": 9, "y": 9, "scale": 2, "only": ["mac"] });
        assert!(on("mac", pinch).contains("takes a finger"));
        let mut for_mac = hover;
        for_mac["only"] = json!(["mac"]);
        assert_eq!(sent(json!(["mac"]), for_mac).len(), 1);
    }

    #[test]
    fn only_takes_a_screens_name_or_its_surface() {
        let step = |only: Value| json!({ "tool": "ui_press_key", "key": "A", "only": only });
        let screens = json!(["mac", "mac-light", "phone"]);
        let ran = |only: Value| {
            let steps = json!([step(json!([])), step(only)]);
            let saved = parse(&file(screens.clone(), steps)).expect("a test");
            saved.screens.iter().filter(|s| s.acts.len() == 2).count()
        };
        assert_eq!(ran(json!(["mac"])), 2);
        assert_eq!(ran(json!(["mac-light"])), 1);
        // A surface with no screen here is no mistake, as the file may run on fewer today, but
        // it is said; a screen left with nothing to do is one.
        let steps = json!([step(json!([])), step(json!(["tablet"]))]);
        let saved = parse(&file(screens.clone(), steps)).expect("a test");
        assert_eq!(
            saved.idle,
            ["step 2 ui_press_key \"A\" is for no screen here"]
        );
        let said = why(&file(screens.clone(), json!([step(json!(["mac"]))])));
        assert_eq!(said, "screen \"phone\" has no step to run");
        let said = why(&file(screens, json!([step(json!(["mca"]))])));
        assert!(said.contains("only names \"mca\""), "{said}");
    }

    #[test]
    fn an_act_on_a_name_reveals_it_first_and_then_goes_to_its_ref() {
        let steps = json!([
            { "tool": "ui_type_text", "name": "New task", "text": "Feed the cat" },
            { "tool": "ui_wait_for", "text": "Feed the cat" }
        ]);
        let saved = parse(&file(json!(["phone"]), steps)).expect("a test");
        let [typed, wait] = saved.screens[0].acts.as_slice() else {
            panic!("two acts");
        };
        assert!(
            matches!(&typed.reveal, Some(Request::Reveal { name, act: RevealFor::Type, .. }) if name == "New task")
        );
        assert_eq!(typed.words, "ui_type_text \"New task\"");
        assert!(matches!(
            typed.on("w1".into()),
            Request::TypeText { target: Target::Ref(r), observe: Observe::Diff, .. } if r == "w1"
        ));
        assert_eq!((wait.reveal.is_none(), wait.waits()), (true, true));
        assert_eq!(wait.words, "ui_wait_for \"Feed the cat\"");
    }

    #[test]
    fn a_command_and_a_reveal_are_steps_too() {
        let steps = json!([
            { "tool": "app_command", "name": "seed", "args": { "n": 5 } },
            { "tool": "reveal", "name": "Total", "role": "button" }
        ]);
        let saved = parse(&file(json!(["mac"]), steps)).expect("a test");
        let ops: Vec<String> = saved.screens[0]
            .acts
            .iter()
            .map(|a| op(&a.request))
            .collect();
        assert_eq!(ops, ["command", "reveal"]);
        let stray = json!([{ "tool": "reveal", "name": "Total", "rol": "button" }]);
        assert!(why(&file(json!(["mac"]), stray)).contains("takes no rol"));
    }

    #[test]
    fn a_wrong_file_says_what_is_wrong() {
        let key = json!({ "tool": "ui_press_key", "key": "A" });
        let mac = json!(["mac"]);
        for (test, want) in [
            (file(mac.clone(), json!([])), "steps is empty"),
            (file(json!([]), json!([key])), "screens is empty"),
            (file(json!(["ipad"]), json!([key])), "no screen \"ipad\""),
            (
                file(json!(["mac", "mac"]), json!([key])),
                "two screens are named",
            ),
            (
                file(
                    mac.clone(),
                    json!([key, { "tool": "ui_click", "ref": "w1" }]),
                ),
                "step 2: a ref changes",
            ),
            (
                file(mac.clone(), json!([{ "tool": "ui_click", "x": 1, "y": 1 }])),
                "x is a point",
            ),
            (
                file(mac.clone(), json!([{ "tool": "ui_click", "nme": "Add" }])),
                "takes no nme",
            ),
            (
                file(mac.clone(), json!([{ "tool": "ui_scene" }])),
                "ui_scene cannot be a step",
            ),
            (
                file(
                    mac.clone(),
                    json!([{ "tool": "ui_click", "name": "Add", "observe": "none" }]),
                ),
                "takes no observe",
            ),
            (
                file(mac.clone(), json!([{ "tool": "ui_click", "name": " " }])),
                "name is empty",
            ),
            (
                file(mac.clone(), json!([{ "tool": "ui_wait_for", "text": "" }])),
                "text is empty",
            ),
            (
                file(
                    mac.clone(),
                    json!([{ "tool": "reveal", "name": "A", "role": 7 }]),
                ),
                "role is a word",
            ),
            (
                file(
                    json!([{ "name": "a", "surface": "mac", "size": [0, 9] }]),
                    json!([key]),
                ),
                "a side is 1 to 16384",
            ),
            (
                file(
                    json!([{ "name": "a", "surface": "mac", "scale": -2 }]),
                    json!([key]),
                ),
                "scale is 0.25 to 8",
            ),
        ] {
            let said = why(&test);
            assert!(said.contains(want), "{said}");
        }
        let mut stray = file(mac, json!([key]));
        stray["allow"] = json!(["low contrast"]);
        assert!(why(&stray).contains("starts with no kind"));
        stray["alow"] = json!([]);
        assert!(why(&stray).contains("unknown field `alow`"));
    }
}
