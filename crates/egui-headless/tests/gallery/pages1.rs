//! Fault gallery 1: one finance-style page, drawn clean or with one planted fault.

use egui::{
    Align, Align2, Button, Color32, FontId, Label, Layout, Pos2, Rect, RichText, Sense,
    TextWrapMode, UiBuilder, Vec2, pos2, vec2,
};

pub const SIZE: Vec2 = vec2(800.0, 500.0);
pub const BG: Color32 = Color32::from_rgb(0xF4, 0xEF, 0xE6);
pub const INK: Color32 = Color32::from_rgb(0x1B, 0x2A, 0x4A);
pub const MUTED: Color32 = Color32::from_rgb(0x5A, 0x63, 0x77);
const FAINT: Color32 = Color32::from_rgb(0xDE, 0xD7, 0xCB);
const CARD: Color32 = Color32::from_rgb(0xFB, 0xF8, 0xF2);
const BAR: Color32 = Color32::from_rgb(0x3E, 0x6B, 0x8F);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    Cut,
    Elided,
    Overlap,
    Contrast,
    Offscreen,
    WrongTab,
    Unlabelled,
    Misaligned,
}

pub const FAULTS: [Fault; 8] = [
    Fault::Cut,
    Fault::Elided,
    Fault::Overlap,
    Fault::Contrast,
    Fault::Offscreen,
    Fault::WrongTab,
    Fault::Unlabelled,
    Fault::Misaligned,
];

impl Fault {
    pub fn key(self) -> &'static str {
        match self {
            Fault::Cut => "cut_off_text",
            Fault::Elided => "truncated_with_ellipsis",
            Fault::Overlap => "overlapping_text",
            Fault::Contrast => "low_contrast_text",
            Fault::Offscreen => "past_window_edge",
            Fault::WrongTab => "state_mismatch",
            Fault::Unlabelled => "unlabelled_control",
            Fault::Misaligned => "misaligned_row",
        }
    }
}

/// One page's content. Each page index gets its own merchants, so twins differ from other pages.
pub struct Page {
    pub index: usize,
    pub fault: Option<Fault>,
    /// Each fault shrinks to the smallest size a careful reviewer still files.
    pub subtle: bool,
}

const SETS: [[(&str, &str); 6]; 8] = [
    [
        ("Loblaws", "$412.30"),
        ("Tim Hortons", "$84.10"),
        ("Shell", "$96.55"),
        ("Netflix", "$18.99"),
        ("IKEA", "$249.00"),
        ("Uber", "$42.17"),
    ],
    [
        ("Metro", "$301.44"),
        ("Starbucks", "$63.20"),
        ("Esso", "$88.02"),
        ("Spotify", "$11.99"),
        ("Canadian Tire", "$134.86"),
        ("Lyft", "$27.40"),
    ],
    [
        ("Sobeys", "$288.10"),
        ("Second Cup", "$22.75"),
        ("Petro-Canada", "$101.30"),
        ("Disney Plus", "$14.99"),
        ("Home Depot", "$310.12"),
        ("TTC", "$156.00"),
    ],
    [
        ("No Frills", "$190.66"),
        ("A&W", "$31.48"),
        ("Costco Gas", "$77.91"),
        ("Crave", "$22.99"),
        ("Best Buy", "$529.99"),
        ("Via Rail", "$88.00"),
    ],
    [
        ("FreshCo", "$154.20"),
        ("McDonald's", "$19.84"),
        ("Ultramar", "$69.13"),
        ("Apple", "$4.99"),
        ("Staples", "$61.45"),
        ("Presto", "$50.00"),
    ],
    [
        ("Farm Boy", "$233.09"),
        ("Pizza Pizza", "$38.60"),
        ("Husky", "$58.77"),
        ("YouTube", "$13.99"),
        ("Winners", "$92.31"),
        ("Bixi", "$12.00"),
    ],
    [
        ("Longo's", "$267.35"),
        ("Harvey's", "$24.15"),
        ("Circle K", "$64.40"),
        ("Audible", "$16.95"),
        ("Indigo", "$47.80"),
        ("GO Transit", "$73.25"),
    ],
    [
        ("Whole Foods", "$198.72"),
        ("Subway", "$15.62"),
        ("Pioneer", "$71.09"),
        ("Amazon Prime", "$9.99"),
        ("Sport Chek", "$118.40"),
        ("Air Canada", "$612.00"),
    ],
];
const LONG_NAMES: [&str; 2] = [
    "Tim Hortons Café Downtown Lisbon",
    "Saint-Hubert Rôtisserie Express Plateau",
];
const SUBTLE_NAMES: [&str; 2] = [
    "Canadian Tire Gas Bar Main",
    "Saint-Hubert Rôtisserie Expre",
];
const SUBTLE_FAINT: Color32 = Color32::from_rgb(0x78, 0x7C, 0x85);
const TABS: [&str; 3] = ["This month", "Last 12 months", "All time"];

