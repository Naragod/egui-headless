//! The frame loop's one frame: agent input in, the app's `logic` and `ui`, its output kept, and the
//! waits between frames.

use super::{Deadline, Runner};
use crate::input::FrameInput;
use crate::journal::{Journal, lock};
use crate::keyboard::{self, Ask, Seen};
use crate::scene::{self, Scene};
use crate::server::Msg;
use crate::surface::{self, Pointer};
use egui::{Pos2, Rect};
use egui_kittest::TestRenderer as _;
use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// One frame of a 60 Hz display: the fastest the loop runs, as vsync paces a window.
pub(super) const FRAME: Duration = Duration::from_micros(16_667);
/// A repaint due sooner than this keeps a read from calling the screen settled.
const SOON: Duration = Duration::from_millis(50);

impl<A: eframe::App> Runner<A> {
    /// One frame: the next queued input in, the app's frame, its output kept.
    pub(super) fn step(&mut self) {
        *lock(&self.deadline) = None;
        let input = self.queue.pop_front().unwrap_or_default();
        self.note_pointer(&input.events);
        let raw = self.raw_input(input);
        keyboard::tell(&self.ctx, self.keyboard.is_up());
        let mut out = self.run_app(raw);
        self.take_textures(&mut out.textures_delta);
        self.keep_platform_output(&mut out);
        let scene = self.capture(&mut out);
        self.turn.changed = self.turn.changed || scene::rows_differ(&self.latest, &scene);
        let clicked = self.ctx.interaction_snapshot(|s| s.clicked);
        self.turn.clicked = clicked.or(self.turn.clicked);
        self.latest = scene;
        self.note_seen();
        self.last_output = out;
        self.move_keyboard();
    }

    /// Raises or drops the device's keyboard by what the last frame showed, for the next one.
    fn move_keyboard(&mut self) {
        if self.bars().is_none() {
            return;
        }
        let seen = Seen {
            ask: Ask::of(self.last_output.platform_output.ime.as_ref()),
            focus: self.ctx.memory(|m| m.focused()),
            finger_down: self.ctx.input(|i| i.pointer.any_down() || i.any_touches()),
        };
        let was = self.keyboard;
        self.keyboard = was.after(&seen);
        if self.keyboard.is_up() != was.is_up() || self.keyboard.is_counting() {
            self.ctx.request_repaint();
        }
    }

    /// Hands the frame's textures to the renderer. The ones it lets go of are freed a frame
    /// later, or once a held picture is drawn: egui frees them after painting, and a picture
    /// paints this frame later.
    fn take_textures(&mut self, delta: &mut egui::TexturesDelta) {
        if !self.holds_picture {
            let mut old = egui::TexturesDelta::default();
            old.free.extend(self.let_go.drain(..));
            self.renderer.handle_delta(&mut old);
        }
        self.let_go.extend(delta.free.drain());
        self.renderer.handle_delta(delta);
    }

    /// Notes when the pointer last moved and what moved it, for tooltips and for typing.
    fn note_pointer(&mut self, events: &[egui::Event]) {
        if events.iter().any(|e| matches!(e, egui::Event::PointerGone)) {
            self.last_pointer = None;
            return;
        }
        if !events.iter().any(is_pointer) {
            return;
        }
        self.last_pointer = Some(Instant::now());
        self.pointed_with = match events
            .iter()
            .any(|e| matches!(e, egui::Event::Touch { .. }))
        {
            true => Pointer::Finger,
            false => Pointer::Mouse,
        };
    }

    /// The app's part of a frame, timed: its input hook, `logic` then `ui`, its output hook.
    /// The watchdog sees this as the app's own code holding the UI thread.
    fn run_app(&mut self, mut raw: egui::RawInput) -> egui::FullOutput {
        let began = Instant::now();
        self.last_step = began;
        let (app, frame, ctx) = (&mut self.app, &mut self.frame, &self.ctx);
        let out = self.shared.in_app(|| {
            // Agent input is in `raw` before the hook runs, so the app's hook sees it.
            app.raw_input_hook(ctx, &mut raw);
            let mut out = ctx.run_ui(raw, |ui| {
                app.logic(ui.ctx(), frame);
                app.ui(ui, frame);
            });
            app.output_hook(ctx, &mut out);
            out
        });
        self.frame_ms = began.elapsed().as_secs_f32() * 1000.0;
        out
    }

