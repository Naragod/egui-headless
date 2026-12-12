//! Fault gallery 2: eight finance pages written blind to the flag code, each drawn clean or
//! with one planted fault.

use egui::{
    Align, Align2, Button, Checkbox, Color32, FontId, Label, Layout, ProgressBar, Rect, RichText,
    ScrollArea, Sense, TextEdit, TextWrapMode, Ui, UiBuilder, Vec2, Window, pos2, vec2,
};

pub const SIZE: Vec2 = vec2(800.0, 500.0);
pub const BG: Color32 = Color32::from_rgb(0xF6, 0xF4, 0xEF);
const INK: Color32 = Color32::from_rgb(0x1B, 0x2A, 0x4A);
const MUTED: Color32 = Color32::from_rgb(0x5A, 0x63, 0x77);
const CARD: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
const LINE: Color32 = Color32::from_rgb(0xDD, 0xD8, 0xCC);
const ACCENT: Color32 = Color32::from_rgb(0x3E, 0x6B, 0x8F);
const WARN: Color32 = Color32::from_rgb(0xFB, 0xE3, 0xB8);

pub struct Page2 {
    pub id: &'static str,
    pub fault: Option<&'static str>,
}

const IDS: [&str; 16] = [
    "q01", "q02", "q03", "q04", "q05", "q06", "q07", "q08", "q09", "q10", "q11", "q12", "q13",
    "q14", "q15", "q16",
];
/// (base page, has fault). Twins are never adjacent.
const ORDER: [(usize, bool); 16] = [
    (3, true),
    (0, false),
    (5, false),
    (1, true),
    (6, true),
    (2, false),
    (4, true),
    (7, false),
    (0, true),
    (3, false),
    (7, true),
    (1, false),
    (5, true),
    (4, false),
    (2, true),
    (6, false),
];
const FAULTS: [&str; 8] = [
    "placeholder_text",
    "wrong_order",
    "wrong_total",
    "unlabelled_control",
    "covered_control",
    "state_mismatch",
    "low_contrast_text",
    "duplicate_item",
];

pub fn pages() -> Vec<Page2> {
    ORDER
        .iter()
        .enumerate()
        .map(|(i, (base, faulty))| Page2 {
            id: IDS[i],
            fault: faulty.then_some(FAULTS[*base]),
        })
        .collect()
}

pub fn draw(ui: &mut Ui, page: &Page2) {
    ui.ctx().set_visuals(egui::Visuals::light());
    ui.painter()
        .rect_filled(Rect::from_min_size(pos2(0.0, 0.0), SIZE), 0.0, BG);
    let Some(slot) = IDS.iter().position(|id| *id == page.id) else {
        return;
    };
    let (base, faulty) = ORDER[slot];
    match base {
        0 => settings(ui, faulty),
        1 => ledger(ui, faulty),
        2 => goals(ui, faulty),
        3 => dialog(ui, faulty),
        4 => dashboard(ui, faulty),
        5 => budgets(ui, faulty),
        6 => chart(ui, faulty),
        _ => merchant(ui, faulty),
    }
}

// ---- helpers ----

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn txt(s: &str, size: f32, color: Color32) -> RichText {
    RichText::new(s).size(size).color(color)
}

fn label(ui: &mut Ui, r: Rect, s: &str, size: f32, color: Color32) {
    place(
        ui,
        r,
        Layout::left_to_right(Align::Center),
        txt(s, size, color),
    );
}

fn label_right(ui: &mut Ui, r: Rect, s: &str, size: f32, color: Color32) {
    place(
        ui,
        r,
        Layout::right_to_left(Align::Center),
        txt(s, size, color),
    );
}

/// One line of text that never wraps, laid out in `r`.
fn place(ui: &mut Ui, r: Rect, layout: Layout, text: RichText) {
    ui.new_child(UiBuilder::new().max_rect(r).layout(layout))
        .add(Label::new(text).wrap_mode(TextWrapMode::Extend));
}

fn button(ui: &mut Ui, r: Rect, s: &str) {
    ui.put(r, Button::new(txt(s, 13.0, INK)));
}

