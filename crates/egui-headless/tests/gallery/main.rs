//! Rerun both fault galleries through the scene builder: every planted fault a flag covers
//! must be flagged, and no page may raise an error or warning beyond its planted fault, save
//! the few listed in [`REAL`] with the reason each is true.
//!
//! `cargo test -p egui-headless --test gallery -- --nocapture` prints the per-page table.

mod demo;
mod pages1;
mod pages2;

use egui::{Color32, Vec2};
use egui_headless::protocol::Severity;
use egui_headless::scene::{self, FrameCapture, Scene};
use std::fmt::Write as _;

fn capture(size: Vec2, page_bg: Color32, app: impl FnMut(&mut egui::Ui)) -> Scene {
    let ctx = egui::Context::default();
    ctx.set_visuals(egui::Visuals::light());
    scene::build(&FrameCapture::from_passes(
        &ctx,
        size,
        4,
        Some(page_bg),
        app,
    ))
}

/// The flag that names a planted fault; `None` for faults only a reader can judge.
fn flag_for(fault: &str) -> Option<&'static str> {
    match fault {
        "cut_off_text" => Some("CUT"),
        "truncated_with_ellipsis" => Some("ELIDED"),
        "overlapping_text" => Some("OVERLAP"),
        "low_contrast_text" => Some("LOW_CONTRAST"),
        "past_window_edge" => Some("OFFSCREEN"),
        "unlabelled_control" => Some("UNLABELLED"),
        "misaligned_row" => Some("MISALIGNED"),
        "placeholder_text" => Some("PLACEHOLDER"),
        "covered_control" => Some("COVERED"),
        _ => None,
    }
}

struct Row {
    gallery: &'static str,
    page: String,
    fault: String,
    /// The planted fault's flag at its worst severity, when a flag covers the fault.
    caught: Option<Option<Severity>>,
    /// Flags that are not the planted fault, by severity: error, warn, note.
    other: [usize; 3],
    /// Flags that are not the planted fault.
    extra: Vec<(Severity, &'static str, String)>,
}

fn score(gallery: &'static str, page: String, fault: Option<&str>, s: &Scene) -> Row {
    let want = fault.and_then(flag_for);
    let caught = want.map(|k| {
        s.flags
            .iter()
            .filter(|f| f.kind == k)
            .map(|f| f.severity)
            .max()
    });
    let mut other = [0; 3];
    let mut extra = Vec::new();
    for f in s.flags.iter().filter(|f| Some(f.kind) != want) {
        other[2 - f.severity as usize] += 1;
        extra.push((f.severity, f.kind, f.detail.clone()));
    }
    Row {
        gallery,
        page,
        fault: fault.unwrap_or("none").to_owned(),
        caught,
        other,
        extra,
    }
}

fn gallery1(subtle: bool) -> Vec<Row> {
    let name = match subtle {
        true => "1 subtle",
        false => "1 plain",
    };
    let mut rows = Vec::new();
    for (index, fault) in pages1::FAULTS.iter().enumerate() {
        for f in [Some(*fault), None] {
            let page = pages1::Page {
                index,
                fault: f,
                subtle,
            };
            let s = capture(pages1::SIZE, pages1::BG, |ui| pages1::draw(ui, &page));
            let twin = match f {
                Some(_) => "",
                None => " clean",
            };
            let id = format!("{index}{twin}");
            rows.push(score(name, id, f.map(|f| f.key()), &s));
        }
    }
    rows
}

fn gallery2() -> Vec<Row> {
    pages2::pages()
        .iter()
        .map(|page| {
            let s = capture(pages2::SIZE, pages2::BG, |ui| pages2::draw(ui, page));
            score("2 blind", page.id.to_owned(), page.fault, &s)
        })
        .collect()
}

fn table(rows: &[Row]) -> String {
    let mut out = String::from("gallery\tpage\tfault\tplanted flag\tother error/warn/note\n");
    for r in rows {
        let caught = match r.caught {
            None => "no flag covers it".to_owned(),
            Some(None) => "MISSED".to_owned(),
            Some(Some(sev)) => format!("{sev:?}").to_lowercase(),
        };
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{caught}\t{}/{}/{}",
            r.gallery, r.page, r.fault, r.other[0], r.other[1], r.other[2]
        );
        for (severity, kind, detail) in &r.extra {
            let _ = writeln!(out, "\t\t\t{severity:?} {kind} {detail}");
        }
    }
    out
}

/// Flags beyond the planted fault that are true: the page draws them, though its author did
/// not plant them. Each names gallery, page, kind, and why it is true.
const REAL: [(&str, &str, &str, &str); 3] = [
    (
        "2 blind",
        "q08",
        "LOW_CONTRAST",
        "the selected row's muted amount sits on the selection highlight at 3.7:1, under 4.5",
    ),
    (
        "2 blind",
        "q11",
        "LOW_CONTRAST",
        "the selected row's muted amount sits on the selection highlight at 3.7:1, under 4.5",
    ),
    (
        "1 plain",
        "4",
        "CUT",
        "the planted Export button runs past the window, which cuts its own words",
    ),
];

/// Errors and warnings beyond the planted fault that [`REAL`] does not explain.
fn unexplained(r: &Row) -> Vec<&(Severity, &'static str, String)> {
    r.extra
        .iter()
        .filter(|(severity, kind, _)| {
            *severity >= Severity::Warn
                && !REAL
                    .iter()
                    .any(|(g, p, k, _)| *g == r.gallery && *p == r.page && k == kind)
        })
        .collect()
}

#[test]
fn every_flaggable_fault_is_flagged_and_clean_twins_stay_quiet() {
    let mut rows = gallery1(false);
    rows.extend(gallery1(true));
    rows.extend(gallery2());
    println!("{}", table(&rows));
    for (g, p, k, why) in REAL {
        let seen = rows
            .iter()
            .any(|r| r.gallery == g && r.page == p && r.extra.iter().any(|e| e.1 == k));
        assert!(
            seen,
            "{g} page {p} no longer raises {k} ({why}); drop it from REAL"
        );
    }
    for r in &rows {
        assert!(
            !matches!(r.caught, Some(None)),
            "{} page {}: planted {} not flagged\n{:?}",
            r.gallery,
            r.page,
            r.fault,
            r.extra
        );
        assert!(
            !matches!(r.caught, Some(Some(Severity::Note))),
            "{} page {}: planted {} only a note",
            r.gallery,
            r.page,
            r.fault
        );
        assert!(
            unexplained(r).is_empty(),
            "{} page {}: raised errors or warnings beyond its planted {}\n{:?}",
            r.gallery,
            r.page,
            r.fault,
            unexplained(r)
        );
    }
}
