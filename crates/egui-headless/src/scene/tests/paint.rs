//! Boxes and rows read from the paint.

use super::*;

/// Rows whose "Pick one" button paints nothing until its row is hovered, and whose "Clear"
/// button paints its words with no ink.
fn rows_with_hover_buttons() -> Scene {
    scene(|ui| {
        for i in 0..3 {
            ui.horizontal(|ui| {
                ui.label(format!("Item {i}"));
                ui.scope(|ui| {
                    ui.set_opacity(0.0);
                    let _ = ui.button("Pick one");
                });
                let clear = egui::RichText::new("Clear").color(Color32::TRANSPARENT);
                let _ = ui.add(Button::new(clear).frame(false));
            });
        }
    })
}

#[test]
fn a_control_that_paints_nothing_stays_out_of_the_rows() {
    let s = rows_with_hover_buttons();
    let text = rows(&s);
    assert!(!text.contains("Pick one"), "{text}");
    assert!(
        !text.contains("Clear"),
        "words drawn with no ink draw nothing: {text}"
    );
    assert!(
        text.contains("6 more widgets drawn with no paint"),
        "{text}"
    );
    let found = find(&s, "Pick one");
    assert!(found.contains(":button \"Pick one\"(unpainted)"), "{found}");
    let found = find(&s, "Clear");
    assert!(found.contains(":button \"Clear\"(unpainted)"), "{found}");
    assert!(kinds(&s, "UNLABELLED").is_empty(), "{:?}", s.flags);
}

/// A row whose star button draws its frame and words wholly transparent until hovered, as a
/// control shown only under the pointer is drawn while the pointer is away; and whose blank
/// button draws only spaces.
fn row_with_ghost_star(rest: Color32) -> Scene {
    scene(move |ui| {
        ui.horizontal(|ui| {
            ui.label("Groceries");
            let star = ui.put(at(120.0, 8.0, 24.0, 20.0), Button::new("").frame(false));
            ui.painter().rect(
                star.rect,
                3.0,
                rest,
                egui::Stroke::new(1.0, rest),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                star.rect.center(),
                egui::Align2::CENTER_CENTER,
                "\u{2726}",
                egui::FontId::proportional(14.0),
                rest,
            );
            let _ = ui.put(at(160.0, 8.0, 40.0, 20.0), Button::new("   ").frame(false));
        });
    })
}

#[test]
fn a_control_drawn_with_no_ink_reads_unpainted() {
    let s = row_with_ghost_star(Color32::TRANSPARENT);
    let ghosts: Vec<&Widget> = s.widgets.iter().filter(|w| w.role == "button").collect();
    assert_eq!(ghosts.len(), 2, "{}", rows(&s));
    assert!(ghosts.iter().all(|w| w.unpainted), "{ghosts:?}");
    assert!(!rows(&s).contains(":button"), "{}", rows(&s));
    let shown = row_with_ghost_star(Color32::from_gray(90));
    let star = shown
        .widgets
        .iter()
        .find(|w| w.role == "button" && w.rect.min.x < 150.0)
        .expect("the star");
    assert!(!star.unpainted, "{star:?}");
}

#[test]
fn turned_text_reads_in_the_box_it_fills() {
    let s = scene(|ui| {
        let galley = ui.painter().layout_no_wrap(
            "Monthly spending".to_owned(),
            egui::FontId::proportional(14.0),
            Color32::WHITE,
        );
        let side = egui::epaint::TextShape::new(pos2(380.0, 200.0), galley, Color32::WHITE)
            .with_angle(-std::f32::consts::FRAC_PI_2);
        ui.painter().add(side);
    });
    assert!(s.flags.is_empty(), "{:?}", s.flags);
    let item = s
        .widgets
        .iter()
        .find(|w| w.name == "Monthly spending")
        .expect("the label");
    let screen = Rect::from_min_size(Pos2::ZERO, SIZE);
    assert!(screen.contains_rect(item.rect), "{:?}", item.rect);
    assert!(item.rect.height() > item.rect.width(), "{:?}", item.rect);
}

#[test]
fn a_picker_label_sits_where_its_words_are_drawn() {
    let s = scene(|ui| {
        egui::ComboBox::from_label("List")
            .selected_text("Home")
            .show_ui(ui, |_| {});
    });
    let picker = s
        .widgets
        .iter()
        .find(|w| w.role == "combobox")
        .expect("the picker");
    let label = s
        .widgets
        .iter()
        .find(|w| w.role == "label" && w.name == "List")
        .expect("the label");
    let words = s
        .texts
        .iter()
        .find(|t| t.text == "List")
        .expect("the words");
    assert!(
        label.rect.min.x >= picker.rect.max.x,
        "{:?} vs {:?}",
        label.rect,
        picker.rect
    );
    assert!(
        (label.rect.min - words.rect.min).length() < 0.5,
        "{:?} vs {:?}",
        label.rect,
        words.rect
    );
    assert!(
        (label.rect.max - words.rect.max).length() < 0.5,
        "{:?} vs {:?}",
        label.rect,
        words.rect
    );
}