fn tab(ui: &mut Ui, r: Rect, on: bool, s: &str) {
    ui.put(r, Button::selectable(on, txt(s, 13.0, INK)));
}

fn card(ui: &mut Ui, r: Rect) {
    ui.painter().rect_filled(r, 6.0, CARD);
    ui.painter().rect_stroke(
        r,
        6.0,
        egui::Stroke::new(1.0, LINE),
        egui::StrokeKind::Inside,
    );
}

fn title(ui: &mut Ui, s: &str) {
    label(ui, rect(24.0, 14.0, 400.0, 30.0), s, 22.0, INK);
}

// ---- 0: settings form (fault: placeholder_text) ----

fn settings(ui: &mut Ui, faulty: bool) {
    title(ui, "Settings");
    let who = match faulty {
        true => "Signed in as {name}",
        false => "Signed in as Sam",
    };
    label(ui, rect(24.0, 48.0, 400.0, 20.0), who, 13.0, MUTED);
    for (i, s) in ["Profile", "Security", "Notifications", "Data"]
        .iter()
        .enumerate()
    {
        tab(
            ui,
            rect(24.0, 90.0 + i as f32 * 36.0, 140.0, 28.0),
            i == 0,
            s,
        );
    }
    card(ui, rect(190.0, 84.0, 586.0, 330.0));
    let mut form = ui.new_child(UiBuilder::new().max_rect(rect(214.0, 104.0, 540.0, 210.0)));
    egui::Grid::new("settings_grid")
        .num_columns(2)
        .spacing([24.0, 14.0])
        .show(&mut form, |g| {
            let fields = [
                ("Display name", "Sam"),
                ("Email address", "sam@example.com"),
                ("Currency", "CAD"),
                ("Home city", "Lisbon"),
                ("Week starts on", "Monday"),
            ];
            for (name, value) in fields {
                g.label(txt(name, 14.0, INK));
                let mut v = value.to_owned();
                g.add(TextEdit::singleline(&mut v).desired_width(300.0));
                g.end_row();
            }
        });
    let mut a = true;
    let mut b = false;
    let mut c1 = ui.new_child(UiBuilder::new().max_rect(rect(214.0, 326.0, 400.0, 24.0)));
    c1.add(Checkbox::new(
        &mut a,
        txt("Email me a monthly summary", 14.0, INK),
    ));
    let mut c2 = ui.new_child(UiBuilder::new().max_rect(rect(214.0, 356.0, 400.0, 24.0)));
    c2.add(Checkbox::new(
        &mut b,
        txt("Lock the app after 5 minutes idle", 14.0, INK),
    ));
    button(ui, rect(214.0, 436.0, 130.0, 30.0), "Save changes");
    button(ui, rect(356.0, 436.0, 90.0, 30.0), "Cancel");
}

// ---- 1: ledger in a scroll area (fault: wrong_order) ----

