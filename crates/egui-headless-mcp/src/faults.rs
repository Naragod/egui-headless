//! The faults a saved test met, each said once however many screens and steps showed it. Pure.

use egui_headless::text::{holds_whole_words, holds_words};
use serde_json::Value;

use crate::saved::Allow;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warn,
    Error,
}

/// What is no matter of a screen half way through a move: a name or a letter it lacks, or
/// words left over.
const LASTING: [&str; 3] = ["UNLABELLED", "MISSING_GLYPH", "PLACEHOLDER"];

/// One fault, over every screen that showed it.
#[derive(Debug)]
struct Fault {
    /// Its kind and its line, with what differs from screen to screen taken out.
    cause: String,
    severity: Severity,
    /// The line of its worst sight.
    line: String,
    /// The most of them one read showed.
    most: usize,
    screens: Vec<String>,
}

#[derive(Default)]
pub struct Faults {
    list: Vec<Fault>,
    /// Which of the file's `allow` lines let a fault pass.
    used: Vec<usize>,
}

impl Faults {
    /// Adds the flags of a saved scene, save the ones the file allows and the notes. Whether
    /// one of them fails `screen`. A screen still moving may be halfway through a fade or a
    /// slide, so there an error that will pass with it counts as a warning, and says so.
    pub fn add(&mut self, screen: &str, scene: &Value, allow: &[Allow]) -> bool {
        let settled = scene["settled"] != false;
        let mut seen: Vec<(String, Severity, String, usize)> = Vec::new();
        for flag in scene["flags"].as_array().into_iter().flatten() {
            let [kind, detail] = ["kind", "detail"].map(|k| flag[k].as_str().unwrap_or_default());
            let (severity, why) = match flag["severity"].as_str() {
                Some("error") if settled || LASTING.contains(&kind) => (Severity::Error, ""),
                Some("error") => (Severity::Warn, ", an error but for a screen still moving"),
                Some("warn") => (Severity::Warn, ""),
                _ => continue,
            };
            if self.lets_pass(kind, detail, allow) {
                continue;
            }
            let cause = cause(kind, detail, &refs(flag));
            let line = format!("{kind} {detail}{why}");
            match seen.iter_mut().find(|(c, ..)| *c == cause) {
                Some((_, worst, _, count)) => {
                    *worst = severity.max(*worst);
                    *count += 1;
                }
                None => seen.push((cause, severity, line, 1)),
            }
        }
        let fails = seen.iter().any(|(_, s, ..)| *s == Severity::Error);
        for (cause, severity, line, count) in seen {
            self.join(screen, cause, severity, line, count);
        }
        fails
    }

    /// Adds a doubt about the test itself, like an act that changed nothing.
    pub fn doubt(&mut self, screen: &str, line: String) {
        self.join(screen, line.clone(), Severity::Warn, line, 1);
    }

    fn join(
        &mut self,
        screen: &str,
        cause: String,
        severity: Severity,
        line: String,
        count: usize,
    ) {
        let Some(fault) = self.list.iter_mut().find(|f| f.cause == cause) else {
            self.list.push(Fault {
                cause,
                severity,
                line,
                most: count,
                screens: vec![screen.into()],
            });
            return;
        };
        if severity > fault.severity {
            fault.severity = severity;
            fault.line = line;
        }
        fault.most = fault.most.max(count);
        if !fault.screens.iter().any(|s| s == screen) {
            fault.screens.push(screen.into());
        }
    }

    fn lets_pass(&mut self, kind: &str, detail: &str, allow: &[Allow]) -> bool {
        let lets = |a: &Allow| a.kind == kind && holds_whole_words(detail, &a.words);
        let hits: Vec<usize> = (0..allow.len()).filter(|i| lets(&allow[*i])).collect();
        self.used.extend(&hits);
        !hits.is_empty()
    }

    pub fn count(&self) -> usize {
        self.list.len()
    }