    /// The window in egui points, as eframe sizes it: its pixels over the host's pixels per
    /// point times the app's zoom (egui-winit 0.38, `State::take_egui_input`). On the frame a
    /// new zoom takes effect, egui itself rescales the rect it gets.
    pub(super) fn window(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, self.size / self.ctx.zoom_factor())
    }

    /// What the device lay over the window on the last frame, in the app's points.
    fn covers(&self) -> Vec<scene::Cover> {
        let (window, zoom) = (self.ctx.viewport_rect(), self.ctx.zoom_factor());
        self.bars().map_or_else(Vec::new, |bars| {
            bars.covers(window, zoom, self.keyboard.is_up())
        })
    }

    /// What the app is told to keep clear of, when it asks to be told.
    fn insets(&self) -> Option<egui::SafeAreaInsets> {
        let bars = self.bars().filter(|_| self.safe_area.told)?;
        Some(bars.insets(self.size, self.ctx.zoom_factor(), self.keyboard.is_up()))
    }

    fn raw_input(&self, input: FrameInput) -> egui::RawInput {
        let screen = self.window();
        let mut raw = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.start.elapsed().as_secs_f64()),
            predicted_dt: FRAME.as_secs_f32(),
            max_texture_side: Some(self.max_texture_side() as usize),
            events: input.events,
            hovered_files: input.hovered,
            dropped_files: input.dropped,
            focused: true,
            system_theme: self.system_theme,
            safe_area_insets: self.insets(),
            ..egui::RawInput::default()
        };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(self.pixels_per_point);
        viewport.inner_rect = Some(screen);
        viewport.outer_rect = Some(screen);
        viewport.focused = Some(true);
        raw
    }

    /// Copied text, opened links, the cursor, and window commands stay inside: they go to the
    /// journal and the next header, never to the host.
    fn keep_platform_output(&mut self, out: &mut egui::FullOutput) {
        let mut journal = lock(&self.shared.journal);
        let to_host =
            |c: &egui::OutputCommand| !matches!(c, egui::OutputCommand::TextSelectionSettled(_));
        self.turn.outside |= out.platform_output.commands.iter().any(to_host)
            || sends_new_commands(&self.last_output, out);
        for command in &out.platform_output.commands {
            match command {
                egui::OutputCommand::CopyText(text) => {
                    journal.push("copy", text.as_str());
                    self.clipboard.clone_from(text);
                    self.copied = Some(text.clone());
                }
                egui::OutputCommand::CopyImage(image) => journal.push(
                    "copy_image",
                    format!("{}x{} px", image.width(), image.height()),
                ),
                egui::OutputCommand::OpenUrl(open) => {
                    journal.push("open_url", open.url.as_str());
                    self.opened_link = Some(open.url.clone());
                }
                egui::OutputCommand::TextSelectionSettled(_) => {}
            }
        }
        if out.platform_output.cursor_icon != self.cursor {
            self.cursor = out.platform_output.cursor_icon;
            journal.push("cursor", format!("{:?}", self.cursor));
        }
        journal_viewport_commands(&out.viewport_output, &mut journal);
        drop(journal);
        self.follow_size_limits(&out.viewport_output);
        if let Some(update) = out.platform_output.accesskit_update.take() {
            self.tree = Some(update);
        }
    }

    /// The size limits the app sets on its window as it runs, in the host's points: egui-winit
    /// turns them to pixels at the app's zoom times the host's scale. A window outside new
    /// limits takes them at once, and the next frame lays out at its new size.
    fn follow_size_limits(&mut self, viewports: &BTreeMap<egui::ViewportId, egui::ViewportOutput>) {
        // An app on a phone fills the screen, whatever window it asks for.
        if surface::screen(self.surface).is_some() {
            return;
        }
        let Some(root) = viewports.get(&egui::ViewportId::ROOT) else {
            return;
        };
        let zoom = self.ctx.zoom_factor();
        for command in &root.commands {
            match command {
                egui::ViewportCommand::MinInnerSize(s) => {
                    self.min_size = (s.is_finite() && *s != egui::Vec2::ZERO).then_some(*s * zoom);
                }
                egui::ViewportCommand::MaxInnerSize(s) => {
                    self.max_size = s.is_finite().then_some(*s * zoom);
                }
                _ => {}
            }
        }
        let size = fit(self.size, self.min_size, self.max_size);
        if size != self.size {
            self.size = size;
            self.ctx.request_repaint();
        }
    }

    /// The frame's scene. The shapes and the tree move in and back out, never copied.
    fn capture(&mut self, out: &mut egui::FullOutput) -> Scene {
        let layers = scene::paint_layers(&self.ctx, &out.shapes);
        let capture = scene::FrameCapture {
            shapes: std::mem::take(&mut out.shapes),
            tree: self.tree.take(),
            size: self.ctx.viewport_rect().size(),
            pixels_per_point: self.ctx.pixels_per_point(),
            page_bg: self.ctx.global_style().visuals.panel_fill,
            widget_rects: scene::widget_rects(&self.ctx),
            glyphs: Some(scene::GlyphCheck::from_context(&self.ctx)),
            layers,
            scroll_areas: scene::scroll_areas(&self.ctx),
            pointer: scene::pointer_layers(&self.ctx),
            tooltips: scene::tooltip_layers(&self.ctx),
            hover: self.ctx.pointer_hover_pos(),
            covers: self.covers(),
            finger: (self.pointers() == [Pointer::Finger]).then(|| self.ctx.zoom_factor()),
        };
        let scene = scene::build_with(&capture, &mut self.book);
        out.shapes = capture.shapes;
        self.tree = capture.tree;
        scene
    }

    /// When the app next wants a frame, if it wants one.
    fn due(&self) -> Option<Instant> {
        *lock(&self.deadline)
    }

    /// When the next frame runs: when the app asked, but never faster than the display.
    pub(super) fn next_frame_at(&self) -> Option<Instant> {
        self.due().map(|at| at.max(self.last_step + FRAME))
    }

    pub(super) fn repaint_soon(&self) -> bool {
        self.due().is_some_and(|at| at < Instant::now() + SOON)
    }

    /// Sleeps until the display's next frame.
    pub(super) fn pace(&self) {
        sleep_until(self.last_step + FRAME, Instant::now, std::thread::sleep);
    }

    /// Runs the queued input, one frame each.
    pub(super) fn play(&mut self) {
        while !self.queue.is_empty() {
            self.pace();
            self.step();
        }
    }

    /// Frames until `time` has passed since the last one began, one at least, so the next frame
    /// comes that long after it. A slow frame shortens the count, never the time.
    pub(super) fn rest(&mut self, time: Duration) {
        let end = self.last_step + time;
        loop {
            self.pace();
            self.step();
            if Instant::now().max(self.last_step + FRAME) >= end {
                return;
            }
        }
    }

    /// Frames until two in a row show the same widgets with no repaint due soon, no tooltip
    /// pending, and the pointer still, or `max_ms`.
    pub(super) fn settle(&mut self, max_ms: u64) -> bool {
        let end = Instant::now() + Duration::from_millis(max_ms);
        loop {
            let before = self.latest.widgets.clone();
            self.pace();
            self.step();
            let waiting =
                self.repaint_soon() || self.tooltip_due().is_some() || self.pointer_settling();
            if !waiting && self.latest.widgets == before {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            self.rest_until_tooltip(end);
        }
    }

    /// When egui wants the frame that shows a tooltip: it asks for one at the moment the
    /// pointer will have rested for the tooltip delay, after a move, a click, or a scroll beside
    /// a widget with a tooltip (egui 0.38, `Tooltip::should_show_tooltip`). A repaint due later,
    /// like a clock's, is not one. The rest counts from egui's own last move: egui reads the
    /// pointer as moving for a few frames past a jump while its recent places differ. egui
    /// times its request from the frame's end, so a slow frame moves it later by as much.
    fn tooltip_due(&self) -> Option<Instant> {
        self.last_pointer?;
        let delay = self.ctx.global_style().interaction.tooltip_delay;
        let since = self.ctx.input(|i| {
            i.pointer
                .time_since_last_movement()
                .min(i.pointer.time_since_last_click())
                .min(i.time_since_last_scroll())
        });
        let ended = self.last_step + Duration::from_secs_f32(self.frame_ms / 1000.0);
        let rested = ended + Duration::try_from_secs_f32((delay - since).max(0.0)).ok()?;
        self.due().filter(|at| *at <= rested + SOON)
    }

    /// Whether egui still reads the pointer as moving after a jump. It asks for no frame
    /// while it does, and it starts a tooltip's rest only once the pointer reads still.
    fn pointer_settling(&self) -> bool {
        self.last_pointer.is_some() && self.ctx.input(|i| i.pointer.is_moving())
    }

    /// Sleeps until a pending tooltip's frame is due, or `end`, rather than a frame at a time.
    fn rest_until_tooltip(&self, end: Instant) {
        if self.repaint_soon() {
            return;
        }
        if let Some(at) = self.tooltip_due() {
            std::thread::sleep(at.min(end).saturating_duration_since(Instant::now()));
        }
    }

    /// Runs the frame the app asked for if it is already due, so what follows sees the screen
    /// as it is now.
    pub(super) fn step_if_due(&mut self) {
        if self.due().is_some_and(|at| at <= Instant::now()) {
            self.step();
        }
    }
}