fn ledger(ui: &mut Ui, faulty: bool) {
    title(ui, "Transactions");
    label(
        ui,
        rect(24.0, 48.0, 300.0, 20.0),
        "Newest first, December 2026",
        13.0,
        MUTED,
    );
    button(ui, rect(540.0, 16.0, 70.0, 28.0), "Filter");
    button(ui, rect(622.0, 16.0, 154.0, 28.0), "Add transaction");
    let cols = [(8.0, "Date"), (98.0, "Merchant"), (316.0, "Category")];
    for (x, h) in cols {
        label(ui, rect(24.0 + x, 80.0, 150.0, 22.0), h, 12.0, MUTED);
    }
    label_right(ui, rect(604.0, 80.0, 140.0, 22.0), "Amount", 12.0, MUTED);
    let mut rows = vec![
        ("Dec 09", "Loblaws", "Groceries", "-$86.40"),
        ("Dec 09", "Tim Hortons", "Dining", "-$7.25"),
        ("Dec 08", "Shell", "Transport", "-$54.10"),
        ("Dec 07", "Netflix", "Subscriptions", "-$18.99"),
        ("Dec 07", "Payroll", "Income", "+$2,140.00"),
        ("Dec 06", "Metro", "Groceries", "-$61.32"),
        ("Dec 05", "Uber", "Transport", "-$23.50"),
        ("Dec 05", "IKEA", "Home", "-$149.00"),
        ("Dec 04", "Spotify", "Subscriptions", "-$11.99"),
        ("Dec 03", "Esso", "Transport", "-$48.75"),
        ("Dec 03", "Starbucks", "Dining", "-$6.80"),
        ("Dec 02", "Canadian Tire", "Home", "-$72.15"),
        ("Dec 01", "Rent", "Housing", "-$1,650.00"),
        ("Nov 30", "Sobeys", "Groceries", "-$94.05"),
        ("Nov 29", "Presto", "Transport", "-$40.00"),
        ("Nov 28", "Winners", "Shopping", "-$58.20"),
        ("Nov 27", "Pizza Pizza", "Dining", "-$24.60"),
        ("Nov 26", "Hydro", "Utilities", "-$88.12"),
    ];
    if faulty {
        rows.swap(8, 9);
    }
    let area = rect(24.0, 104.0, 752.0, 312.0);
    card(ui, area);
    let mut inner = ui.new_child(UiBuilder::new().max_rect(area));
    ScrollArea::vertical()
        .id_salt("ledger")
        .max_height(area.height())
        .auto_shrink(false)
        .vertical_scroll_offset(56.0)
        .show(&mut inner, |s| {
            for (i, (date, merchant, category, amount)) in rows.iter().enumerate() {
                let (r, _) = s.allocate_exact_size(vec2(730.0, 28.0), Sense::hover());
                if i % 2 == 1 {
                    s.painter()
                        .rect_filled(r, 0.0, Color32::from_rgb(0xF7, 0xF5, 0xEF));
                }
                label(
                    s,
                    Rect::from_min_size(r.min + vec2(8.0, 0.0), vec2(80.0, 28.0)),
                    date,
                    13.0,
                    INK,
                );
                label(
                    s,
                    Rect::from_min_size(r.min + vec2(98.0, 0.0), vec2(200.0, 28.0)),
                    merchant,
                    13.0,
                    INK,
                );
                label(
                    s,
                    Rect::from_min_size(r.min + vec2(316.0, 0.0), vec2(160.0, 28.0)),
                    category,
                    13.0,
                    MUTED,
                );
                label_right(
                    s,
                    Rect::from_min_size(r.min + vec2(540.0, 0.0), vec2(180.0, 28.0)),
                    amount,
                    13.0,
                    INK,
                );
            }
        });
    label(
        ui,
        rect(24.0, 432.0, 300.0, 20.0),
        "18 transactions this period",
        12.0,
        MUTED,
    );
}

// ---- 2: goals with progress bars (fault: wrong_total) ----

fn goals(ui: &mut Ui, faulty: bool) {
    title(ui, "Savings goals");
    let total = match faulty {
        true => "Total saved: $8,070 of $17,300",
        false => "Total saved: $8,700 of $17,300",
    };
    label(ui, rect(24.0, 48.0, 400.0, 20.0), total, 14.0, MUTED);
    button(ui, rect(666.0, 16.0, 110.0, 28.0), "New goal");
    let goals = [
        (
            "Emergency fund",
            4200.0,
            10000.0,
            "$4,200 of $10,000",
            "Due Dec 2027",
        ),
        (
            "Vacation trip",
            1350.0,
            3000.0,
            "$1,350 of $3,000",
            "Due Jul 2027",
        ),
        (
            "New laptop",
            900.0,
            1800.0,
            "$900 of $1,800",
            "Due Mar 2027",
        ),
        (
            "Tax bucket",
            2250.0,
            2500.0,
            "$2,250 of $2,500",
            "Due Apr 2027",
        ),
    ];
    for (i, (name, saved, target, amounts, due)) in goals.iter().enumerate() {
        let y = 90.0 + i as f32 * 92.0;
        card(ui, rect(24.0, y, 752.0, 80.0));
        label(ui, rect(40.0, y + 8.0, 300.0, 22.0), name, 16.0, INK);
        label(ui, rect(40.0, y + 32.0, 200.0, 18.0), due, 12.0, MUTED);
        label_right(ui, rect(400.0, y + 8.0, 220.0, 22.0), amounts, 13.0, MUTED);
        ui.put(
            rect(40.0, y + 52.0, 580.0, 18.0),
            ProgressBar::new(saved / target)
                .show_percentage()
                .desired_height(18.0),
        );
        button(ui, rect(660.0, y + 24.0, 100.0, 30.0), "Add funds");
    }
}