    /// A line for each fault, errors first, then for each `allow` that let nothing pass.
    pub fn lines(&self, screens: usize, allow: &[Allow]) -> Vec<String> {
        let of = |severity: Severity| self.list.iter().filter(move |f| f.severity == severity);
        let faults = of(Severity::Error).chain(of(Severity::Warn));
        let idle = (0..allow.len()).filter(|i| !self.used.contains(i));
        faults
            .map(|f| f.said(screens))
            .chain(idle.map(|i| format!("note  allow \"{}\" let nothing pass", allow[i])))
            .collect()
    }
}

impl Fault {
    fn said(&self, screens: usize) -> String {
        let severity = match self.severity {
            Severity::Error => "error",
            Severity::Warn => "warn ",
        };
        let count = match self.most {
            1 => String::new(),
            most => format!(" · {most} alike"),
        };
        let on = match self.screens.len() {
            all if all == screens && all > 1 => format!("all {all} screens"),
            _ => self.screens.join(", "),
        };
        format!("{severity} {}{count} · {on}", self.line)
    }
}

fn refs(flag: &Value) -> Vec<&str> {
    let refs = flag["refs"].as_array().into_iter().flatten();
    refs.filter_map(Value::as_str).collect()
}

/// A flag's kind and line with its refs and its numbers taken out, save the ones in quoted
/// words: places, sizes, and ratios differ from screen to screen, and words name the fault.
fn cause(kind: &str, detail: &str, refs: &[&str]) -> String {
    let bare = refs.iter().fold(detail.to_owned(), |d, r| d.replace(r, ""));
    let (mut quoted, mut escaped) = (false, false);
    let kept = bare.chars().filter(|c| {
        if *c == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = *c == '\\' && !escaped;
        quoted || !(c.is_ascii_digit() || *c == '.' || *c == '-')
    });
    format!("{kind} {}", kept.collect::<String>())
}

/// Whether some shown widget of a saved scene holds `text` in its words or its value.
pub fn shows(scene: &Value, text: &str, role: Option<&str>) -> bool {
    holds(scene, text, role, |w| !w["shown"].is_null())
}

/// Whether any widget of a saved scene does, out of view ones too.
pub fn has(scene: &Value, text: &str, role: Option<&str>) -> bool {
    holds(scene, text, role, |_| true)
}