#[test]
fn a_filled_band_reads_as_a_filled_shape() {
    let s = scene(|ui| {
        let points = (0..=4)
            .map(|i| egui::epaint::BandPoint::new(20.0 + 40.0 * i as f32, 30.0..=50.0))
            .collect();
        let band = egui::epaint::BandShape::new(points, NAVY, egui::Stroke::NONE);
        ui.painter().add(band);
    });
    let band = s
        .fills
        .iter()
        .find(|f| f.kind == FillKind::Shape)
        .expect("the band");
    assert!(
        (band.rect.min - pos2(20.0, 30.0)).length() < 1.0,
        "{:?}",
        band.rect
    );
    assert!(
        (band.rect.max - pos2(180.0, 50.0)).length() < 1.0,
        "{:?}",
        band.rect
    );
}

#[test]
fn a_cleared_hole_reads_as_paint_the_scene_cannot_see() {
    let flags = faint(|ui| {
        let hole = at(20.0, 20.0, 200.0, 60.0);
        ui.painter().add(egui::Shape::Clear(hole));
        words_at(ui, hole.center(), "Map view", Color32::from_gray(250));
    });
    assert!(flags.is_empty(), "{flags:?}");
    let s = scene(|ui| {
        ui.painter()
            .add(egui::Shape::Clear(at(20.0, 20.0, 200.0, 60.0)));
    });
    let hole = s
        .widgets
        .iter()
        .find(|w| w.role == "canvas")
        .expect("the hole");
    assert_eq!(hole.rect, at(20.0, 20.0, 200.0, 60.0));
}

#[test]
fn blank_words_on_a_background_read_as_a_fill() {
    let s = scene(|ui| {
        let mut job = egui::text::LayoutJob::default();
        let format = egui::TextFormat {
            background: NAVY,
            ..Default::default()
        };
        job.append("    ", 0.0, format);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter()
            .galley(pos2(50.0, 50.0), galley, Color32::BLACK);
    });
    let fill = s
        .fills
        .iter()
        .find(|f| f.color == NAVY)
        .expect("the background");
    assert_eq!(fill.kind, FillKind::Color);
    assert!(
        fill.rect.contains(pos2(55.0, 55.0)) && fill.rect.width() > 10.0,
        "{:?}",
        fill.rect
    );
}

#[test]
fn a_layer_scaled_after_layout_reads_where_it_is_drawn() {
    let s = scene(|ui| {
        let area = egui::Area::new(egui::Id::unique("growing"))
            .fixed_pos(pos2(100.0, 100.0))
            .show(ui.ctx(), |ui| ui.label("Growing popup"));
        let half = egui::emath::TSTransform::new(vec2(50.0, 50.0), 0.5);
        ui.ctx()
            .transform_layer_shapes_after_rounding(area.response.layer_id, half);
    });
    let words = s
        .texts
        .iter()
        .find(|t| t.text == "Growing popup")
        .expect("the words");
    assert!(
        (words.rect.min - pos2(100.0, 100.0)).length() < 1.0,
        "{:?}",
        words.rect
    );
    assert!(words.rect.height() < 10.0, "{:?}", words.rect);
}

/// A chart drawn with the painter on one clickable box named for its slices, as a ring is:
/// a bar, and callouts painted at `callouts`, each its words and its place in the box.
fn painted_chart(callouts: &'static [(&'static str, f32, f32)]) -> Scene {
    chart_with_bar_last(callouts, false)
}

/// [`painted_chart`]; with `bar_last`, the bar is painted after the callouts.
fn chart_with_bar_last(callouts: &'static [(&'static str, f32, f32)], bar_last: bool) -> Scene {
    scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        let (rect, response) = ui.allocate_exact_size(vec2(300.0, 160.0), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Spending: Groceries, Rent")
        });
        let painter = ui.painter_at(rect);
        let bar = Rect::from_min_size(rect.min + vec2(120.0, 40.0), vec2(40.0, 80.0));
        let ink = Color32::from_rgb(40, 90, 160);
        if !bar_last {
            painter.rect_filled(bar, 0.0, ink);
        }
        for (words, x, y) in callouts {
            painter.text(
                rect.min + vec2(*x, *y),
                egui::Align2::LEFT_TOP,
                *words,
                egui::FontId::proportional(13.0),
                Color32::from_gray(30),
            );
        }
        if bar_last {
            painter.rect_filled(bar, 0.0, ink);
        }
    })
}