// ---- 3: confirmation dialog over a page (fault: unlabelled_control) ----

fn dialog(ui: &mut Ui, faulty: bool) {
    title(ui, "Accounts");
    let rows = [
        ("Chequing", "$2,340.18"),
        ("Savings", "$12,880.00"),
        ("Visa", "-$642.77"),
        ("TFSA", "$21,415.50"),
    ];
    for (i, (name, bal)) in rows.iter().enumerate() {
        let y = 70.0 + i as f32 * 52.0;
        card(ui, rect(24.0, y, 752.0, 44.0));
        label(ui, rect(40.0, y, 300.0, 44.0), name, 15.0, INK);
        label_right(ui, rect(400.0, y, 220.0, 44.0), bal, 15.0, INK);
        button(ui, rect(660.0, y + 8.0, 96.0, 28.0), "Delete");
    }
    ui.painter().rect_filled(
        rect(0.0, 0.0, SIZE.x, SIZE.y),
        0.0,
        Color32::from_black_alpha(70),
    );
    Window::new("Delete Chequing?")
        .fixed_pos(pos2(240.0, 292.0))
        .fixed_size(vec2(320.0, 130.0))
        .collapsible(false)
        .resizable(false)
        .show(ui.ctx(), |w| {
            w.add(
                Label::new(txt(
                    "This removes the account and its 214 transactions. It cannot be undone.",
                    13.0,
                    INK,
                ))
                .wrap(),
            );
            let mut also = false;
            w.add(Checkbox::new(
                &mut also,
                txt("Also delete exported files", 13.0, INK),
            ));
            w.horizontal(|h| {
                let cancel = match faulty {
                    true => "",
                    false => "Cancel",
                };
                h.add(Button::new(txt(cancel, 13.0, INK)).min_size(vec2(84.0, 28.0)));
                h.add(Button::new(txt("Delete account", 13.0, INK)).min_size(vec2(120.0, 28.0)));
            });
        });
}

// ---- 4: dashboard of cards (fault: covered_control) ----

fn dashboard(ui: &mut Ui, faulty: bool) {
    title(ui, "Overview, December 2026");
    button(ui, rect(540.0, 16.0, 110.0, 28.0), "Add account");
    button(ui, rect(662.0, 16.0, 114.0, 28.0), "Export report");
    let cards = [
        ("Net worth", "$84,210"),
        ("Spent this month", "$3,126"),
        ("Saved this month", "$1,044"),
        ("Budget left", "$474"),
    ];
    for (i, (name, value)) in cards.iter().enumerate() {
        let x = 24.0 + i as f32 * 192.0;
        card(ui, rect(x, 112.0, 176.0, 110.0));
        label(ui, rect(x + 14.0, 124.0, 150.0, 20.0), name, 13.0, MUTED);
        label(ui, rect(x + 14.0, 154.0, 150.0, 40.0), value, 28.0, INK);
    }
    card(ui, rect(24.0, 246.0, 752.0, 206.0));
    label(
        ui,
        rect(40.0, 256.0, 300.0, 24.0),
        "Top categories",
        16.0,
        INK,
    );
    let cats = [
        ("Groceries", "$642"),
        ("Rent", "$1,650"),
        ("Dining", "$318"),
        ("Transport", "$224"),
    ];
    for (i, (name, amount)) in cats.iter().enumerate() {
        let y = 292.0 + i as f32 * 38.0;
        label(ui, rect(40.0, y, 300.0, 28.0), name, 14.0, INK);
        label_right(ui, rect(560.0, y, 200.0, 28.0), amount, 14.0, INK);
    }
    // Drawn last so, when moved up, it sits on top of the buttons.
    let y = match faulty {
        true => 32.0,
        false => 62.0,
    };
    let banner = rect(400.0, y, 250.0, 32.0);
    ui.painter().rect_filled(banner, 4.0, WARN);
    label(
        ui,
        banner.shrink2(vec2(12.0, 0.0)),
        "Dining is 12% over budget",
        13.0,
        INK,
    );
}

