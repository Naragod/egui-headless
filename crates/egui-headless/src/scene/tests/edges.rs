//! Shared edges and near misses.

use super::*;

/// A column of four labels at x 20, a switch 7 pt right of it, and a label far off.
fn column_with_a_stray(stray_x: f32) -> Scene {
    scene(move |ui| {
        for (i, name) in ["Rent", "Food", "Travel", "Gifts"].iter().enumerate() {
            put_label(
                ui,
                at(20.0, 40.0 + 25.0 * i as f32, 120.0, 20.0),
                Label::new(*name),
            );
        }
        let mut on = true;
        ui.put(
            at(stray_x, 10.0, 60.0, 20.0),
            egui::Checkbox::new(&mut on, "On"),
        );
        put_label(ui, at(220.0, 10.0, 80.0, 20.0), Label::new("Total"));
    })
}

#[test]
fn edges_list_shared_lines_and_call_out_a_near_miss() {
    let s = column_with_a_stray(27.0);
    let text = edges(&s, &Filter::default());
    assert!(
        text.lines()
            .any(|l| l.starts_with("left x20: 4 boxes, y42-132, first label \"Rent\" y42")),
        "{text}"
    );
    let miss = text
        .lines()
        .find(|l| l.starts_with("! near miss: "))
        .expect("a near miss");
    assert!(
        miss.contains("checkbox \"On\" y10 left edge x27 is 7 pt right of the left x20 that 4 boxes share, y42-132"),
        "{miss}"
    );
    assert_eq!(text.matches("near miss").count(), 1, "{text}");
    let aligned = edges(&column_with_a_stray(20.0), &Filter::default());
    assert!(!aligned.contains("near miss"), "{aligned}");
    assert!(aligned.contains("left x20: 5 boxes"), "{aligned}");
    let part = edges(
        &s,
        &Filter {
            region: Some(at(0.0, 0.0, 400.0, 34.0)),
            ..Filter::default()
        },
    );
    assert!(
        !part.contains("Rent") && !part.contains("near miss"),
        "{part}"
    );
}

#[test]
fn edges_count_an_outlined_control_once() {
    let s = scene(|ui| {
        for y in [20.0, 60.0] {
            ui.put(at(20.0, y, 80.0, 24.0), Button::new("Pay"));
            let outline = egui::Stroke::new(1.0, Color32::BLACK);
            let kind = egui::StrokeKind::Inside;
            ui.painter()
                .rect_stroke(at(20.0, y, 80.0, 24.0), 0.0, outline, kind);
        }
    });
    let text = edges(&s, &Filter::default());
    assert!(text.contains("left x20: 2 boxes"), "{text}");
}

#[test]
fn edges_skip_an_inset_in_a_frame_and_words_on_another_layer() {
    let s = scene(|ui| {
        for (i, name) in ["Rent", "Food", "Travel"].iter().enumerate() {
            put_label(
                ui,
                at(20.0, 120.0 + 25.0 * i as f32, 120.0, 20.0),
                Label::new(*name),
            );
        }
        let mut card = ui.new_child(UiBuilder::new().max_rect(at(20.0, 10.0, 200.0, 40.0)));
        egui::Frame::group(card.style()).show(&mut card, |ui| ui.label("Drop a file here"));
        let mut tip = ui.new_child(UiBuilder::new().max_rect(at(200.0, 10.0, 150.0, 100.0)));
        egui::Frame::group(tip.style()).show(&mut tip, |ui| {
            for line in ["Open", "Done", "Late"] {
                ui.label(line);
            }
        });
        Window::new("Note")
            .fixed_pos(pos2(17.0, 200.0))
            .show(ui.ctx(), |ui| ui.label("Saved"));
    });
    let text = edges(&s, &Filter::default());
    assert!(
        text.contains("left x20: 4 boxes"),
        "the frame joins the column: {text}"
    );
    assert!(!text.contains("near miss"), "{text}");
}
