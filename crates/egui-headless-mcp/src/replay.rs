//! `egui-headless-mcp test`: runs saved tests, each on its screens, and says what came of them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use egui_headless::protocol::{DEFAULT_MAX_MS, Reply, Request};
use serde_json::Value;

use crate::apps::{App, Apps, State};
use crate::faults::{Faults, has, shows};
use crate::outcome::{Fail, reply_fail};
use crate::saved::{Act, Saved, Screen};

/// The name each screen's app runs under.
const APP: &str = "test";
/// How long an app may take to build and start.
const BUILD: Duration = Duration::from_secs(600);
/// What an act's reply says when nothing came of it.
const DEAD: &str = "it changed no row or state";

/// What a run of tests comes to, as the process's exit code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Passed = 0,
    Failed = 1,
    /// A file or an argument is wrong, so nothing ran.
    Wrong = 2,
}

/// Every test in `paths`, files or folders of them, by its path. Each is read and checked
/// here, so a wrong one is told of before any app starts.
pub fn load(paths: &[PathBuf]) -> Result<Vec<(String, Saved)>, Vec<String>> {
    if paths.is_empty() {
        return Err(vec!["test takes a file or a folder of them".into()]);
    }
    let (mut tests, mut wrong) = (Vec::new(), Vec::new());
    for path in paths {
        let files = files(path).unwrap_or_else(|why| {
            wrong.push(format!("{}: {why}", path.display()));
            Vec::new()
        });
        for file in files {
            let name = file.display().to_string();
            match read(&file) {
                Ok(test) => tests.push((name, test)),
                Err(why) => wrong.push(format!("{name}: {why}")),
            }
        }
    }
    match wrong.is_empty() {
        true => Ok(tests),
        false => Err(wrong),
    }
}

/// The file itself, or the `.json` files a folder holds, by name.
fn files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    let entries = std::fs::read_dir(path).map_err(|e| e.to_string())?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    match files.is_empty() {
        true => Err("the folder holds no .json file".into()),
        false => Ok(files),
    }
}

fn read(file: &Path) -> Result<Saved, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    // Some editors on Windows start a file with this mark.
    let text = text.trim_start_matches('\u{feff}');
    let file = std::path::absolute(file).map_err(|e| e.to_string())?;
    let folder = file.parent().unwrap_or(Path::new("/"));
    Saved::parse(text, folder)
}

/// Runs each test on each of its screens, one app at a time, and gives `say` what to print.
pub async fn run(tests: &[(String, Saved)], apps: &Apps, say: impl Fn(&str)) -> Verdict {
    let (mut screens, mut failed, mut faults) = (0, 0, 0);
    for (name, test) in tests {
        say(name);
        let mut found = Faults::default();
        for screen in &test.screens {
            let came = run_screen(test, screen, apps, &mut found).await;
            failed += usize::from(came.is_err());
            say(&screen_line(screen.name(), came));
        }
        for line in &test.idle {
            say(&format!("  note  {line}"));
        }
        for line in found.lines(test.screens.len(), &test.allow) {
            say(&format!("  {line}"));
        }
        screens += test.screens.len();
        faults += found.count();
    }
    say(&format!(
        "{}, {}: {failed} failed, {}",
        counted(tests.len(), "test"),
        counted(screens, "screen"),
        counted(faults, "fault")
    ));
    match failed {
        0 => Verdict::Passed,
        _ => Verdict::Failed,
    }
}

fn counted(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// A screen's line; the lines of a long reason, like an app's last output, stay under it.
fn screen_line(name: &str, came: Result<(), String>) -> String {
    match came {
        Ok(()) => format!("  ok    {name}"),
        Err(why) => format!(
            "  FAIL  {name}: {}",
            why.trim_end().replace('\n', "\n        ")
        ),
    }
}

/// Runs one screen in a folder of its own, which goes once the app has ended and let go of it.
async fn run_screen(
    test: &Saved,
    screen: &Screen,
    apps: &Apps,
    faults: &mut Faults,
) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let folder = tempfile::tempdir().map_err(io)?;
    let came = run_in(folder.path(), test, screen, apps, faults).await;
    apps.stop_all().await;
    came
}

