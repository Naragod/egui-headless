//! The frame loop. Each frame runs in eframe's order: agent input into `RawInput`, the app's
//! `raw_input_hook`, `logic` then `ui`, `output_hook`, then textures. Time is the real clock.
//! Theme and style stay the app's; the OS is the host's, or the one the run's surface has.

use crate::app::Command;
use crate::finger;
use crate::input::{self, FrameInput};
use crate::journal::{self, Journal, lock};
use crate::options::{Options, check_size};
use crate::protocol::{
    DEFAULT_MAX_MS, ErrorKind, Format, Observe, Reply, Request, Surface, Target,
};
use crate::scene::{self, Filter, Header, Scene, Widget};
use crate::sent::{self, Outcome, Sent};
use crate::server::{Msg, Shared};
use crate::surface::{self, Pointer};
use base64::Engine as _;
use egui::{LayerId, Order, Pos2, Rect};
use egui_kittest::TestRenderer as _;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::hash::{Hash as _, Hasher as _};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One frame of a 60 Hz display: the fastest the loop runs, as vsync paces a window.
const FRAME: Duration = Duration::from_micros(16_667);
/// How long a tapping finger stays down: long enough to draw a pressed look, far short of
/// egui's long press.
const TAP: Duration = Duration::from_millis(80);
/// The least time from a click to the next finger down, in seconds. A hand takes longer, and
/// egui shows no tooltip for a pointer that landed within 0.1 s of a click.
const HAND_GAP: f32 = 0.12;
/// The longest a finger waits at a swipe's end for egui to read it as still. It takes about
/// 100 ms.
const STILL: Duration = Duration::from_millis(500);
/// A repaint due sooner than this keeps a read from calling the screen settled.
const SOON: Duration = Duration::from_millis(50);
/// Refs remembered from earlier reads, so a stale one can say what it was; also the most
/// places the seen-since-read list keeps.
const KNOWN_REFS: usize = 10_000;
/// The largest texture side when the renderer cannot say, as WebGPU guarantees.
const MIN_TEXTURE_SIDE: u32 = 8192;

type Deadline = Arc<Mutex<Option<Instant>>>;

pub(crate) struct Runner<A> {
    app: A,
    commands: Vec<Command<A>>,
    ctx: egui::Context,
    frame: eframe::Frame,
    renderer: egui_kittest::wgpu::WgpuTestRenderer,
    shared: Arc<Shared>,
    /// The window's size on the host, in its points before the app's zoom.
    size: egui::Vec2,
    /// The host's pixels per point, before the app's zoom.
    pixels_per_point: f32,
    /// The smallest and largest window the app allows, in the host's points.
    min_size: Option<egui::Vec2>,
    max_size: Option<egui::Vec2>,
    start: Instant,
    last_step: Instant,
    /// When a frame last carried pointer input: a move, a press, or a wheel turn. `None` once
    /// the pointer leaves, as a lifted finger's does.
    last_pointer: Option<Instant>,
    /// What pointed last.
    pointed_with: Pointer,
    /// When the app next wants a frame; set by its repaint requests.
    deadline: Deadline,
    queue: VecDeque<FrameInput>,
    /// The last frame's output, kept for pictures.
    last_output: egui::FullOutput,
    /// The last full AccessKit tree; a frame may send none.
    tree: Option<accesskit::TreeUpdate>,
    /// The scene of the last frame, header empty.
    latest: Scene,
    /// The last scene a read handed to the agent whole, as a scene or a diff. Diffs run from it.
    last_read: Scene,
    /// What each read of the last request took over, in order, kept until the next request so
    /// it can go back when the agent never got the reply.
    handovers: Vec<Handover>,
    /// Every widget a read has handed out, by ref; a ref acts on the widget it named here.
    known_refs: HashMap<String, Widget>,
    /// Every ref the scenes have handed out, so a widget keeps its ref from frame to frame.
    book: scene::RefBook,
    /// How many reads so far; each read's header carries its number.
    reads: u64,
    /// Widgets shown since the last whole read, by where they sat, to catch a toast between
    /// reads. A label that changes words in place stays one entry.
    seen_since_read: HashMap<u64, Seen>,
    /// What a paste delivers: set by the agent or by the app's own copy.
    clipboard: String,
    copied: Option<String>,
    opened_link: Option<String>,
    cursor: egui::CursorIcon,
    frame_ms: f32,
    system_theme: Option<egui::Theme>,
    /// What the run tests, when it named one.
    surface: Option<Surface>,
    /// What the frames since the last request came in showed.
    turn: Turn,
    /// Refs a reply that went out printed: the ones the agent can know from this run.
    printed: HashSet<String>,
}

/// What the pointer goes to a ref for, which decides what may lie over it there.
#[derive(Clone, Copy, PartialEq)]
enum Aim {
    /// To press: the click has to be the widget's own.
    Press,
    /// To rest: a tooltip over the widget closes as the pointer moves away.
    Hover,
    /// To turn the wheel or let go: egui looks for what is under the pointer, whatever would
    /// take a click there.
    Over,
}

/// What one request's frames showed, for its reply.
#[derive(Default)]
struct Turn {
    /// The scene right before an act whose reply is a diff.
    before: Option<Scene>,
    /// A frame's rows read unlike those of the frame before it.
    changed: bool,
    /// The app copied something, opened a link, or sent its window a command.
    outside: bool,
    /// The egui id of the last widget that took a click.
    clicked: Option<egui::Id>,
    /// Refs the request named that no reply had printed, each with a note on what it is here,
    /// or `None` when it was refused.
    strangers: Vec<(String, Option<String>)>,
    /// The request waited for the app to settle so a stranger could show.
    looked: bool,
}

/// A widget a frame showed: its ref and words.
#[derive(Debug)]
struct Seen {
    r#ref: String,
    name: String,
}

/// What a whole read took over: the scene diffs ran from, the seen list, the header notes.
struct Handover {
    before: Scene,
    seen: HashMap<u64, Seen>,
    copied: Option<String>,
    opened_link: Option<String>,
}