pub fn draw(ui: &mut egui::Ui, page: &Page) {
    let (f, s) = (page.fault, page.subtle);
    let set = SETS[page.index % SETS.len()];
    ui.painter()
        .rect_filled(Rect::from_min_size(Pos2::ZERO, SIZE), 0.0, BG);
    tabs(ui, f, page.index % 2);
    top_buttons(ui, f, s);
    place_list(ui, f, s, &set);
    category_card(ui, f, s, set[0].1);
    footer(ui, f, s);
}

/// The title, the period tabs, and the heading that names the selected one.
fn tabs(ui: &mut egui::Ui, f: Option<Fault>, selected_tab: usize) {
    left(
        ui,
        Rect::from_min_size(pos2(16.0, 10.0), vec2(200.0, 26.0)),
        Label::new(RichText::new("Merchants").size(20.0).color(INK)),
    );
    for (i, tab) in TABS.iter().enumerate() {
        let r = Rect::from_min_size(pos2(16.0 + i as f32 * 120.0, 44.0), vec2(112.0, 24.0));
        ui.put(
            r,
            Button::selectable(i == selected_tab, RichText::new(*tab).size(13.0).color(INK)),
        );
    }
    let heading_tab = match f {
        Some(Fault::WrongTab) => 1 - selected_tab,
        _ => selected_tab,
    };
    let heading = ["Spending this month", "Spending in the last 12 months"][heading_tab];
    left(
        ui,
        Rect::from_min_size(pos2(16.0, 76.0), vec2(300.0, 20.0)),
        Label::new(RichText::new(heading).size(15.0).color(INK)),
    );
}

fn top_buttons(ui: &mut egui::Ui, f: Option<Fault>, s: bool) {
    let export_x = match (f == Some(Fault::Offscreen), s) {
        (true, false) => 748.0,
        (true, true) => 720.0,
        _ => 700.0,
    };
    ui.put(
        Rect::from_min_size(pos2(612.0, 44.0), vec2(80.0, 24.0)),
        Button::new(RichText::new("Filter").size(13.0).color(INK)),
    );
    ui.put(
        Rect::from_min_size(pos2(export_x, 44.0), vec2(84.0, 24.0)),
        Button::new(RichText::new("Export").size(13.0).color(INK)),
    );
    let gear = Rect::from_min_size(pos2(520.0, 44.0), vec2(80.0, 24.0));
    match f {
        Some(Fault::Unlabelled) => {
            let r = ui.allocate_rect(gear, Sense::click());
            ui.painter().circle_filled(r.rect.center(), 8.0, MUTED);
            ui.painter().circle_filled(r.rect.center(), 3.5, BG);
        }
        _ => {
            ui.put(
                gear,
                Button::new(RichText::new("Settings").size(13.0).color(INK)),
            );
        }
    }
}