fn holds(scene: &Value, text: &str, role: Option<&str>, counts: impl Fn(&Value) -> bool) -> bool {
    let widgets = scene["widgets"].as_array();
    widgets.into_iter().flatten().any(|w| {
        let words = ["name", "value"].map(|k| w[k].as_str().unwrap_or_default());
        role.is_none_or(|r| w["role"] == r)
            && counts(w)
            && words.iter().any(|v| holds_words(v, text))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scene(settled: bool, flags: &[(&str, &str, &str, &str)]) -> Value {
        let flags = flags.iter().map(|(severity, kind, detail, r)| {
            json!({ "severity": severity, "kind": kind, "detail": detail, "refs": [r] })
        });
        json!({ "settled": settled, "flags": flags.collect::<Vec<_>>() })
    }

    fn allow(kind: &str, words: &str) -> Allow {
        Allow {
            kind: kind.into(),
            words: words.into(),
        }
    }

    #[test]
    fn a_fault_on_two_screens_is_one_line_at_its_worst() {
        let mut faults = Faults::default();
        let mac = [("warn", "LOW_CONTRAST", "\"v0.1\" 3.9:1, floor 4.5", "w1")];
        let phone = [("error", "LOW_CONTRAST", "\"v0.1\" 1.5:1, floor 4.5", "w2")];
        assert!(!faults.add("mac", &scene(true, &mac), &[]));
        assert!(faults.add("phone", &scene(true, &phone), &[]));
        assert!(faults.add("phone", &scene(true, &phone), &[]), "again");
        assert_eq!(
            faults.lines(3, &[]),
            ["error LOW_CONTRAST \"v0.1\" 1.5:1, floor 4.5 · mac, phone"]
        );
        assert_eq!(
            faults.lines(2, &[]),
            ["error LOW_CONTRAST \"v0.1\" 1.5:1, floor 4.5 · all 2 screens"]
        );
    }

    #[test]
    fn faults_with_no_words_count_the_most_at_one_time_and_words_keep_them_apart() {
        let mut faults = Faults::default();
        let box_at = |r: &'static str, detail: &'static str| ("error", "UNLABELLED", detail, r);
        let two = [
            box_at(
                "w78xji6",
                "clickable w78xji6 checkbox y86 @8-28 has no name or words",
            ),
            box_at(
                "w6hjbgw",
                "clickable w6hjbgw checkbox y110 @8-28 has no name or words",
            ),
        ];
        faults.add("mac", &scene(true, &two), &[]);
        faults.add("mac", &scene(true, &two[..1]), &[]);
        let cut = [
            ("error", "CUT", "\"Rent 10\" shows 20 of 40 pt wide", "w1"),
            ("error", "CUT", "\"Rent 11\" shows 20 of 40 pt wide", "w2"),
        ];
        faults.add("mac", &scene(true, &cut), &[]);
        let lines = faults.lines(1, &[]);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            lines[0].ends_with("no name or words · 2 alike · mac"),
            "{lines:?}"
        );
    }

    #[test]
    fn an_allowed_fault_passes_and_silences_no_other() {
        let mut faults = Faults::default();
        let flags = [
            ("error", "LOW_CONTRAST", "\"v0.1\" 1.5:1, floor 4.5", "w1"),
            ("error", "LOW_CONTRAST", "\"Total\" 1.5:1, floor 4.5", "w2"),
        ];
        let allowed = [
            allow("LOW_CONTRAST", "V0.1"),
            allow("CUT", ""),
            allow("LOW_CONTRAST", "Rent"),
            allow("LOW_CONTRAST", "Tot"),
        ];
        assert!(faults.add("mac", &scene(true, &flags), &allowed));
        assert_eq!(
            faults.lines(1, &allowed),
            [
                "error LOW_CONTRAST \"Total\" 1.5:1, floor 4.5 · mac",
                "note  allow \"CUT\" let nothing pass",
                "note  allow \"LOW_CONTRAST Rent\" let nothing pass",
                "note  allow \"LOW_CONTRAST Tot\" let nothing pass",
            ]
        );
        let mut all = Faults::default();
        let whole_kind = [allow("LOW_CONTRAST", "")];
        assert!(!all.add("mac", &scene(true, &flags), &whole_kind));
        assert_eq!(all.count(), 0);
    }

    #[test]
    fn notes_are_left_out_and_an_error_mid_move_is_a_warning() {
        let mut faults = Faults::default();
        let note = [("note", "OVERLAP", "\"a\" and \"b\" by 0.5 pt", "w1")];
        assert!(!faults.add("mac", &scene(true, &note), &[]));
        assert_eq!(faults.count(), 0);
        let error = [("error", "LOW_CONTRAST", "\"Fading\" 1.5:1, floor 4.5", "w1")];
        assert!(!faults.add("mac", &scene(false, &error), &[]));
        let said = &faults.lines(1, &[])[0];
        assert!(said.starts_with("warn  LOW_CONTRAST"), "{said}");
        assert!(said.contains("a screen still moving · mac"), "{said}");
        let nameless = [("error", "UNLABELLED", "clickable w1 has no name", "w1")];
        assert!(faults.add("mac", &scene(false, &nameless), &[]), "no fade");
    }

    #[test]
    fn a_scene_shows_words_in_a_name_or_a_value_of_the_role() {
        let s = json!({ "widgets": [
            { "role": "textinput", "name": "New task", "value": "Feed the cat", "shown": [0, 0, 9, 9] },
            { "role": "label", "name": "Buy milk", "value": "", "shown": null }
        ]});
        assert!(shows(&s, "feed the cat", None));
        assert!(!shows(&s, "Feed the cat", Some("label")));
        assert!(!shows(&s, "Buy milk", None), "out of view");
        assert!(has(&s, "Buy milk", None));
    }
}
