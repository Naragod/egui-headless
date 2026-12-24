//! Tooltips, and the widgets they speak for.

use super::*;

/// A Help button with a tooltip of `lines`, one label each, shown below it.
fn tooltip_scene(lines: &'static [&'static str]) -> Scene {
    scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        let help = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Help"));
        egui::Tooltip::for_widget(&help).show(|ui| {
            for line in lines {
                ui.label(*line);
            }
        });
    })
}

#[test]
fn a_tooltip_reads_as_a_block_with_its_size_and_anchor() {
    let s = tooltip_scene(&["Opens a short guide", "Keys: F1"]);
    assert_eq!(s.tooltips.len(), 1, "{:?}", s.tooltips);
    let tip = &s.tooltips[0];
    assert_eq!((tip.lines, tip.lead.as_str()), (2, "Opens a short guide"));
    let help = s.widgets.iter().find(|w| w.name == "Help").expect("Help");
    assert_eq!(
        tip.anchor,
        Anchor::Widget(s.widgets.iter().position(|w| w.name == "Help").expect("i"))
    );
    let text = rows(&s);
    let head = text
        .lines()
        .find(|l| l.starts_with("tooltip "))
        .expect("a tooltip line");
    assert!(
        head.contains(" pt wide · 2 lines · 4 pt below ")
            && head.ends_with(&format!("{} button \"Help\"", help.r#ref)),
        "{head}"
    );
    let after: Vec<&str> = text
        .lines()
        .skip_while(|l| !l.starts_with("tooltip "))
        .collect();
    assert!(
        after[1].contains("label \"Opens a short guide\"") && after[2].contains("\"Keys: F1\""),
        "the tooltip's rows follow its line: {text}"
    );
    let hover = hover_lines(&s);
    assert!(
        hover.starts_with("tooltip: \"Opens a short guide\" · y") && hover.contains("2 lines"),
        "{hover}"
    );
    assert_eq!(
        hover_lines(&scene(|ui| {
            ui.label("Plain");
        })),
        "tooltip: none"
    );
}

#[test]
fn hover_wall_fires_on_lines_of_words_and_on_a_wrapped_lead() {
    let walls = |s: &Scene| kinds(s, "HOVER_WALL");
    let prose = tooltip_scene(&[
        "Spending this month",
        "Counts every charge you made",
        "Leaves out transfers between your accounts",
    ]);
    let wall = walls(&prose);
    assert_eq!(wall.len(), 1, "{wall:?}");
    assert_eq!(wall[0].0, Severity::Warn);
    assert!(
        wall[0].1
            == "tooltip \"Spending this month\" is 3 lines of words with no column of figures",
        "{}",
        wall[0].1
    );
    assert!(walls(&tooltip_scene(&["Opens a short guide", "Keys: F1"])).is_empty());

    let table = scene(|ui| {
        let help = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Spent"));
        egui::Tooltip::for_widget(&help).show(|ui| {
            ui.label("This month");
            egui::Grid::new("spent").show(ui, |ui| {
                for (what, amount) in [("Rent", "$1,200"), ("Food", "$300"), ("Total", "$1,500")] {
                    ui.label(what);
                    ui.label(amount);
                    ui.end_row();
                }
            });
        });
    });
    assert_eq!(table.tooltips[0].lines, 4);
    assert!(
        walls(&table).is_empty(),
        "a column of figures: {:?}",
        walls(&table)
    );

    let wrapped = scene(|ui| {
        let help = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Help"));
        egui::Tooltip::for_widget(&help).width(200.0).show(|ui| {
            ui.label("Opens a short guide to every page of the app");
        });
    });
    let wall = walls(&wrapped);
    assert_eq!(wall.len(), 1, "{wall:?}");
    assert!(
        wall[0].1.starts_with("tooltip lead \"Opens a short guide")
            && wall[0].1.ends_with("wraps to 2 lines"),
        "{}",
        wall[0].1
    );
}

/// A legend whose second entry a hover faded, and a faint note no hover explains.
fn faded_legend(hover: Option<Pos2>) -> Scene {
    let mut frame = capture(SIZE, |ui| {
        page_bg(ui, Color32::WHITE);
        let ink = Color32::from_gray(40);
        ui.label(RichText::new("Home 3").color(ink));
        ui.label(RichText::new("Work 5").color(ink.gamma_multiply(0.3)));
        ui.label(RichText::new("Faint note").color(Color32::from_rgba_unmultiplied(200, 0, 0, 50)));
        let _ = ui.button("Save");
        ui.scope(|ui| {
            ui.set_opacity(0.5);
            ui.add_enabled(false, Button::new("Save all"))
        });
    });
    frame.hover = hover;
    build(&frame)
}

#[test]
fn text_a_hover_fades_reads_faded_not_low_contrast() {
    let faint = |s: &Scene| -> Vec<String> {
        kinds(s, "LOW_CONTRAST")
            .into_iter()
            .map(|(_, d)| d)
            .collect()
    };
    let hovered = faded_legend(Some(pos2(20.0, 10.0)));
    let text = rows(&hovered);
    assert!(text.contains("label \"Work 5\"(faded) @"), "{text}");
    assert!(text.contains("label \"Home 3\" @"), "{text}");
    assert!(text.contains(":button \"Save all\"(disabled) @"), "{text}");
    let flagged = faint(&hovered);
    assert!(
        flagged.iter().all(|d| !d.contains("Work 5"))
            && flagged.iter().any(|d| d.contains("Faint note")),
        "{flagged:?}"
    );
    let still = faded_legend(None);
    assert!(!rows(&still).contains("faded"), "no hover, no fade");
    assert!(
        faint(&still).iter().any(|d| d.contains("Work 5")),
        "{:?}",
        faint(&still)
    );
}

#[test]
fn a_row_that_is_one_button_lists_its_words_with_their_edges() {
    let s = scene(|ui| {
        let row = Button::new(("Buy milk", egui::Atom::grow(), "12"));
        ui.put(at(10.0, 10.0, 300.0, 22.0), row);
        ui.put(at(10.0, 40.0, 80.0, 22.0), Button::new("Plain"));
    });
    let text = rows(&s);
    let row = text
        .lines()
        .find(|l| l.contains("Buy milk"))
        .expect("the row");
    let parts = row.split_once(" [").map(|(_, p)| p).unwrap_or_default();
    assert!(
        parts.starts_with("\"Buy milk\" @") && parts.contains(", \"12\" @") && parts.ends_with(']'),
        "{row}"
    );
    let plain = text.lines().find(|l| l.contains("Plain")).expect("Plain");
    assert!(!plain.contains('['), "one run lists no parts: {plain}");
    let button = s
        .widgets
        .iter()
        .find(|w| w.name.contains("Buy milk"))
        .expect("row");
    let (milk, count) = (&button.parts[0], &button.parts[1]);
    assert!(
        count.1 - milk.2 > 100.0,
        "the gap between them shows: {:?}",
        button.parts
    );
}

/// A Help and a Save button, the pointer on Help, and a card on the tooltip order at `card`,
/// as apps draw rich hovers.
fn card_at(card: Pos2) -> Scene {
    let mut frame = capture(SIZE, move |ui| {
        page_bg(ui, Color32::WHITE);
        let _ = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Help"));
        let _ = ui.put(at(80.0, 10.0, 60.0, 20.0), Button::new("Save"));
        egui::Area::new(egui::Id::unique("card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(card)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_size(vec2(70.0, 30.0));
                    ui.label("Opens a guide");
                });
            });
    });
    frame.hover = Some(pos2(40.0, 20.0));
    build(&frame)
}