/// The place list: name column 150 wide, amounts right-aligned to x = 300.
fn place_list(ui: &mut egui::Ui, f: Option<Fault>, s: bool, set: &[(&str, &str); 6]) {
    let list = Rect::from_min_size(pos2(16.0, 108.0), vec2(300.0, 6.0 * 36.0 + 8.0));
    ui.painter().rect_filled(list, 6.0, CARD);
    for (row, (name, amount)) in set.iter().enumerate() {
        let y = 116.0 + row as f32 * 36.0;
        let col = Rect::from_min_size(pos2(28.0, y), vec2(150.0, 22.0));
        let name_text = row_name(f, s, row, name);
        let name_label = Label::new(RichText::new(name_text.as_str()).size(13.0).color(INK));
        match (f, row) {
            (Some(Fault::Cut), 1) => {
                let mut child = ui.new_child(UiBuilder::new().max_rect(col));
                child.set_clip_rect(col);
                left(
                    &mut child,
                    Rect::from_min_size(col.min, vec2(260.0, 22.0)),
                    name_label.wrap_mode(TextWrapMode::Extend),
                );
            }
            (Some(Fault::Elided), 2) => left(ui, col, name_label.truncate()),
            _ => left(ui, col, name_label),
        }
        let shift = match (f, row, s) {
            (Some(Fault::Misaligned), 3, true) => 2.0,
            (Some(Fault::Misaligned), 3, false) => 9.0,
            _ => 0.0,
        };
        let amount_rect = Rect::from_min_size(pos2(200.0 + shift, y), vec2(100.0, 22.0));
        right(
            ui,
            amount_rect,
            Label::new(RichText::new(*amount).size(13.0).color(INK)),
        );
    }
}

/// The category card on the right: a total beside its heading, and a bar chart.
fn category_card(ui: &mut egui::Ui, f: Option<Fault>, s: bool, total: &str) {
    let card = Rect::from_min_size(pos2(340.0, 108.0), vec2(440.0, 224.0));
    ui.painter().rect_filled(card, 6.0, CARD);
    left(
        ui,
        Rect::from_min_size(pos2(356.0, 120.0), vec2(120.0, 20.0)),
        Label::new(RichText::new("Groceries").size(15.0).color(INK)),
    );
    let total_pos = match (f == Some(Fault::Overlap), s) {
        (true, false) => pos2(400.0, 122.0),
        (true, true) => pos2(417.0, 120.0),
        _ => pos2(660.0, 120.0),
    };
    left(
        ui,
        Rect::from_min_size(total_pos, vec2(104.0, 20.0)),
        Label::new(RichText::new(total).size(15.0).color(INK)),
    );
    for (i, h) in [60.0, 110.0, 80.0, 140.0, 95.0, 120.0].iter().enumerate() {
        let x = 372.0 + i as f32 * 64.0;
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(x, 312.0 - h), pos2(x + 36.0, 312.0)),
            2.0,
            BAR,
        );
    }
}

fn footer(ui: &mut egui::Ui, f: Option<Fault>, s: bool) {
    let footer_color = match (f == Some(Fault::Contrast), s) {
        (true, false) => FAINT,
        (true, true) => SUBTLE_FAINT,
        _ => MUTED,
    };
    left(
        ui,
        Rect::from_min_size(pos2(16.0, 470.0), vec2(320.0, 18.0)),
        Label::new(
            RichText::new("6 places · December 2026 · CAD")
                .size(12.0)
                .color(footer_color),
        ),
    );
    ui.painter().text(
        pos2(780.0, 476.0),
        Align2::RIGHT_CENTER,
        "Updated today",
        FontId::proportional(12.0),
        MUTED,
    );
}

fn row_name(f: Option<Fault>, s: bool, row: usize, name: &str) -> String {
    let names = match s {
        true => SUBTLE_NAMES,
        false => LONG_NAMES,
    };
    match (f, row) {
        (Some(Fault::Cut), 1) => names[0].to_owned(),
        (Some(Fault::Elided), 2) => names[1].to_owned(),
        _ => name.to_owned(),
    }
}

fn left(ui: &mut egui::Ui, rect: Rect, label: Label) {
    place(ui, rect, Layout::left_to_right(Align::Center), label);
}

fn right(ui: &mut egui::Ui, rect: Rect, label: Label) {
    place(ui, rect, Layout::right_to_left(Align::Center), label);
}

fn place(ui: &mut egui::Ui, rect: Rect, layout: Layout, label: Label) {
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout))
        .add(label);
}