/// Sleeps until `end` by the clock `now`. macOS lets a sleep run over by a share of its
/// length: a third on a laptop, five times over on a virtual machine. So this sleeps an eighth
/// of what is left, again and again, and spins at the last.
fn sleep_until(end: Instant, now: impl Fn() -> Instant, sleep: impl Fn(Duration)) {
    loop {
        let left = end.saturating_duration_since(now());
        if left.is_zero() {
            return;
        }
        if left < Duration::from_millis(1) {
            std::hint::spin_loop();
            continue;
        }
        sleep(left / 8);
    }
}

/// Sets the next frame's time on each repaint request, and wakes the loop when the request
/// comes from another thread. The UI thread checks the deadline itself after each frame.
pub(super) fn wake_on_repaint(ctx: &egui::Context, deadline: Deadline, tx: Sender<Msg>) {
    let ui_thread = std::thread::current().id();
    ctx.set_request_repaint_callback(move |info| {
        let Some(at) = Instant::now().checked_add(info.delay) else {
            return;
        };
        let mut slot = lock(&deadline);
        if slot.is_none_or(|old| at < old) {
            *slot = Some(at);
        }
        drop(slot);
        if std::thread::current().id() != ui_thread {
            let _ = tx.send(Msg::Wake);
        }
    });
}