async fn run_in(
    folder: &Path,
    test: &Saved,
    screen: &Screen,
    apps: &Apps,
    faults: &mut Faults,
) -> Result<(), String> {
    let scratch = folder.join("scratch");
    std::fs::create_dir(&scratch).map_err(|e| e.to_string())?;
    let spec = test.spec(screen, &scratch.display().to_string());
    let started = apps.start(Some(APP.into()), spec, BUILD).await;
    let started = started.map_err(|fail| told(&fail))?;
    let app = apps.pick(Some(APP)).map_err(|fail| told(&fail))?;
    if app.state() == State::Building {
        return Err(started);
    }
    let run = Run {
        app: &app,
        file: folder.join("scene.json"),
        test,
        screen,
    };
    match run.steps(faults).await? {
        0 => Ok(()),
        1 => Err("1 read showed an error below".into()),
        n => Err(format!("{n} reads showed an error below")),
    }
}

fn told(fail: &Fail) -> String {
    format!("{}: {}", fail.kind, fail.text)
}

/// One test on one screen, its app started.
struct Run<'a> {
    app: &'a App,
    /// Where each read of the screen is saved.
    file: PathBuf,
    test: &'a Saved,
    screen: &'a Screen,
}

impl Run<'_> {
    /// Runs every step and reads the screen before the first and after each. How many reads
    /// showed an error, or the step that failed.
    async fn steps(&self, faults: &mut Faults) -> Result<usize, String> {
        let mut scene = self.read().await.map_err(|fail| told(&fail))?;
        let mut bad = usize::from(self.judge(&scene, faults));
        // The last step that acted, and the screen it found.
        let mut acted: Option<(usize, Value)> = None;
        for act in &self.screen.acts {
            let doubt = acted
                .as_ref()
                .and_then(|(n, was)| proves_nothing(act, *n, was));
            if let Some(line) = doubt {
                faults.doubt(self.screen.name(), line);
            }
            let failed = |fail: Fail| format!("step {} {}: {}", act.number, act.words, told(&fail));
            let reply = self.act(act).await.map_err(failed)?;
            if reply.text.contains(DEAD) {
                let line = format!("step {} {} changed nothing", act.number, act.words);
                faults.doubt(self.screen.name(), line);
            }
            let now = self.read().await.map_err(failed)?;
            let was = std::mem::replace(&mut scene, now);
            if !act.waits() {
                acted = Some((act.number, was));
            }
            bad += usize::from(self.judge(&scene, faults));
        }
        match self.panic().await.map_err(|fail| told(&fail))? {
            Some(text) => Err(format!("the app panicked off its main thread: {text}")),
            None => Ok(bad),
        }
    }

    /// The first panic the app logged. One on a worker thread leaves the screen as it was.
    async fn panic(&self) -> Result<Option<String>, Fail> {
        let log = self.send(&Request::Log { since: 0 }).await?.data;
        let records = log.as_ref().and_then(|d| d["records"].as_array());
        let mut records = records.into_iter().flatten();
        let panic = records.find(|r| r["kind"] == "panic");
        Ok(panic.map(|r| r["text"].as_str().unwrap_or_default().to_owned()))
    }

    fn judge(&self, scene: &Value, faults: &mut Faults) -> bool {
        faults.add(self.screen.name(), scene, &self.test.allow)
    }

    async fn act(&self, act: &Act) -> Result<Reply, Fail> {
        let Some(reveal) = &act.reveal else {
            return self.send(&act.request).await;
        };
        let shown = self.send(reveal).await?;
        let found = shown.data.as_ref().and_then(|d| d["ref"].as_str());
        let found = found.ok_or_else(|| Fail::new("io", "the app named no ref"))?;
        self.send(&act.on(found.to_owned())).await
    }

    async fn send(&self, request: &Request) -> Result<Reply, Fail> {
        let reply = self.app.send(request).await?;
        match reply.ok {
            true => Ok(reply),
            false => Err(reply_fail(&reply)),
        }
    }

    async fn read(&self) -> Result<Value, Fail> {
        let io = |e: String| Fail::new("io", format!("the saved scene: {e}"));
        self.send(&Request::SaveScene {
            path: self.file.display().to_string(),
            max_ms: DEFAULT_MAX_MS,
        })
        .await?;
        let text = std::fs::read_to_string(&self.file).map_err(|e| io(e.to_string()))?;
        serde_json::from_str(&text).map_err(|e| io(e.to_string()))
    }
}