// ---- 5: tab bar and budget table (fault: state_mismatch) ----

fn budgets(ui: &mut Ui, faulty: bool) {
    for (i, s) in ["Overview", "Accounts", "Budgets", "Reports"]
        .iter()
        .enumerate()
    {
        tab(
            ui,
            rect(24.0 + i as f32 * 108.0, 16.0, 100.0, 30.0),
            i == 2,
            s,
        );
    }
    for (i, s) in ["Month", "Quarter", "Year"].iter().enumerate() {
        tab(
            ui,
            rect(24.0 + i as f32 * 84.0, 62.0, 76.0, 26.0),
            i == 1,
            s,
        );
    }
    let heading = match faulty {
        true => "Budgets for December",
        false => "Budgets for Q4 2026",
    };
    label(ui, rect(24.0, 102.0, 500.0, 28.0), heading, 20.0, INK);
    card(ui, rect(24.0, 140.0, 752.0, 300.0));
    let xs = [40.0, 360.0, 480.0, 600.0];
    for (x, h) in xs.iter().zip(["Category", "Budget", "Spent", "Left"]) {
        label(ui, rect(*x, 148.0, 120.0, 22.0), h, 12.0, MUTED);
    }
    let rows = [
        ("Groceries", "$1,800", "$1,642", "$158"),
        ("Dining", "$750", "$812", "-$62"),
        ("Transport", "$600", "$455", "$145"),
        ("Subscriptions", "$180", "$165", "$15"),
        ("Home", "$900", "$742", "$158"),
        ("Fun", "$300", "$214", "$86"),
        ("Total", "$4,530", "$4,030", "$500"),
    ];
    for (i, row) in rows.iter().enumerate() {
        let y = 174.0 + i as f32 * 36.0;
        let ink = match i == 6 {
            true => INK,
            false => MUTED,
        };
        let size = match i == 6 {
            true => 14.0,
            false => 13.0,
        };
        for (x, cell) in xs.iter().zip([row.0, row.1, row.2, row.3]) {
            label(
                ui,
                rect(*x, y, 200.0, 30.0),
                cell,
                size,
                match *x == 40.0 {
                    true => INK,
                    false => ink,
                },
            );
        }
    }
}

// ---- 6: painter chart (fault: low_contrast_text) ----

fn chart(ui: &mut Ui, faulty: bool) {
    title(ui, "Monthly spending");
    tab(ui, rect(590.0, 16.0, 84.0, 28.0), true, "6 months");
    tab(ui, rect(682.0, 16.0, 94.0, 28.0), false, "12 months");
    card(ui, rect(24.0, 60.0, 752.0, 380.0));
    let p = ui.painter().clone();
    let (left, bottom, top) = (96.0, 390.0, 100.0);
    for i in 0..5 {
        let y = bottom - i as f32 * (bottom - top) / 4.0;
        p.line_segment(
            [pos2(left, y), pos2(760.0, y)],
            egui::Stroke::new(1.0, LINE),
        );
        let text = match i == 0 {
            true => "$0".to_owned(),
            false => format!("${i}k"),
        };
        p.text(
            pos2(left - 10.0, y),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(12.0),
            MUTED,
        );
    }
    let axis = match faulty {
        true => Color32::from_rgb(0xB9, 0xB4, 0xAA),
        false => MUTED,
    };
    let data = [
        ("Jul", 2650.0),
        ("Aug", 2980.0),
        ("Sep", 3120.0),
        ("Oct", 3640.0),
        ("Nov", 3210.0),
        ("Dec", 3126.0),
    ];
    for (i, (month, value)) in data.iter().enumerate() {
        let cx = 160.0 + i as f32 * 108.0;
        let h = value / 4000.0 * (bottom - top);
        p.rect_filled(
            Rect::from_min_max(pos2(cx - 28.0, bottom - h), pos2(cx + 28.0, bottom)),
            2.0,
            ACCENT,
        );
        p.text(
            pos2(cx, bottom - h - 4.0),
            Align2::CENTER_BOTTOM,
            format!("${}", group(*value as i64)),
            FontId::proportional(12.0),
            INK,
        );
        p.text(
            pos2(cx, bottom + 8.0),
            Align2::CENTER_TOP,
            month,
            FontId::proportional(13.0),
            axis,
        );
    }
    label(
        ui,
        rect(40.0, 414.0, 300.0, 20.0),
        "Average: $3,121 per month",
        13.0,
        MUTED,
    );
    let mut compare = false;
    let mut c = ui.new_child(UiBuilder::new().max_rect(rect(560.0, 410.0, 200.0, 24.0)));
    c.add(Checkbox::new(
        &mut compare,
        txt("Compare to last year", 13.0, INK),
    ));
}