/// Input a pointer makes: a tooltip waits for the pointer to rest after it.
fn is_pointer(e: &egui::Event) -> bool {
    matches!(
        e,
        egui::Event::PointerMoved(_)
            | egui::Event::PointerButton { .. }
            | egui::Event::MouseWheel { .. }
    )
}

/// A window size within the smallest and largest the app allows, as a window manager keeps
/// it; the smallest wins when the two cross.
pub(super) fn fit(
    size: egui::Vec2,
    min: Option<egui::Vec2>,
    max: Option<egui::Vec2>,
) -> egui::Vec2 {
    let size = max.map_or(size, |m| size.min(m));
    min.map_or(size, |m| size.max(m))
}

/// Whether a frame sends window commands the frame before it did not. An app may send its
/// title on every frame, and that is no act's work.
fn sends_new_commands(before: &egui::FullOutput, now: &egui::FullOutput) -> bool {
    let sent = |out: &egui::FullOutput| -> Vec<egui::ViewportCommand> {
        let viewports = out.viewport_output.values();
        viewports.flat_map(|v| v.commands.clone()).collect()
    };
    let now = sent(now);
    !now.is_empty() && now != sent(before)
}

/// Window commands go to the journal, the root window's bare and any other's with its id.
fn journal_viewport_commands(
    viewports: &BTreeMap<egui::ViewportId, egui::ViewportOutput>,
    journal: &mut Journal,
) {
    for (id, viewport) in viewports {
        for command in &viewport.commands {
            let text = match *id == egui::ViewportId::ROOT {
                true => format!("{command:?}"),
                false => format!("{id:?} {command:?}"),
            };
            journal.push("viewport", text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_wait_ends_on_time_though_each_sleep_runs_over() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let now = || {
            clock.set(clock.get() + Duration::from_micros(1));
            clock.get()
        };
        let sleep = |time: Duration| clock.set(clock.get() + time * 5);
        sleep_until(start + FRAME, now, sleep);
        let late = clock.get() - (start + FRAME);
        assert!(late < Duration::from_micros(10), "{late:?}");
    }
}