/// Why a wait would pass though the step before it, number `acted`, did nothing: the screen
/// that step found, `was`, had what it waits for.
fn proves_nothing(wait: &Act, acted: usize, was: &Value) -> Option<String> {
    let (text, role, then) = match &wait.request {
        Request::WaitFor {
            text,
            role,
            region: None,
            ..
        } if shows(was, text, role.as_deref()) => (text, role, "already showed"),
        Request::WaitGone { text, role, .. } if !has(was, text, role.as_deref()) => {
            (text, role, "was already gone")
        }
        _ => return None,
    };
    let way_out = match role {
        Some(_) => "words",
        None => "words, or a role",
    };
    Some(format!(
        "step {} waits for {text:?}, which {then} before step {acted}, so it proves nothing about that step; give other {way_out}",
        wait.number
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wait(gone: bool) -> Act {
        let test = json!({
            "app": { "command": "todo" }, "screens": ["mac"],
            "steps": [{ "tool": "ui_wait_for", "text": "Feed the cat", "gone": gone }]
        });
        let test = Saved::parse(&test.to_string(), Path::new("/")).expect("a test");
        let [screen] = test.screens.try_into().ok().expect("a screen");
        screen.acts.into_iter().next().expect("an act")
    }

    #[test]
    fn a_wait_for_what_already_showed_is_doubted() {
        let was = |words: &str| json!({ "widgets": [{ "role": "label", "name": words, "shown": [0, 0, 9, 9] }] });
        let (there, empty) = (was("Feed the cat"), was("Buy milk"));
        let said = proves_nothing(&wait(false), 2, &there).expect("a doubt");
        assert!(said.contains("already showed before step 2"), "{said}");
        assert_eq!(proves_nothing(&wait(false), 2, &empty), None);
        let said = proves_nothing(&wait(true), 2, &empty).expect("a doubt");
        assert!(said.contains("already gone before step 2"), "{said}");
        assert_eq!(proves_nothing(&wait(true), 2, &there), None);
    }

    #[test]
    fn a_folder_gives_its_json_files_and_every_wrong_one_is_named() {
        let dir = tempfile::tempdir().expect("dir");
        let put = |name: &str, text: &str| {
            std::fs::write(dir.path().join(name), text).expect("write");
        };
        let load = || load(&[dir.path().to_owned()]);
        assert!(load().err().expect("empty")[0].contains("holds no .json"));
        let good =
            r#"{ "app": { "command": "todo" }, "steps": [{ "tool": "ui_click", "name": "Add" }] }"#;
        put("b.json", good);
        put("a.json", good);
        put("notes.txt", "no test");
        let names: Vec<String> = load().expect("two").into_iter().map(|t| t.0).collect();
        assert!(names[0].ends_with("a.json") && names[1].ends_with("b.json"));
        assert_eq!(names.len(), 2);
        put("c.json", "{}");
        put("d.json", "[");
        let wrong = load().err().expect("two are wrong");
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        assert!(wrong[0].contains("c.json: missing field"), "{wrong:?}");
    }

    #[test]
    fn a_long_reason_stays_under_its_screen() {
        assert_eq!(screen_line("mac", Ok(())), "  ok    mac");
        assert_eq!(
            screen_line("mac", Err("exited\nstderr\n".into())),
            "  FAIL  mac: exited\n        stderr"
        );
    }
}