fn group(n: i64) -> String {
    format!("{},{:03}", n / 1000, n % 1000)
}

// ---- 7: merchant detail with a side list (fault: duplicate_item) ----

fn merchant(ui: &mut Ui, faulty: bool) {
    label(ui, rect(24.0, 14.0, 240.0, 30.0), "Merchants", 20.0, INK);
    let fifth = match faulty {
        true => ("Sobeys", "$1,455"),
        false => ("Farm Boy", "$1,210"),
    };
    let list = [
        ("Loblaws", "$3,102"),
        ("Metro", "$2,418"),
        ("Costco", "$1,980"),
        ("Sobeys", "$1,455"),
        fifth,
        ("Shoppers", "$806"),
    ];
    for (i, (name, amount)) in list.iter().enumerate() {
        let r = rect(24.0, 56.0 + i as f32 * 40.0, 232.0, 34.0);
        ui.put(
            r,
            Button::selectable(i == 1, txt(name, 14.0, INK)).min_size(r.size()),
        );
        ui.painter().text(
            pos2(r.right() - 12.0, r.center().y),
            Align2::RIGHT_CENTER,
            amount,
            FontId::proportional(13.0),
            MUTED,
        );
    }
    label(ui, rect(290.0, 14.0, 300.0, 36.0), "Metro", 26.0, INK);
    label(
        ui,
        rect(290.0, 52.0, 320.0, 20.0),
        "Groceries, 24 visits since January",
        13.0,
        MUTED,
    );
    button(ui, rect(290.0, 84.0, 140.0, 28.0), "Change category");
    let mut hide = false;
    let mut c = ui.new_child(UiBuilder::new().max_rect(rect(446.0, 86.0, 200.0, 24.0)));
    c.add(Checkbox::new(
        &mut hide,
        txt("Hide from reports", 13.0, INK),
    ));
    label(
        ui,
        rect(290.0, 134.0, 200.0, 22.0),
        "Recent visits",
        15.0,
        INK,
    );
    let visits = [
        ("Dec 06", "$61.32"),
        ("Nov 29", "$104.18"),
        ("Nov 22", "$88.40"),
        ("Nov 15", "$97.66"),
        ("Nov 08", "$112.05"),
    ];
    card(ui, rect(290.0, 162.0, 270.0, 5.0 * 36.0 + 8.0));
    for (i, (date, amount)) in visits.iter().enumerate() {
        let y = 166.0 + i as f32 * 36.0;
        label(ui, rect(304.0, y, 100.0, 36.0), date, 13.0, INK);
        label_right(ui, rect(420.0, y, 126.0, 36.0), amount, 13.0, INK);
    }
    card(ui, rect(588.0, 56.0, 188.0, 180.0));
    let facts = [
        ("Total spent", "$2,418"),
        ("Average visit", "$100.75"),
        ("Last visit", "Dec 6"),
    ];
    for (i, (k, v)) in facts.iter().enumerate() {
        let y = 66.0 + i as f32 * 56.0;
        label(ui, rect(602.0, y, 160.0, 18.0), k, 12.0, MUTED);
        label(ui, rect(602.0, y + 18.0, 160.0, 26.0), v, 18.0, INK);
    }
}