impl<A: eframe::App> Runner<A> {
    pub fn new(
        build: impl FnOnce(&eframe::CreationContext<'_>) -> A,
        commands: Vec<Command<A>>,
        options: &Options,
        tx: Sender<Msg>,
        shared: Arc<Shared>,
    ) -> Result<Self, String> {
        let ctx = egui::Context::default();
        if let Some(surface) = options.surface {
            ctx.set_os(surface::os(surface));
        }
        ctx.enable_accesskit();
        scene::track_layers(&ctx);
        let deadline: Deadline = Arc::new(Mutex::new(Some(Instant::now())));
        wake_on_repaint(&ctx, Arc::clone(&deadline), tx);
        let mut cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut frame = eframe::Frame::_new_kittest();
        let renderer = renderer()?;
        renderer.setup_eframe(&mut cc, &mut frame);
        let app = build(&cc);
        let now = Instant::now();
        Ok(Self {
            app,
            commands,
            ctx,
            frame,
            renderer,
            shared,
            size: fit(options.size, options.min_size, options.max_size),
            pixels_per_point: options.pixels_per_point,
            min_size: options.min_size,
            max_size: options.max_size,
            start: now,
            last_step: now - FRAME,
            last_pointer: None,
            pointed_with: Pointer::Mouse,
            deadline,
            queue: VecDeque::new(),
            last_output: egui::FullOutput::default(),
            tree: None,
            latest: Scene::default(),
            last_read: Scene::default(),
            handovers: Vec::new(),
            known_refs: HashMap::new(),
            book: scene::RefBook::default(),
            reads: 0,
            seen_since_read: HashMap::new(),
            clipboard: String::new(),
            copied: None,
            opened_link: None,
            cursor: egui::CursorIcon::Default,
            frame_ms: 0.0,
            system_theme: options.system_theme,
            surface: options.surface,
            turn: Turn::default(),
            printed: HashSet::new(),
        })
    }

    /// Answers requests and runs frames when the app asks for them; sleeps otherwise.
    pub fn run(mut self, rx: Receiver<Msg>) {
        self.step();
        loop {
            let msg = match self.next_frame_at() {
                Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match msg {
                Ok(Msg::Request {
                    id,
                    request,
                    reply,
                    ticket,
                }) => {
                    // A request the server dropped with ui_blocked never runs.
                    if ticket.start() {
                        self.answer(id, request, &reply);
                    }
                }
                Ok(Msg::Wake) | Err(RecvTimeoutError::Timeout) => {}
                Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.next_frame_at().is_some_and(|at| at <= Instant::now()) {
                self.step();
            }
        }
    }

    /// Answers one request. When the asker gave up with ui_blocked, the read the request took
    /// goes back, so the next diff still runs from the last scene the agent saw.
    fn answer(&mut self, id: u64, request: Request, reply: &Sender<Reply>) {
        self.handovers.clear();
        let sent = sent::act(&request);
        self.turn = Turn {
            before: sent.is_some().then(|| self.latest.clone()),
            ..Turn::default()
        };
        let answer = self
            .handle(id, request)
            .map(|reply| match &sent {
                Some(sent) => self.told(reply, sent),
                None => reply,
            })
            .map(|reply| self.introduced(reply))
            .unwrap_or_else(|refused| refused);
        let printed = self.printed_in(&answer);
        match reply.send(answer) {
            Ok(()) => self.note_printed(printed),
            Err(_) => self.take_back(),
        }
    }

    /// The reply with a note for each ref the request named that no reply had printed.
    fn introduced(&self, reply: Reply) -> Reply {
        let notes = self.turn.strangers.iter().filter_map(|(_, n)| n.as_ref());
        with_notes(reply, notes.rev())
    }

    /// The refs a reply prints, less the strangers it refused: a refusal repeats the agent's
    /// own ref back and shows nothing of the screen it came from.
    fn printed_in(&self, reply: &Reply) -> Vec<String> {
        let refused = |r: &str| {
            let mut strangers = self.turn.strangers.iter();
            strangers.any(|(s, note)| s == r && (!reply.ok || note.is_none()))
        };
        scene::refs_in(&reply.text)
            .filter(|r| !refused(r))
            .map(str::to_owned)
            .collect()
    }

    fn note_printed(&mut self, refs: Vec<String>) {
        if self.printed.len() > KNOWN_REFS {
            let now = &self.latest;
            self.printed.retain(|r| now.widget(r).is_some());
        }
        self.printed.extend(refs);
    }

    /// The reply to an act, saying so when nothing came of it.
    fn told(&self, reply: Reply, sent: &Sent) -> Reply {
        let settled = reply.data.as_ref().is_none_or(|d| d["settled"] != false);
        // Frame by frame catches what came and went; end to end, a move too slow for one frame
        // to show, and a new flag.
        let before = self.turn.before.as_ref();
        let differs = before.is_some_and(|before| scene::reads_differ(before, &self.latest));
        let came = Outcome {
            changed: self.turn.changed || differs,
            outside: self.turn.outside,
            settled,
        };
        let text = sent::told(&reply.text, sent, &self.sent_where(sent), &came);
        Reply { text, ..reply }
    }

    /// Where an act went, in words: the widget its ref names, or its point, with the control
    /// egui handed a click there, or with no field to take typed text.
    fn sent_where(&self, sent: &Sent) -> String {
        let named = |w: &Widget| format!("{} {} \"{}\"", w.r#ref, w.role, w.name);
        let [x, y] = match &sent.target {
            None => return String::new(),
            Some(Target::Ref(r)) => {
                let widget = self.latest.widget(r).map_or_else(|| r.clone(), named);
                return format!(" to {widget}");
            }
            Some(Target::Point(at)) => *at,
        };
        let took = match (sent.act, self.turn.clicked) {
            ("click" | "tap", None) => ", and no control took it".to_owned(),
            ("click" | "tap", Some(id)) => {
                let widget = self.latest.widgets.iter().find(|w| w.id == id.value());
                let widget = widget.map_or_else(|| "a control with no row".to_owned(), named);
                format!(", and {widget} took it")
            }
            ("text", _) if self.ctx.memory(|m| m.focused()).is_none() => {
                ", and no field has focus".to_owned()
            }
            _ => String::new(),
        };
        format!(" at {x},{y}{took}")
    }

    /// The reply to a request, or the reply that refused it.
    fn handle(&mut self, id: u64, request: Request) -> Result<Reply, Reply> {
        if let Some(why) = surface::refuse(self.surface, self.ctx.os(), &request) {
            return Err(bad_request(id, why));
        }
        match request {
            // The server answers these two itself; they stay here to keep the match whole.
            Request::Info => Ok(self.shared.catalog.info(id)),
            Request::Log { since } => Ok(journal::log_reply(id, &self.shared.journal, since)),
            Request::Scene {
                format,
                root,
                region,
                min_severity,
                full,
                max_ms,
            } => {
                let filter = Filter {
                    root,
                    region: region.map(region_rect),
                    min_severity,
                    full,
                };
                Ok(self.read_scene(id, format, &filter, max_ms))
            }
            Request::Edges { root, region } => {
                let filter = Filter {
                    root,
                    region: region.map(region_rect),
                    ..Filter::default()
                };
                let settled = self.settle(DEFAULT_MAX_MS);
                let s = self.rebase(settled);
                Ok(read_reply(id, scene::edges(&s, &filter), &s))
            }
            Request::Find { text, full } => {
                let settled = self.settle(DEFAULT_MAX_MS);
                let s = self.rebase(settled);
                Ok(read_reply(id, scene::find_with(&s, &text, full), &s))
            }
            Request::Click {
                target,
                button,
                modifiers,
                observe,
                max_ms,
            } => {
                let at = self.locate_click(id, &target)?;
                let m = input::modifiers(&modifiers, self.mac());
                let frames = input::held(input::click(at, input::button(button), m), m);
                Ok(self.act(id, frames, observe, max_ms))
            }
            Request::Tap {
                target,
                observe,
                max_ms,
            } => {
                let at = self.locate_click(id, &target)?;
                let (lift, slow) = self.tap(at);
                let reply = self.act(id, vec![lift], observe, max_ms);
                Ok(with_notes(reply, &slow))
            }
            Request::Hold {
                target,
                ms,
                path,
                observe,
                max_ms,
            } => {
                if path.is_some() {
                    self.picture_fits().map_err(|e| bad_request(id, e))?;
                }
                // Like a hover, a hold reads a disabled widget's tooltip.
                let at = self.locate(id, &target)?;
                self.hold(id, at, ms, path, observe, max_ms)
            }
            Request::Hover {
                target,
                observe,
                max_ms,
            } => {
                let at = self.locate_for(id, &target, Aim::Hover)?;
                let reply = self.act(id, input::hover(at), observe, max_ms);
                Ok(with_tail(reply, &scene::hover_lines(&self.latest)))
            }
            Request::HoverMany { targets, max_ms } => Ok(self.hover_many(id, &targets, max_ms)),
            Request::TypeText {
                target,
                text,
                observe,
                max_ms,
            } => self.type_text(id, &target, text, observe, max_ms),
            Request::PressKey {
                key,
                modifiers,
                observe,
                max_ms,
            } => {
                let key = input::key(&key).map_err(|e| bad_request(id, e))?;
                let m = input::modifiers(&modifiers, self.mac());
                let frames = input::held(input::key_events(key, m, &self.clipboard), m);
                Ok(self.act_saying_focus(id, frames, observe, max_ms, true))
            }
            Request::Scroll {
                target,
                delta,
                observe,
                max_ms,
            } => {
                let at = self.locate_over(id, &target)?;
                Ok(self.act(id, input::scroll(at, delta.into()), observe, max_ms))
            }
            Request::Drag {
                from,
                to,
                frames_at,
                observe,
                max_ms,
            } => {
                let start = self.locate(id, &from)?;
                let end = self.locate_over(id, &to)?;
                Ok(self.drag(id, (start, end), &frames_at, observe, max_ms))
            }
            Request::Swipe {
                from,
                to,
                delta,
                rest,
                frames_at,
                observe,
                max_ms,
            } => {
                let start = self.locate(id, &from)?;
                let end = match (to, delta) {
                    (Some(to), _) => self.locate_over(id, &to)?,
                    (None, by) => self.moved_by(id, start, by.unwrap_or_default().into())?,
                };
                self.long_enough(id, start, end)?;
                Ok(self.swipe(id, (start, end), rest, &frames_at, observe, max_ms))
            }
            Request::Pinch {
                target,
                scale,
                observe,
                max_ms,
            } => self.pinch(id, &target, scale, observe, max_ms),
            Request::DropFiles {
                paths,
                at,
                observe,
                max_ms,
            } => self.drop_files(id, &paths, at, observe, max_ms),
            Request::SetClipboard { text } => Ok(self.set_clipboard(id, text)),
            Request::Resize {
                width,
                height,
                observe,
            } => self.resize(id, width, height, observe),
            Request::Changes { max_ms } => Ok(self.act(id, Vec::new(), Observe::Diff, max_ms)),
            Request::Screenshot {
                path,
                region,
                scale,
            } => self.screenshot(id, path, region, scale),
            Request::WaitFor {
                text,
                role,
                region,
                observe,
                max_ms,
            } => {
                let wanted = Wanted {
                    text: &text,
                    role: role.as_deref(),
                    region: region.map(region_rect),
                };
                self.wait_for(id, &wanted, observe, max_ms)
            }
            Request::Command {
                name,
                args,
                observe,
                max_ms,
            } => self.command(id, &name, args, observe, max_ms),
        }
    }

    /// What may point at this run's screen.
    fn pointers(&self) -> &'static [Pointer] {
        surface::pointers(self.surface, self.ctx.os())
    }

    /// What presses where either could, as to focus a field: the run's one pointer, or on a
    /// run with both, the one that pointed last.
    fn pointing(&self) -> Pointer {
        match self.pointers() {
            [one] => *one,
            _ => self.pointed_with,
        }
    }

    /// Whether the run's shortcut key is Cmd.
    fn mac(&self) -> bool {
        self.ctx.os().is_mac()
    }

    fn set_clipboard(&mut self, id: u64, text: String) -> Reply {
        let reply = Reply::ok(
            id,
            format!(
                "clipboard holds {} characters; a paste (command V) delivers them",
                text.chars().count()
            ),
        );
        self.clipboard = text;
        reply
    }

    /// Resizes the window as a window manager would: within the sizes the app allows. The
    /// reply says when the window took another size than the one asked for.
    fn resize(
        &mut self,
        id: u64,
        width: f32,
        height: f32,
        observe: Observe,
    ) -> Result<Reply, Reply> {
        check_size(width, height).map_err(|e| bad_request(id, e))?;
        let asked = egui::vec2(width, height);
        self.size = fit(asked, self.min_size, self.max_size);
        let reply = self.act(id, Vec::new(), observe, DEFAULT_MAX_MS);
        Ok(match self.size == asked {
            true => reply,
            false => with_note(reply, &kept_note(asked, self.size)),
        })
    }

    /// One frame: the next queued input in, the app's frame, its output kept.
    fn step(&mut self) {
        *lock(&self.deadline) = None;
        let input = self.queue.pop_front().unwrap_or_default();
        self.note_pointer(&input.events);
        let raw = self.raw_input(input);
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
    }

    /// Hands the frame's textures to the renderer. The ones it frees stay until the next frame,
    /// as egui frees them after painting and a picture paints this frame later.
    fn take_textures(&mut self, delta: &mut egui::TexturesDelta) {
        self.renderer
            .handle_delta(&mut self.last_output.textures_delta);
        let freed = std::mem::take(&mut delta.free);
        self.renderer.handle_delta(delta);
        delta.free = freed;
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

    /// Notes each widget the frame shows, with its first words, for the next read's header.
    /// Keyed by place, so a label that changes words each frame adds one entry, not one a frame.
    fn note_seen(&mut self) {
        for w in &self.latest.widgets {
            if self.seen_since_read.len() >= KNOWN_REFS {
                return;
            }
            if w.name.is_empty() || w.unpainted {
                continue;
            }
            self.seen_since_read
                .entry(place(w))
                .or_insert_with(|| Seen {
                    r#ref: w.r#ref.clone(),
                    name: w.name.clone(),
                });
        }
    }

    /// The window in egui points, as eframe sizes it: its pixels over the host's pixels per
    /// point times the app's zoom (egui-winit 0.38, `State::take_egui_input`). On the frame a
    /// new zoom takes effect, egui itself rescales the rect it gets.
    fn window(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, self.size / self.ctx.zoom_factor())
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
    fn next_frame_at(&self) -> Option<Instant> {
        self.due().map(|at| at.max(self.last_step + FRAME))
    }

    fn repaint_soon(&self) -> bool {
        self.due().is_some_and(|at| at < Instant::now() + SOON)
    }

    /// Sleeps until the display's next frame.
    fn pace(&self) {
        let next = self.last_step + FRAME;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        }
    }

    /// Runs the queued input, one frame each.
    fn play(&mut self) {
        while !self.queue.is_empty() {
            self.pace();
            self.step();
        }
    }

    /// Frames until `time` has passed since the last one began, one at least, so the next frame
    /// comes that long after it. A slow frame shortens the count, never the time.
    fn rest(&mut self, time: Duration) {
        let end = self.last_step + time;
        loop {
            self.pace();
            self.step();
            if Instant::now().max(self.last_step + FRAME) >= end {
                return;
            }
        }
    }

    /// Puts a finger down at `at`, no sooner after a click than a hand could. A mouse left on
    /// the screen goes first, in a frame of its own, or egui reads the landing as a move from
    /// the mouse's place and drags by that much.
    fn land(&mut self, at: Pos2) {
        let since = self.ctx.input(|i| i.pointer.time_since_last_click());
        if since < HAND_GAP {
            self.rest(Duration::from_secs_f32(HAND_GAP - since));
        }
        if self.ctx.input(|i| i.pointer.has_pointer()) {
            let gone = vec![egui::Event::PointerGone];
            self.queue.push_back(FrameInput::events(gone));
        }
        let down = finger::down(finger::FIRST, at);
        self.queue.push_back(FrameInput::events(down));
        self.play();
    }

    /// Puts a finger down for a tap and returns the frame that lifts it, with a note when the
    /// app's own frame held the finger too long to click. A landing frame that outlasts the tap
    /// is the whole tap: one more frame could make it a long press.
    fn tap(&mut self, at: Pos2) -> (FrameInput, Option<String>) {
        self.land(at);
        let landed = self.last_step;
        if landed.elapsed() < TAP {
            self.rest(TAP);
        }
        let long = self.ctx.options(|o| o.input_options.max_click_duration);
        let lift = FrameInput::events(finger::up(finger::FIRST, at));
        (lift, held_too_long(landed.elapsed(), long))
    }

    /// Frames until two in a row show the same widgets with no repaint due soon, no tooltip
    /// pending, and the pointer still, or `max_ms`.
    fn settle(&mut self, max_ms: u64) -> bool {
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

    /// The latest frame as a numbered read with its header. It moves nothing diffs run from,
    /// so a status leaves the next diff whole.
    fn numbered(&mut self, settled: bool) -> Scene {
        let mut s = self.latest.clone();
        self.reads += 1;
        s.header = self.header(settled, &s);
        self.remember_refs(&s);
        self.shared.note_scene(self.reads);
        s
    }

    /// A read the agent gets whole: the next diff runs from it, and it takes the seen list and
    /// the header notes. Returns the scene the last diff ran from, and this one.
    fn hand_over(&mut self, settled: bool) -> (&Scene, Scene) {
        let s = self.rebase(settled);
        let taken = self.handovers.len() - 1;
        let handover = &mut self.handovers[taken];
        handover.seen = std::mem::take(&mut self.seen_since_read);
        handover.copied = self.copied.take();
        handover.opened_link = self.opened_link.take();
        (&handover.before, s)
    }

    /// A read of part of the screen: the next diff runs from it, so it covers only what changes
    /// after. The seen list and the header notes wait for the next whole read, which prints them.
    fn rebase(&mut self, settled: bool) -> Scene {
        let s = self.numbered(settled);
        self.handovers.push(Handover {
            before: std::mem::replace(&mut self.last_read, s.clone()),
            seen: HashMap::new(),
            copied: None,
            opened_link: None,
        });
        s
    }

    /// Undoes every read this request made, last first, for a reply nobody received: the next
    /// diff runs from the scene the agent saw before it.
    fn take_back(&mut self) {
        while let Some(h) = self.handovers.pop() {
            self.last_read = h.before;
            self.seen_since_read.extend(h.seen);
            self.copied = self.copied.take().or(h.copied);
            self.opened_link = self.opened_link.take().or(h.opened_link);
        }
    }

    /// What this read knows that the frame alone cannot tell. Copied text and an opened link
    /// show until a whole read takes them.
    fn header(&self, settled: bool, s: &Scene) -> Header {
        Header {
            number: self.reads,
            settled,
            moving_cause: (!settled)
                .then(|| self.ctx.repaint_causes().first().map(cause_text))
                .flatten(),
            cursor: (self.cursor != egui::CursorIcon::Default)
                .then(|| format!("{:?}", self.cursor)),
            copied: self.copied.clone(),
            opened_link: self.opened_link.clone(),
            frame_ms: self.frame_ms,
            seen_since_last: gone_between(&self.seen_since_read, s, &self.last_read),
            zoom: Some(self.ctx.zoom_factor()).filter(|z| *z != 1.0),
            surface: self.surface.map(Surface::name),
        }
    }

    fn remember_refs(&mut self, s: &Scene) {
        if self.known_refs.len() > KNOWN_REFS {
            self.known_refs.clear();
        }
        for w in &s.widgets {
            self.known_refs.insert(w.r#ref.clone(), w.clone());
        }
    }

    /// Settles and replies with the scene. Whole or in part, the next diff runs from it.
    fn read_scene(&mut self, id: u64, format: Format, filter: &Filter, max_ms: u64) -> Reply {
        let settled = self.settle(max_ms);
        let whole = filter.root.is_none() && filter.region.is_none();
        let s = match whole {
            true => self.hand_over(settled).1,
            false => self.rebase(settled),
        };
        read_reply(id, scene::write(&s, format, filter), &s)
    }

    /// Plays an action's frames, settles, and replies as `observe` asks. A status reply leaves
    /// the diff's base where it was, so the next diff covers this action too.
    fn act(&mut self, id: u64, frames: Vec<FrameInput>, observe: Observe, max_ms: u64) -> Reply {
        self.act_saying_focus(id, frames, observe, max_ms, false)
    }

    /// [`Self::act`]; with `focus`, a status or a diff says where keyboard focus is even when
    /// it held, as after a key press, since a key acts on the focused widget.
    fn act_saying_focus(
        &mut self,
        id: u64,
        frames: Vec<FrameInput>,
        observe: Observe,
        max_ms: u64,
        focus: bool,
    ) -> Reply {
        self.queue.extend(frames);
        self.play();
        let settled = self.settle(max_ms);
        self.observed(id, observe, settled, focus)
    }

    /// The latest frame as `observe` asks: a status, a diff, or the whole scene.
    fn observed(&mut self, id: u64, observe: Observe, settled: bool, focus: bool) -> Reply {
        match observe {
            Observe::None => {
                let s = self.numbered(settled);
                let text = match focus {
                    true => format!("{} · {}", status(&s), scene::focus_line(&s)),
                    false => status(&s),
                };
                read_reply(id, text, &s)
            }
            Observe::Diff => {
                let (before, s) = self.hand_over(settled);
                let text = match focus {
                    true => scene::key_diff(before, &s),
                    false => scene::diff(before, &s),
                };
                read_reply(id, text, &s)
            }
            Observe::Scene => {
                let s = self.hand_over(settled).1;
                read_reply(id, scene::write(&s, Format::Rows, &Filter::default()), &s)
            }
        }
    }

    /// Hovers each target in turn and lists what each shows: its tooltips and the flags its
    /// hover raised since the last read. A target it cannot reach gets its refusal and the
    /// rest go on. The next diff runs from the last hover, and the tooltips the hovers showed
    /// stay out of the next read's seen words: this reply named them.
    fn hover_many(&mut self, id: u64, targets: &[Target], max_ms: u64) -> Reply {
        let before = self.last_read.clone();
        let seen_before: HashSet<u64> = self.seen_since_read.keys().copied().collect();
        let mut tips: HashSet<u64> = HashSet::new();
        let mut settled = true;
        let mut lines = Vec::with_capacity(targets.len());
        for (i, target) in targets.iter().enumerate() {
            let head = format!("{} {}", i + 1, target_words(target));
            let at = match self.locate_for(id, target, Aim::Hover) {
                Ok(at) => at,
                Err(refused) => {
                    lines.push(format!("{head}: {}", refusal(&refused)));
                    continue;
                }
            };
            self.queue.extend(input::hover(at));
            self.play();
            settled = self.settle(max_ms);
            let still = match settled {
                true => "",
                false => " · moving",
            };
            let card = scene::hover_card(&before, &self.latest);
            lines.push(format!("{head}{still}: {card}"));
            tips.extend(tooltip_places(&self.latest));
        }
        self.seen_since_read
            .retain(|p, _| seen_before.contains(p) || !tips.contains(p));
        let s = self.rebase(settled);
        let text = format!(
            "scene {} · {} hovers\n{}",
            s.header.number,
            targets.len(),
            lines.join("\n")
        );
        read_reply(id, text, &s)
    }

    /// Presses the field with what the run points with, then types after what it holds. A
    /// field that took no focus is refused, and the read goes back.
    fn type_text(
        &mut self,
        id: u64,
        target: &Target,
        text: String,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let at = self.locate(id, target)?;
        let field = self.field_named(target);
        let (press, slow) = match self.pointing() {
            Pointer::Mouse => {
                let primary = egui::PointerButton::Primary;
                let click = input::click(at, primary, egui::Modifiers::NONE);
                (FrameInput::events(click), None)
            }
            Pointer::Finger => self.tap(at),
        };
        let typed = input::text_at_end(text, self.mac());
        let reply = self.act(id, vec![press, typed], observe, max_ms);
        if let Some((r, w)) = field.filter(|(_, w)| !self.has_focus(w)) {
            self.take_back();
            let refused = no_focus(id, &r, &w, at, self.pointing());
            return Err(with_notes(refused, &slow));
        }
        Ok(with_notes(reply, &slow))
    }

    /// Two fingers around the target's middle, as far apart as the box under them allows.
    fn pinch(
        &mut self,
        id: u64,
        target: &Target,
        scale: f32,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let center = self.locate(id, target)?;
        let on = match target {
            Target::Ref(r) => self.resolve(id, r)?.shown,
            Target::Point(_) => self.window(),
        };
        let reach = finger::pinch_reach(center, on, self.window(), scale)
            .map_err(|e| bad_request(id, e))?;
        self.land(finger::pinch_at(center, reach.0)[0]);
        Ok(self.act(id, finger::pinch(center, reach), observe, max_ms))
    }

    /// Drops files at a point, or on the window's middle. A run with no mouse keeps no pointer
    /// where they fell.
    fn drop_files(
        &mut self,
        id: u64,
        paths: &[String],
        at: Option<[f32; 2]>,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let at = match at {
            Some(point) => self.point(id, point)?,
            None => self.window().center(),
        };
        let paths = input::absolute_files(paths).map_err(|e| bad_request(id, e))?;
        let mut frames = input::drop_files(paths, at);
        if !self.pointers().contains(&Pointer::Mouse) {
            frames.push(FrameInput::events(vec![egui::Event::PointerGone]));
        }
        Ok(self.act(id, frames, observe, max_ms))
    }

    /// Holds a finger still at `at` for `ms`: what changed by then, the picture `path` asks
    /// for, and after the lift what `observe` asks. The finger lifts on time whatever the
    /// picture costs or does, since it is drawn after, from the last frame under the finger.
    fn hold(
        &mut self,
        id: u64,
        at: Pos2,
        ms: u64,
        path: Option<String>,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        self.land(at);
        let landed = self.last_step;
        self.rest(Duration::from_millis(ms));
        let settled = !self.repaint_soon();
        let (before, s) = self.hand_over(settled);
        let changed = scene::diff(before, &s);
        let shown = path.map(|path| (path, self.last_output.clone()));
        let lift = finger::up(finger::FIRST, at);
        self.queue.push_back(FrameInput::events(lift));
        self.play();
        let held = self.last_step - landed;
        let near = near_long_press(
            held,
            self.ctx.options(|o| o.input_options.max_click_duration),
        );
        let end = self.act(id, Vec::new(), observe, max_ms);
        let picture = shown
            .map(|(path, output)| self.save_held(id, path, &output))
            .transpose()?;
        let note = format!(
            "while held {ms} ms at {:.0},{:.0}:\n{changed}{}{}after the lift:",
            at.x,
            at.y,
            picture
                .as_ref()
                .map(|p| format!("{}\n", p.text))
                .unwrap_or_default(),
            near.map(|n| format!("{n}\n")).unwrap_or_default(),
        );
        Ok(with_data_of(with_note(end, &note), picture))
    }

    /// Saves the picture of a hold's last frame under the finger. The hold has run by now, so
    /// a failure says so, and gives back the reads the agent does not get.
    fn save_held(
        &mut self,
        id: u64,
        path: String,
        output: &egui::FullOutput,
    ) -> Result<Reply, Reply> {
        let saved = self
            .picture(Some(output))
            .map_err(|e| Reply::err(id, ErrorKind::Io, format!("render failed: {e}")))
            .and_then(|image| save_png(id, &image, path));
        saved.map_err(|mut failed| {
            self.take_back();
            failed
                .text
                .push_str(". The hold ran; do not send it again.");
            let notes = self.turn.strangers.iter().filter_map(|(_, n)| n.as_ref());
            notes.fold(failed, |failed, note| with_tail(failed, note))
        })
    }

    /// A drag that stops at each fraction of the way in `stops`, button down, and says what
    /// changed by each stop; the end replies as `observe` asks.
    fn drag(
        &mut self,
        id: u64,
        (from, to): (Pos2, Pos2),
        stops: &[f32],
        observe: Observe,
        max_ms: u64,
    ) -> Reply {
        let stops = in_order(stops);
        let mut legs = input::drag_legs(from, to, &stops);
        let last = legs.pop().unwrap_or_default();
        let parts = self.play_stops(legs, &stops, max_ms, |stop| {
            let at = from.lerp(to, stop);
            let done = stop * 100.0;
            format!(
                "at {done:.0}% of the drag, pointer at {:.0},{:.0}, button down:",
                at.x, at.y
            )
        });
        with_stops(self.act(id, last, observe, max_ms), &parts)
    }

    /// Plays a drag or swipe leg by leg, settles at each stop, and says what changed by it
    /// under the `label` that names the stop.
    fn play_stops(
        &mut self,
        legs: Vec<Vec<FrameInput>>,
        stops: &[f32],
        max_ms: u64,
        label: impl Fn(f32) -> String,
    ) -> String {
        let mut parts = String::new();
        for (leg, stop) in legs.into_iter().zip(stops) {
            self.queue.extend(leg);
            self.play();
            let settled = self.settle(max_ms);
            let (before, s) = self.hand_over(settled);
            let _ = write!(parts, "{}\n{}", label(*stop), scene::diff(before, &s));
        }
        parts
    }

    /// Swipes a finger from one point to another. It lifts while it moves, so a list coasts,
    /// unless `rest` has it stand still first. At each of `stops` it rests and the reply says
    /// what changed by then.
    fn swipe(
        &mut self,
        id: u64,
        (from, to): (Pos2, Pos2),
        rest: bool,
        stops: &[f32],
        observe: Observe,
        max_ms: u64,
    ) -> Reply {
        let first_touch = !self.ctx.input(|i| i.has_touch_screen());
        let stops = in_order(stops);
        let mut legs = finger::swipe_legs(from, to, &stops);
        let last = legs.pop().unwrap_or_default();
        self.land(from);
        let parts = self.play_stops(legs, &stops, max_ms, |stop| {
            let at = from.lerp(to, stop);
            let done = stop * 100.0;
            format!(
                "at {done:.0}% of the swipe, finger down at {:.0},{:.0}:",
                at.x, at.y
            )
        });
        self.queue.extend(last);
        self.play();
        if rest {
            self.rest_until_still();
        }
        let lift = finger::up(finger::FIRST, to);
        self.queue.push_back(FrameInput::events(lift));
        self.play();
        let stalled = !rest && !self.finger_moves();
        let reply = with_stops(self.act(id, Vec::new(), observe, max_ms), &parts);
        let notes = [
            first_touch.then_some(FIRST_TOUCH),
            stalled.then_some(NO_SPEED),
        ];
        with_notes(reply, notes.into_iter().flatten())
    }

    /// Whether egui reads the pointer as moving, on the last frame.
    fn finger_moves(&self) -> bool {
        self.ctx.input(|i| i.pointer.is_moving())
    }

    /// Holds the finger where it is until egui reads its speed as zero, so a list it drags
    /// stops where it does.
    fn rest_until_still(&mut self) {
        let end = Instant::now() + STILL;
        while self.finger_moves() && Instant::now() < end {
            self.pace();
            self.step();
        }
    }

    /// Where a swipe from `from` by `delta` ends, refused past the window's edge with the
    /// farthest it may go.
    fn moved_by(&self, id: u64, from: Pos2, delta: egui::Vec2) -> Result<Pos2, Reply> {
        let window = self.window();
        finger::end_of(from, delta, window).map_err(|far| {
            bad_request(
                id,
                format!(
                    "a swipe from {:.0},{:.0} by {},{} leaves the {:.0}x{:.0} window; the farthest from here is dx {}, dy {}",
                    from.x, from.y, delta.x, delta.y, window.width(), window.height(), far.x, far.y
                ),
            )
        })
    }

    /// Refuses a swipe so short that egui reads it as a tap.
    fn long_enough(&self, id: u64, from: Pos2, to: Pos2) -> Result<(), Reply> {
        let click = self.ctx.options(|o| o.input_options.max_click_dist);
        let length = from.distance(to);
        if length > click {
            return Ok(());
        }
        Err(bad_request(
            id,
            format!(
                "a swipe of {length:.0} points is a tap to this app, which takes up to {click:.0} for one; move farther, or use ui_tap"
            ),
        ))
    }

    /// A point from the agent, inside the window. This refuses infinity and NaN too.
    fn point(&self, id: u64, [x, y]: [f32; 2]) -> Result<Pos2, Reply> {
        let at = egui::pos2(x, y);
        if !self.window().contains(at) {
            return Err(bad_request(
                id,
                format!(
                    "point {x},{y} is outside the {:.0}x{:.0} window",
                    self.window().width(),
                    self.window().height()
                ),
            ));
        }
        Ok(at)
    }

    /// Where a press lands.
    fn locate(&mut self, id: u64, target: &Target) -> Result<Pos2, Reply> {
        self.locate_for(id, target, Aim::Press)
    }

    /// Where a wheel turns, or a drag or swipe ends.
    fn locate_over(&mut self, id: u64, target: &Target) -> Result<Pos2, Reply> {
        self.locate_for(id, target, Aim::Over)
    }

    fn locate_for(&mut self, id: u64, target: &Target, aim: Aim) -> Result<Pos2, Reply> {
        match target {
            Target::Point(point) => self.point(id, *point),
            Target::Ref(r) => self.aim(id, r, aim),
        }
    }

    /// Where a click lands. A click on a disabled widget's ref is refused, as it would do
    /// nothing, so its reply never reads as though it acted.
    fn locate_click(&mut self, id: u64, target: &Target) -> Result<Pos2, Reply> {
        if let Target::Ref(r) = target {
            let w = self.resolve(id, r)?;
            if w.is_disabled() {
                return Err(disabled(id, r, &w));
            }
        }
        self.locate(id, target)
    }

    /// Where the pointer goes for ref `r`: inside the part of its widget that shows, clear of
    /// any window or popup on top of it, and of any widget on its layer that egui would hand a
    /// click to instead.
    fn aim(&mut self, id: u64, r: &str, aim: Aim) -> Result<Pos2, Reply> {
        let w = self.resolve(id, r)?;
        let shown = w.shown.intersect(self.window());
        if w.hidden || !shown.is_positive() {
            return Err(out_of_view(id, r, &w));
        }
        let Some(layer) = w.layer else {
            return Ok(shown.center());
        };
        let on_top = |at: Pos2| self.ctx.layer_id_at(at).unwrap_or_else(LayerId::background);
        let points = scene::aim_points(shown);
        let past_tooltips = aim == Aim::Hover;
        let clear = |top: LayerId| top == layer || (past_tooltips && top.order == Order::Tooltip);
        let on_layer: Vec<Pos2> = points.into_iter().filter(|at| clear(on_top(*at))).collect();
        if on_layer.is_empty() {
            return Err(covered(id, r, &w, on_top(shown.center()), &self.latest));
        }
        let taker = |at: &Pos2| click_taker(&self.latest, &w, *at);
        match on_layer.iter().find(|at| taker(at).is_none()) {
            Some(at) => Ok(*at),
            None if aim == Aim::Over => Ok(on_layer[0]),
            None => Err(caught(id, r, &w, taker(&on_layer[0]))),
        }
    }

    /// The text field a ref names on the current frame, with the ref.
    fn field_named(&self, target: &Target) -> Option<(String, Widget)> {
        let Target::Ref(r) = target else {
            return None;
        };
        let w = self
            .latest
            .widget(r)
            .filter(|w| w.role.ends_with("input"))?;
        Some((r.clone(), w.clone()))
    }

    fn has_focus(&self, w: &Widget) -> bool {
        self.ctx
            .memory(|m| m.focused())
            .is_some_and(|f| f.value() == w.id)
    }

    /// A ref acts on the widget it named at the last read, if that widget still shows the same
    /// role and words on the current frame. A ref no reply has printed may come from an
    /// earlier run, so it is met first.
    fn resolve(&mut self, id: u64, r: &str) -> Result<Widget, Reply> {
        if !self.printed.contains(r) {
            self.meet(id, r)?;
        }
        let Some(was) = self.known_refs.get(r).cloned() else {
            return Err(unknown_ref(id, r));
        };
        self.step_if_due();
        let here = self.latest.widget(r);
        let Some(w) = here.filter(|w| same_widget(w, &was)) else {
            return Err(ref_gone(id, r, &was, here, &self.latest));
        };
        Ok(w.clone())
    }

    /// Looks for a ref no reply has printed, waiting once a request for the app to settle. The
    /// widget it names is noted for the reply; one that only its order tells apart is refused,
    /// as in another run its ref may have named its twin.
    fn meet(&mut self, id: u64, r: &str) -> Result<(), Reply> {
        self.step_if_due();
        if self.latest.widget(r).is_none() && !self.turn.looked {
            self.settle(DEFAULT_MAX_MS);
            // What the app drew on its own is not what the act changed.
            self.turn = Turn {
                before: self.turn.before.is_some().then(|| self.latest.clone()),
                strangers: std::mem::take(&mut self.turn.strangers),
                looked: true,
                ..Turn::default()
            };
        }
        let Some(w) = self.latest.widget(r).cloned() else {
            self.turn.strangers.push((r.to_owned(), None));
            return Ok(());
        };
        if w.by_order {
            self.turn.strangers.push((r.to_owned(), None));
            return Err(unsure_ref(id, r, &w));
        }
        let note = format!(
            "note: this run had not shown {r} yet; here it is {}",
            scene::at_a_glance(&w)
        );
        if !self.turn.strangers.iter().any(|(s, _)| s == r) {
            self.turn.strangers.push((r.to_owned(), Some(note)));
        }
        self.known_refs.insert(r.to_owned(), w);
        Ok(())
    }

    /// Runs the frame the app asked for if it is already due, so what follows sees the screen
    /// as it is now.
    fn step_if_due(&mut self) {
        if self.due().is_some_and(|at| at <= Instant::now()) {
            self.step();
        }
    }

    fn command(
        &mut self,
        id: u64,
        name: &str,
        args: serde_json::Value,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let Some(command) = self.commands.iter().find(|c| c.name == name) else {
            let have: Vec<&str> = self.commands.iter().map(|c| c.name.as_str()).collect();
            return Err(Reply::err(
                id,
                ErrorKind::UnknownCommand,
                format!("no command \"{name}\"; the app has: {}", have.join(", ")),
            ));
        };
        let app = &mut self.app;
        let result = self
            .shared
            .in_app(|| (command.run)(app, args))
            .map_err(|e| {
                Reply::err(
                    id,
                    ErrorKind::CommandFailed,
                    format!("command \"{name}\" failed: {e:#}"),
                )
            })?;
        Ok(with_result(
            self.act(id, Vec::new(), observe, max_ms),
            result,
        ))
    }

    fn wait_for(
        &mut self,
        id: u64,
        wanted: &Wanted,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let end = Instant::now() + Duration::from_millis(max_ms);
        loop {
            self.step_if_due();
            if self.latest.widgets.iter().any(|w| wanted.matches(w)) {
                let settled = !self.repaint_soon();
                return Ok(match observe {
                    Observe::Diff => {
                        let s = self.rebase(settled);
                        read_reply(id, scene::find(&s, wanted.text), &s)
                    }
                    Observe::None | Observe::Scene => self.observed(id, observe, settled, false),
                });
            }
            if Instant::now() >= end {
                return Err(Reply::err(
                    id,
                    ErrorKind::Timeout,
                    format!("{} after {max_ms} ms", wanted.missing()),
                ));
            }
            self.pace();
            self.step();
        }
    }

    /// A picture of the settled screen, or of the part `region` names, its pixels scaled by
    /// `scale`; saved or inline, saying which read it follows.
    fn screenshot(
        &mut self,
        id: u64,
        path: Option<String>,
        region: Option<[f32; 4]>,
        scale: Option<f32>,
    ) -> Result<Reply, Reply> {
        let scale = picture_scale(scale).map_err(|e| bad_request(id, e))?;
        let ppp = self.ctx.pixels_per_point();
        let part = region
            .map(|r| pixel_box(r, self.window(), ppp))
            .transpose()
            .map_err(|e| bad_request(id, e))?;
        let settled = self.settle(DEFAULT_MAX_MS);
        self.picture_fits().map_err(|e| bad_request(id, e))?;
        let image = self
            .picture(None)
            .map_err(|e| Reply::err(id, ErrorKind::Io, format!("render failed: {e}")))?;
        let image = match part {
            Some([x, y, w, h]) => image::imageops::crop_imm(&image, x, y, w, h).to_image(),
            None => image,
        };
        let image = resized(image, scale);
        let reply = match path {
            Some(path) => save_png(id, &image, path)?,
            None => inline_png(id, &image)?,
        };
        Ok(picture_facts(reply, settled, self.reads))
    }

    /// The most pixels across that the renderer takes an image or draws a picture.
    fn max_texture_side(&self) -> u32 {
        self.frame
            .wgpu_render_state()
            .map_or(MIN_TEXTURE_SIDE, |s| {
                s.device.limits().max_texture_dimension_2d
            })
    }

    /// Whether the renderer can make a picture of the window at its scale.
    fn picture_fits(&self) -> Result<(), String> {
        let px = (self.ctx.content_rect().size() * self.ctx.pixels_per_point()).round();
        let most = self.max_texture_side();
        let fits = |side: f32| (1.0..=most as f32).contains(&side);
        if !fits(px.x) || !fits(px.y) {
            return Err(format!(
                "a picture of {}x{} pixels does not fit: each side must be 1 to {most} pixels. Resize the window first.",
                px.x, px.y
            ));
        }
        Ok(())
    }

    /// The last frame as a window shows it, or an earlier one's `output`.
    fn picture(&mut self, output: Option<&egui::FullOutput>) -> Result<image::RgbaImage, String> {
        let image = self
            .renderer
            .render(&self.ctx, output.unwrap_or(&self.last_output))
            .map_err(|e| e.to_string())?;
        Ok(over(
            image,
            self.app.clear_color(&self.ctx.global_style().visuals),
        ))
    }
}

/// Sets the next frame's time on each repaint request, and wakes the loop when the request
/// comes from another thread. The UI thread checks the deadline itself after each frame.
fn wake_on_repaint(ctx: &egui::Context, deadline: Deadline, tx: Sender<Msg>) {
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

/// The GPU renderer pictures come from; a machine with no adapter fails here, at start.
fn renderer() -> Result<egui_kittest::wgpu::WgpuTestRenderer, String> {
    let setup = egui_kittest::wgpu::default_wgpu_setup();
    let instance = pollster::block_on(setup.new_instance());
    let config = egui_wgpu::WgpuConfiguration {
        wgpu_setup: setup,
        ..Default::default()
    };
    let state = pollster::block_on(egui_wgpu::RenderState::create(
        &config,
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|e| format!("no GPU adapter to draw pictures with: {e}"))?;
    Ok(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(
        state,
    ))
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
fn fit(size: egui::Vec2, min: Option<egui::Vec2>, max: Option<egui::Vec2>) -> egui::Vec2 {
    let size = max.map_or(size, |m| size.min(m));
    min.map_or(size, |m| size.max(m))
}

/// Why a resize took another size than the one asked for.
fn kept_note(asked: egui::Vec2, got: egui::Vec2) -> String {
    let limit = match got.x > asked.x || got.y > asked.y {
        true => "smallest",
        false => "largest",
    };
    format!(
        "the app sets a {limit} window size, so the window is {:.0}x{:.0}, not {:.0}x{:.0}",
        got.x, got.y, asked.x, asked.y
    )
}

/// The words of widgets `seen` that showed and went since the read `last`: neither their ref
/// nor a widget of their role at their place is on `now` or `last`. A label that changed words
/// in place, or a row scrolled away, has not gone. When most of the refs changed, as with a
/// new page or language, what passed in between is no toast, so the list is empty.
fn gone_between(seen: &HashMap<u64, Seen>, now: &Scene, last: &Scene) -> Vec<String> {
    let kept: HashSet<&str> = last.widgets.iter().map(|w| w.r#ref.as_str()).collect();
    let stayed = now
        .widgets
        .iter()
        .filter(|w| kept.contains(w.r#ref.as_str()))
        .count();
    if 2 * stayed < now.widgets.len() {
        return Vec::new();
    }
    let shown = || now.widgets.iter().chain(&last.widgets);
    let refs: HashSet<&str> = shown().map(|w| w.r#ref.as_str()).collect();
    let places: HashSet<u64> = shown().map(place).collect();
    let mut gone: Vec<String> = seen
        .iter()
        .filter(|(p, seen)| !places.contains(p) && !refs.contains(seen.r#ref.as_str()))
        .map(|(_, seen)| seen.name.clone())
        .collect();
    gone.sort();
    gone.dedup();
    gone
}

/// Where a widget sits and what it is, as one number. Two frames of a label whose words
/// change share it.
fn place(w: &Widget) -> u64 {
    let r = w.rect;
    let mut h = ahash::AHasher::default();
    w.role.hash(&mut h);
    [r.min.x, r.min.y, r.max.x, r.max.y]
        .map(|v| v.round() as i32)
        .hash(&mut h);
    h.finish()
}

/// A repaint cause as its file name, line, and reason; never the build machine's full path.
fn cause_text(c: &egui::RepaintCause) -> String {
    let file = std::path::Path::new(c.file)
        .file_name()
        .map_or_else(|| c.file.into(), |n| n.to_string_lossy());
    if c.reason.is_empty() {
        return format!("{file}:{}", c.line);
    }
    format!("{file}:{} {}", c.line, c.reason)
}

/// A region `[x, y, w, h]` from the wire as a box.
fn region_rect([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
}

/// A target as a reply names it: its ref, or its point.
fn target_words(target: &Target) -> String {
    match target {
        Target::Ref(r) => r.clone(),
        Target::Point([x, y]) => format!("{x},{y}"),
    }
}

/// A refused reply as one line: its kind, then its words, as a failed call reads.
fn refusal(reply: &Reply) -> String {
    let kind = reply
        .error
        .as_ref()
        .and_then(|k| serde_json::to_value(k).ok())
        .and_then(|k| k.as_str().map(str::to_owned))
        .unwrap_or_else(|| "error".to_owned());
    format!("{kind}: {}", reply.text)
}

/// Where each widget on a tooltip sits, as the seen list keys it.
fn tooltip_places(s: &Scene) -> Vec<u64> {
    s.widgets
        .iter()
        .filter(|w| s.tooltips.iter().any(|t| w.layer == Some(t.layer)))
        .map(place)
        .collect()
}

fn bad_request(id: u64, text: impl Into<String>) -> Reply {
    Reply::err(id, ErrorKind::BadRequest, text)
}

fn status(s: &Scene) -> String {
    let state = match (&s.header.settled, &s.header.moving_cause) {
        (true, _) => "settled".to_owned(),
        (false, Some(cause)) => format!("moving ({cause})"),
        (false, None) => "moving".to_owned(),
    };
    format!("ok · scene {} · {state}", s.header.number)
}

fn read_reply(id: u64, text: String, s: &Scene) -> Reply {
    Reply {
        data: Some(json!({ "scene": s.header.number, "settled": s.header.settled })),
        ..Reply::ok(id, text)
    }
}

/// What a wait looks for: words, and the role and the box they must show in.
struct Wanted<'a> {
    text: &'a str,
    role: Option<&'a str>,
    region: Option<Rect>,
}

impl Wanted<'_> {
    /// A shown widget that draws something, whose words or value hold the text, case
    /// ignored, with the role and in the box asked for. Every drawn word is some widget's.
    fn matches(&self, w: &Widget) -> bool {
        let holds = [&w.name, &w.value]
            .iter()
            .any(|v| scene::holds_words(v, self.text));
        holds
            && !w.hidden
            && !w.unpainted
            && self.role.is_none_or(|r| w.role == r)
            && self.region.is_none_or(|g| w.lies_in(g))
    }

    /// What no widget showed, in words.
    fn missing(&self) -> String {
        let what = self.role.unwrap_or("widget");
        let place = self
            .region
            .map(|g| {
                format!(
                    " in [{:.0}, {:.0}, {:.0}, {:.0}]",
                    g.min.x,
                    g.min.y,
                    g.width(),
                    g.height()
                )
            })
            .unwrap_or_default();
        format!("no shown {what}{place} held \"{}\"", self.text)
    }
}

/// Whether a widget is still the one a ref named: the same role and words, or for an id the
/// app chose, the same role and id, whatever its words now.
fn same_widget(w: &Widget, was: &Widget) -> bool {
    let named = w.named_id && was.named_id && w.id == was.id;
    w.role == was.role && (w.name == was.name || named)
}

fn unknown_ref(id: u64, r: &str) -> Reply {
    bad_request(
        id,
        format!("no recent scene has shown ref {r}; read the scene and use a ref from it"),
    )
}

fn unsure_ref(id: u64, r: &str, w: &Widget) -> Reply {
    bad_request(
        id,
        format!(
            "{r} is {} \"{}\" here, one of several alike that only their order tells apart, and this run had not shown it, so it may be another one. Read the screen first",
            w.role, w.name
        ),
    )
}

fn out_of_view(id: u64, r: &str, w: &Widget) -> Reply {
    bad_request(
        id,
        format!(
            "{r} {} \"{}\" is out of view; scroll or resize first",
            w.role, w.name
        ),
    )
}

fn disabled(id: u64, r: &str, w: &Widget) -> Reply {
    bad_request(
        id,
        format!(
            "{r} {} \"{}\" is disabled, so a click would do nothing; none was sent. Enable it first, or read the screen for why it is off",
            w.role, w.name
        ),
    )
}

/// A click or tap on text field `r` at `at` left it without focus, so typing went nowhere: say
/// what shows of it, or that it takes no input.
fn no_focus(id: u64, r: &str, w: &Widget, at: Pos2, with: Pointer) -> Reply {
    let press = match with {
        Pointer::Mouse => "click",
        Pointer::Finger => "tap",
    };
    let why = match (w.is_disabled(), w.shown == w.rect) {
        (true, _) => "It is disabled.".to_owned(),
        (false, false) => format!(
            "Only y{:.0}-{:.0} of its y{:.0}-{:.0} shows, cut by its list or panel; scroll it into view and type again.",
            w.shown.min.y, w.shown.max.y, w.rect.min.y, w.rect.max.y
        ),
        (false, true) => {
            "It shows whole, so it takes no typing, like a read-only field.".to_owned()
        }
    };
    bad_request(
        id,
        format!(
            "{r} {} \"{}\" took no focus from a {press} at {:.0},{:.0}, so nothing was typed. {why}",
            w.role, w.name, at.x, at.y
        ),
    )
}

/// Ref `r` lies under another layer at every point tried: a window or a popup.
fn covered(id: u64, r: &str, w: &Widget, top: LayerId, now: &Scene) -> Reply {
    let over = now
        .widgets
        .iter()
        .find(|o| o.role == "window" && o.layer == Some(top))
        .map_or("a window or popup".to_owned(), |o| {
            format!("window \"{}\" ({})", o.name, o.r#ref)
        });
    bad_request(
        id,
        format!(
            "{r} {} \"{}\" is covered by {over}; a click there would land on it. Move or close it first.",
            w.role, w.name
        ),
    )
}

/// The widget egui hands a click at `at` to instead of `w`: one on its layer, added after it,
/// that takes clicks and holds the point, like a control or words the reader may select.
fn click_taker<'a>(now: &'a Scene, w: &Widget, at: Pos2) -> Option<&'a Widget> {
    let takes = |o: &Widget| o.clickable || o.takes_click;
    now.widgets
        .iter()
        .filter(|o| takes(o) && !o.hidden && !o.is_disabled() && o.layer == w.layer)
        .filter(|o| o.hit_order.zip(w.hit_order).is_some_and(|(a, b)| a > b))
        .filter(|o| o.shown.contains(at))
        .max_by_key(|o| o.hit_order)
}

/// Ref `r` lies under a widget that takes the click at every point tried. When that widget
/// lies inside `r`, `r` names a list or another box that holds what takes the clicks.
fn caught(id: u64, r: &str, w: &Widget, taker: Option<&Widget>) -> Reply {
    let holds =
        |o: &&Widget| o.rect.area() < w.rect.area() && w.rect.expand(1.0).contains_rect(o.rect);
    if let Some(o) = taker.filter(holds) {
        return bad_request(
            id,
            format!(
                "{r} {} \"{}\" names a list or other box whose rows take the click at every point tried, like {} {} \"{}\"; a click there would land on a row, not on {r}. To act on a row, click a row in it",
                w.role, w.name, o.r#ref, o.role, o.name
            ),
        );
    }
    let by = taker.map_or("another widget".to_owned(), |o| {
        let drawn = match o.unpainted {
            true => ", which draws nothing",
            false => "",
        };
        format!("{} {} \"{}\"{drawn}", o.r#ref, o.role, o.name)
    });
    bad_request(
        id,
        format!(
            "{r} {} \"{}\" lies under {by}, added later on its layer, so it takes the click at every point tried. A click there would land on it, not on {r}.",
            w.role, w.name
        ),
    )
}

/// Why ref `r` no longer acts: what it was, what it names now, and the refs that show its
/// role and words on the frame `now`.
fn ref_gone(id: u64, r: &str, was: &Widget, here: Option<&Widget>, now: &Scene) -> Reply {
    let same: Vec<String> = now
        .widgets
        .iter()
        .filter(|w| same_widget(w, was))
        .map(|w| w.r#ref.clone())
        .collect();
    let names = here.map_or("nothing".to_owned(), |w| {
        format!("{} \"{}\"", w.role, w.name)
    });
    let listed = match same.is_empty() {
        true => "none".to_owned(),
        false => same.join(", "),
    };
    let text = format!(
        "{r} was {} \"{}\" and now names {names}. Refs with the same words: {listed}. Read the scene again.",
        was.role, was.name,
    );
    Reply {
        data: Some(json!({ "same_words": same })),
        ..Reply::err(id, ErrorKind::RefGone, text)
    }
}

/// A reply with a note on a line before its text.
fn with_note(mut reply: Reply, note: &str) -> Reply {
    reply.text = format!("{note}\n{}", reply.text);
    reply
}

/// A reply with each note on a line before its text, the last one first.
fn with_notes(reply: Reply, notes: impl IntoIterator<Item = impl AsRef<str>>) -> Reply {
    notes
        .into_iter()
        .fold(reply, |reply, note| with_note(reply, note.as_ref()))
}

/// A reply with lines after its text.
fn with_tail(mut reply: Reply, lines: &str) -> Reply {
    reply.text = format!("{}\n{lines}", reply.text.trim_end());
    reply
}

/// What a run's first swipe may run into: egui 0.38 lets a finger drag a `ScrollArea` once it
/// has seen a touch, and tests a press against the frame before.
const FIRST_TOUCH: &str = "note: this is the run's first touch, and egui lets a finger scroll a list from the second one on. If a list did not move, swipe again";
const NO_SPEED: &str =
    "note: the finger had no speed at the lift, as when frames run slow, so nothing coasts";

/// The stops of a drag or swipe in rising order, each once.
fn in_order(stops: &[f32]) -> Vec<f32> {
    let mut stops = stops.to_vec();
    stops.sort_by(f32::total_cmp);
    stops.dedup();
    stops
}

/// A drag's or swipe's reply after the `parts` its stops gave, if any.
fn with_stops(reply: Reply, parts: &str) -> Reply {
    match parts.is_empty() {
        true => reply,
        false => with_note(reply, &format!("{parts}at the end:")),
    }
}

/// How near to the app's long press a finger may lift and be read as neither.
const LONG_PRESS_GAP: f64 = 0.05;

/// A note for a tap that slow frames held down past the app's longest click.
fn held_too_long(held: Duration, long: f64) -> Option<String> {
    (held.as_secs_f64() >= long).then(|| {
        format!(
            "note: the finger was down {} ms, as the app's frames run slow, and a click here ends by {:.0} ms; egui reads no click",
            held.as_millis(),
            long * 1000.0
        )
    })
}

/// A note for a finger that lifted after `held` when egui takes a press of `long` seconds for
/// a long one: around that moment egui may give neither a click nor a long press.
fn near_long_press(held: Duration, long: f64) -> Option<String> {
    let held = held.as_secs_f64();
    ((held - long).abs() <= LONG_PRESS_GAP).then(|| {
        format!(
            "note: the finger lifted after {:.0} ms, close to this app's long press, {:.0} ms; it may give neither a click nor a long press",
            held * 1000.0,
            long * 1000.0
        )
    })
}

/// A reply with the data of `other` beside its own.
fn with_data_of(reply: Reply, other: Option<Reply>) -> Reply {
    let more = other.and_then(|o| o.data).unwrap_or_default();
    with_data(reply, more)
}

/// A reply with the fields of `more` beside its own data.
fn with_data(mut reply: Reply, more: serde_json::Value) -> Reply {
    if let (Some(serde_json::Value::Object(data)), serde_json::Value::Object(more)) =
        (&mut reply.data, more)
    {
        data.extend(more);
    }
    reply
}

/// An action's reply with a command's result before its text and inside its data.
fn with_result(mut reply: Reply, result: serde_json::Value) -> Reply {
    let result = json!({ "result": result });
    reply.text = format!("{result}\n{}", reply.text);
    with_data(reply, result)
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

/// The most a picture's pixels may be scaled up.
const MAX_SCALE: f32 = 4.0;

/// A picture's scale: 1 when none is given, else above 0 and at most [`MAX_SCALE`].
fn picture_scale(scale: Option<f32>) -> Result<f32, String> {
    match scale.unwrap_or(1.0) {
        s if s > 0.0 && s <= MAX_SCALE => Ok(s),
        s => Err(format!(
            "scale must be above 0 and at most {MAX_SCALE}; got {s}"
        )),
    }
}

/// The pixels `[x, y, w, h]` of a region given in points, cut to the window: whole pixels
/// that cover it. Refused when it has no width or height, or lies outside the window.
fn pixel_box([x, y, w, h]: [f32; 4], window: Rect, ppp: f32) -> Result<[u32; 4], String> {
    let finite = [x, y, w, h].iter().all(|v| v.is_finite());
    if !finite || w <= 0.0 || h <= 0.0 {
        return Err(format!(
            "region [{x}, {y}, {w}, {h}] needs numbers, and a width and height above 0"
        ));
    }
    let shown = region_rect([x, y, w, h]).intersect(window);
    if !shown.is_positive() {
        return Err(format!(
            "region [{x}, {y}, {w}, {h}] lies outside the {:.0}x{:.0} window",
            window.width(),
            window.height()
        ));
    }
    let (min, max) = (shown.min * ppp, shown.max * ppp);
    let (x0, y0) = (min.x.floor(), min.y.floor());
    let (x1, y1) = (max.x.ceil(), max.y.ceil());
    Ok([x0, y0, x1 - x0, y1 - y0].map(|v| v as u32))
}

/// The picture with its width and height times `scale`, at least a pixel each.
fn resized(image: image::RgbaImage, scale: f32) -> image::RgbaImage {
    if scale == 1.0 {
        return image;
    }
    let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    let (w, h) = image.dimensions();
    image::imageops::resize(
        &image,
        side(w),
        side(h),
        image::imageops::FilterType::Triangle,
    )
}

/// Saves the picture at `path`, making the folders it names first.
fn save_png(id: u64, image: &image::RgbaImage, path: String) -> Result<Reply, Reply> {
    let (w, h) = image.dimensions();
    let failed = |e: &dyn std::fmt::Display| {
        Reply::err(id, ErrorKind::Io, format!("could not save {path}: {e}"))
    };
    if let Some(folder) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    }
    image
        .save_with_format(&path, image::ImageFormat::Png)
        .map_err(|e| failed(&e))?;
    Ok(Reply {
        data: Some(json!({ "path": path })),
        ..Reply::ok(id, format!("saved {path} ({w}x{h} px)"))
    })
}

fn inline_png(id: u64, image: &image::RgbaImage) -> Result<Reply, Reply> {
    let (w, h) = image.dimensions();
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| {
            Reply::err(
                id,
                ErrorKind::Io,
                format!("could not encode the picture: {e}"),
            )
        })?;
    let data = json!({ "png_base64": base64::engine::general_purpose::STANDARD.encode(&png) });
    Ok(Reply {
        data: Some(data),
        ..Reply::ok(id, format!("{w}x{h} px PNG, {} bytes", png.len()))
    })
}

/// Says in a picture's reply whether the screen had settled and which read it follows.
fn picture_facts(mut reply: Reply, settled: bool, after_scene: u64) -> Reply {
    let state = match settled {
        true => "settled",
        false => "moving",
    };
    reply.text = format!("{} · {state} · after scene {after_scene}", reply.text);
    let facts = json!({ "settled": settled, "after_scene": after_scene });
    with_data(reply, facts)
}

/// The picture laid over the app's clear colour, as a window shows it. The renderer clears
/// to transparent and writes premultiplied colour.
fn over(mut image: image::RgbaImage, clear: [f32; 4]) -> image::RgbaImage {
    for px in image.pixels_mut() {
        let rest = 1.0 - f32::from(px[3]) / 255.0;
        for (c, base) in px.0.iter_mut().zip(clear) {
            *c = (f32::from(*c) + base * 255.0 * rest)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lift_within_50_ms_of_the_long_press_gets_a_note() {
        let noted = |ms| near_long_press(Duration::from_millis(ms), 0.4).is_some();
        assert_eq!([340, 360, 440, 460].map(noted), [false, true, true, false]);
    }

    #[test]
    fn a_transparent_picture_takes_the_clear_colour() {
        let mut image = image::RgbaImage::new(2, 1);
        image.put_pixel(1, 0, image::Rgba([10, 20, 30, 255]));
        let out = over(image, [1.0, 0.5, 0.0, 1.0]);
        assert_eq!(out.get_pixel(0, 0).0, [255, 128, 0, 255]);
        assert_eq!(out.get_pixel(1, 0).0, [10, 20, 30, 255]);
    }

    #[test]
    fn a_picture_saves_into_a_folder_it_makes() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("shots/hover/card.png");
        let reply =
            save_png(1, &image::RgbaImage::new(3, 2), path.display().to_string()).expect("saved");
        assert!(reply.text.ends_with("(3x2 px)"), "{}", reply.text);
        assert_eq!(image::open(&path).expect("a PNG").width(), 3);
    }

    #[test]
    fn a_region_becomes_the_pixels_that_cover_it_inside_the_window() {
        let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(640.0, 480.0));
        assert_eq!(
            pixel_box([10.0, 20.0, 300.0, 200.0], window, 2.0),
            Ok([20, 40, 600, 400])
        );
        assert_eq!(
            pixel_box([10.25, 0.0, 10.0, 10.0], window, 1.0),
            Ok([10, 0, 11, 10]),
            "part pixels count whole"
        );
        assert_eq!(
            pixel_box([600.0, 400.0, 100.0, 100.0], window, 1.0),
            Ok([600, 400, 40, 80]),
            "cut to the window"
        );
        let outside = pixel_box([700.0, 0.0, 10.0, 10.0], window, 1.0).expect_err("outside");
        assert!(outside.contains("outside the 640x480 window"), "{outside}");
        assert!(pixel_box([0.0, 0.0, 0.0, 10.0], window, 1.0).is_err());
        assert!(pixel_box([f32::NAN, 0.0, 10.0, 10.0], window, 1.0).is_err());
    }

    #[test]
    fn a_scale_sizes_the_picture_within_its_bounds() {
        assert_eq!(picture_scale(None), Ok(1.0));
        assert_eq!(picture_scale(Some(0.5)), Ok(0.5));
        for bad in [0.0, -1.0, 4.5, f32::NAN] {
            assert!(picture_scale(Some(bad)).is_err(), "{bad}");
        }
        let image = image::RgbaImage::new(300, 201);
        assert_eq!(resized(image.clone(), 0.5).dimensions(), (150, 101));
        assert_eq!(resized(image, 0.001).dimensions(), (1, 1));
    }

    #[test]
    fn a_command_result_leads_the_text_and_joins_the_data() {
        let s = Scene::default();
        let reply = with_result(read_reply(3, "diff".into(), &s), json!({ "tasks": 2 }));
        assert_eq!(reply.text, "{\"result\":{\"tasks\":2}}\ndiff");
        let data = reply.data.expect("data");
        assert_eq!(data["result"]["tasks"], 2);
        assert_eq!(data["scene"], 0);
    }

    #[test]
    fn a_window_keeps_within_the_apps_limits() {
        let (min, max) = (
            Some(egui::vec2(300.0, 200.0)),
            Some(egui::vec2(800.0, 600.0)),
        );
        let fitted = |w, h| fit(egui::vec2(w, h), min, max);
        assert_eq!(fitted(100.0, 400.0), egui::vec2(300.0, 400.0));
        assert_eq!(fitted(900.0, 100.0), egui::vec2(800.0, 200.0));
        assert_eq!(
            fit(egui::vec2(50.0, 50.0), None, None),
            egui::vec2(50.0, 50.0)
        );
        let note = kept_note(egui::vec2(100.0, 400.0), egui::vec2(300.0, 400.0));
        assert!(
            note.contains("smallest") && note.contains("300x400, not 100x400"),
            "{note}"
        );
        assert!(kept_note(egui::vec2(900.0, 10.0), egui::vec2(800.0, 10.0)).contains("largest"));
    }

    #[test]
    fn a_repaint_cause_names_its_file_without_the_build_machines_path() {
        let cause = egui::RepaintCause {
            file: "/home/someone/.cargo/registry/src/egui-0.38.0/src/context.rs",
            line: 591,
            reason: "".into(),
        };
        assert_eq!(cause_text(&cause), "context.rs:591");
        let cause = egui::RepaintCause {
            reason: "animation".into(),
            ..cause
        };
        assert_eq!(cause_text(&cause), "context.rs:591 animation");
    }

    #[test]
    fn the_status_line_says_settled_or_why_it_moves() {
        let mut s = Scene::default();
        s.header.number = 4;
        s.header.settled = true;
        assert_eq!(status(&s), "ok · scene 4 · settled");
        s.header.settled = false;
        assert_eq!(status(&s), "ok · scene 4 · moving");
        s.header.moving_cause = Some("animation".into());
        assert_eq!(status(&s), "ok · scene 4 · moving (animation)");
    }

    fn label(name: &str, y: f32) -> Widget {
        let rect = Rect::from_min_size(egui::pos2(8.0, y), egui::vec2(60.0, 14.0));
        Widget {
            r#ref: format!("w{name}"),
            id: 0,
            role: "label".into(),
            name: name.into(),
            value: String::new(),
            elided: None,
            rect,
            shown: rect,
            hidden: false,
            clickable: false,
            state: String::new(),
            container: String::new(),
            viewport: None,
            pane: None,
            layer: None,
            covered: false,
            unpainted: false,
            hit_order: None,
            named_id: false,
            by_order: false,
            row_box: None,
            takes_click: false,
            faded: false,
            parts: Vec::new(),
        }
    }

    fn page(names: &[&str]) -> Scene {
        Scene {
            widgets: names
                .iter()
                .enumerate()
                .map(|(i, n)| label(n, 20.0 * i as f32))
                .collect(),
            ..Scene::default()
        }
    }

    fn seen(widgets: &[Widget]) -> HashMap<u64, Seen> {
        widgets
            .iter()
            .map(|w| {
                let seen = Seen {
                    r#ref: w.r#ref.clone(),
                    name: w.name.clone(),
                };
                (place(w), seen)
            })
            .collect()
    }

    #[test]
    fn a_ref_under_an_app_id_still_acts_once_its_words_change() {
        let was = label("Atrás", 10.0);
        let now = label("Back", 10.0);
        assert!(!same_widget(&now, &was), "words alone name it");
        let named = |w: Widget| Widget {
            id: 7,
            named_id: true,
            ..w
        };
        assert!(same_widget(&named(now.clone()), &named(was.clone())));
        let other = Widget {
            id: 8,
            ..named(now)
        };
        assert!(!same_widget(&other, &named(was)), "another widget");
    }

    #[test]
    fn words_that_came_and_went_list_until_the_whole_page_changes() {
        let before = page(&["Home", "Rent", "Food"]);
        let toast = label("Saved", 200.0);
        let mut shown = before.widgets.clone();
        shown.push(toast);
        assert_eq!(gone_between(&seen(&shown), &before, &before), ["Saved"]);
        let mut other = page(&["Settings", "Language", "Theme"]);
        for w in &mut other.widgets {
            w.rect = w.rect.translate(egui::vec2(0.0, 7.0));
        }
        let mut passing = shown.clone();
        passing.extend(
            page(&["Ajustes", "Idioma", "Tema"])
                .widgets
                .into_iter()
                .map(|mut w| {
                    w.rect = w.rect.translate(egui::vec2(3.0, 0.0));
                    w
                }),
        );
        assert!(
            gone_between(&seen(&passing), &other, &before).is_empty(),
            "a page-wide change leaves no list of what passed"
        );
    }
}