#[test]
fn painted_chart_labels_read_as_rows_with_their_own_edges() {
    let s = painted_chart(&[("Groceries", 10.0, 10.0), ("Rent", 220.0, 130.0)]);
    let text = rows(&s);
    let chart = s
        .widgets
        .iter()
        .find(|w| w.role == "button")
        .expect("the chart");
    assert!(
        text.contains(&format!(
            "{}:button \"Spending: Groceries, Rent\" @",
            chart.r#ref
        )),
        "{text}"
    );
    let groceries = text
        .lines()
        .find(|l| l.contains("text \"Groceries\""))
        .unwrap_or_else(|| panic!("a row of its own: {text}"));
    let x = chart.rect.min.x;
    assert!(
        groceries.starts_with(&format!("y{:.0} |", chart.rect.min.y + 10.0))
            && groceries.contains(&format!("@{:.0}-", x + 10.0)),
        "{groceries}"
    );
    assert!(
        text.contains(&format!("text \"Rent\" @{:.0}-", x + 220.0)),
        "{text}"
    );
    assert!(chart.parts.is_empty(), "{:?}", chart.parts);
}

#[test]
fn painted_labels_on_one_chart_that_touch_read_overlap() {
    let s = painted_chart(&[("Groceries", 10.0, 10.0), ("Rent", 40.0, 14.0)]);
    let overlap = kinds(&s, "OVERLAP");
    assert!(
        overlap
            .iter()
            .any(|(_, d)| d.starts_with("\"Groceries\" and \"Rent\"")),
        "{overlap:?}"
    );
    let apart = painted_chart(&[("Groceries", 10.0, 10.0), ("Rent", 220.0, 130.0)]);
    assert!(
        kinds(&apart, "OVERLAP").is_empty(),
        "{:?}",
        kinds(&apart, "OVERLAP")
    );
}

#[test]
fn a_painted_label_under_a_later_bar_reads_covered() {
    let s = chart_with_bar_last(&[("Groceries", 125.0, 60.0), ("Rent", 220.0, 130.0)], true);
    let covered = kinds(&s, "COVERED");
    assert_eq!(covered.len(), 1, "{covered:?}");
    assert!(
        covered[0].1.starts_with("text \"Groceries\" y")
            && covered[0].1.contains("% hidden under later paint"),
        "{}",
        covered[0].1
    );
    let clear = chart_with_bar_last(&[("Groceries", 10.0, 10.0), ("Rent", 220.0, 130.0)], true);
    assert!(
        kinds(&clear, "COVERED").is_empty(),
        "{:?}",
        kinds(&clear, "COVERED")
    );
}

#[test]
fn painted_shapes_read_as_rows_with_their_size_and_backgrounds_stay_out() {
    let s = scene(|ui| {
        page_bg(ui, Color32::WHITE);
        let blue = Color32::from_rgb(40, 90, 160);
        let painter = ui.painter();
        painter.rect_filled(at(20.0, 40.0, 30.0, 80.0), 0.0, blue);
        painter.circle_filled(pos2(150.0, 80.0), 20.0, blue);
        painter.rect_filled(at(200.0, 40.0, 8.0, 8.0), 0.0, blue);
        painter.rect_filled(at(240.0, 40.0, 120.0, 30.0), 4.0, Color32::LIGHT_GRAY);
        painter.text(
            pos2(250.0, 45.0),
            egui::Align2::LEFT_TOP,
            "Card",
            egui::FontId::proportional(13.0),
            Color32::BLACK,
        );
        // A header band a clip trims to the part right of its words.
        let band = at(20.0, 200.0, 300.0, 28.0);
        let trimmed = painter.with_clip_rect(at(200.0, 200.0, 120.0, 28.0));
        trimmed.rect_filled(band, 0.0, Color32::LIGHT_GRAY);
        painter.text(
            pos2(30.0, 205.0),
            egui::Align2::LEFT_TOP,
            "Date",
            egui::FontId::proportional(13.0),
            Color32::BLACK,
        );
    });
    let text = rows(&s);
    assert!(text.contains("y40 | shape 30x80 \"\" @20-50"), "{text}");
    assert!(text.contains("shape 40x40 \"\" @130-170"), "{text}");
    assert_eq!(
        text.matches("shape ").count(),
        2,
        "no swatch, card, or band: {text}"
    );
    let edges = edges(&s, &Filter::default());
    assert!(!edges.contains("shape"), "{edges}");
}

#[test]
fn a_bar_under_a_cards_words_still_reads_as_a_shape() {
    let text = rows(&bar_card_at(pos2(15.0, 105.0)));
    assert!(
        text.contains("y100 | shape 40x80 \"\"(covered) @20-60"),
        "{text}"
    );
}