#[test]
fn a_tooltip_over_the_page_beside_what_it_explains_is_no_fault() {
    let s = card_at(pos2(75.0, 5.0));
    assert!(
        kinds(&s, "COVERED").is_empty(),
        "{:?}",
        kinds(&s, "COVERED")
    );
    let save = s.widgets.iter().find(|w| w.name == "Save").expect("Save");
    assert!(save.covered, "a click on it would still land on the card");
}

#[test]
fn a_tooltip_over_the_widget_it_explains_reads_covered() {
    let s = card_at(pos2(5.0, 5.0));
    let help = s.widgets.iter().find(|w| w.name == "Help").expect("Help");
    let covered = kinds(&s, "COVERED");
    assert_eq!(covered.len(), 1, "{covered:?}");
    assert!(
        covered[0]
            .1
            .starts_with("tooltip \"Opens a guide\" covers ")
            && covered[0].1.ends_with(&format!(
                "% of {} button \"Help\", what it is shown for",
                help.r#ref
            )),
        "{}",
        covered[0].1
    );
}

#[test]
fn a_card_over_the_bar_it_explains_reads_covered_and_over_another_does_not() {
    let over = kinds(&bar_card_at(pos2(15.0, 105.0)), "COVERED");
    assert_eq!(over.len(), 1, "{over:?}");
    assert!(
        over[0].1.starts_with("tooltip \"Rent\" covers ")
            && over[0]
                .1
                .ends_with("% of shape 40x80 y100 @20-60, what it is shown for"),
        "{}",
        over[0].1
    );
    let beside = kinds(&bar_card_at(pos2(195.0, 105.0)), "COVERED");
    assert!(beside.is_empty(), "{beside:?}");
}
