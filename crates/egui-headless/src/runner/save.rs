//! Files a request asks the app to write.

use super::Runner;
use super::reply::{read_reply, status_words, with_data};
use crate::protocol::{ErrorKind, Reply};
use crate::scene::{self, Scene};
use serde_json::json;
use std::path::Path;

impl<A: eframe::App> Runner<A> {
    /// Settles and saves the whole scene at `path` as JSON. The refs in the file work as if a
    /// reply had printed them; the next diff still runs from the last read the agent saw.
    pub(super) fn save_scene(&mut self, id: u64, path: &str, max_ms: u64) -> Result<Reply, Reply> {
        let settled = self.settle(max_ms);
        let s = self.numbered(settled);
        let places = scene::scroll_places(&self.ctx).unwrap_or_default();
        to_file(id, path, |file| {
            std::fs::write(file, scene::json(&s, &places).to_string())
        })?;
        self.turn.saved = s.widgets.iter().map(|w| w.r#ref.clone()).collect();
        let text = format!("saved {path} · {} · {}", status_words(&s), counts(&s));
        Ok(with_data(read_reply(id, text, &s), json!({ "path": path })))
    }
}

/// How much a saved scene holds: `63 widgets, 2 lists, 1 flag`.
fn counts(s: &Scene) -> String {
    let count = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        _ => format!("{n} {one}s"),
    };
    format!(
        "{}, {}, {}",
        count(s.widgets.len(), "widget"),
        count(s.viewports.len(), "list"),
        count(s.flags.len(), "flag")
    )
}

/// Makes the folder `path` sits in, then writes the file; or the reply that says why not.
pub(super) fn to_file<E: std::fmt::Display>(
    id: u64,
    path: &str,
    write: impl FnOnce(&Path) -> Result<(), E>,
) -> Result<(), Reply> {
    let failed = |e: &dyn std::fmt::Display| {
        Reply::err(id, ErrorKind::Io, format!("could not save {path}: {e}"))
    };
    let file = Path::new(path);
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    }
    write(file).map_err(|e| failed(&e))
}
