//! The frame loop. Each frame runs in eframe's order: agent input into `RawInput`, the app's
//! `raw_input_hook`, `logic` then `ui`, `output_hook`, then textures. Time is the real clock.
//! Theme and style stay the app's; the OS is the host's, or the one the run's surface has.

mod aim;
mod frame;
mod gesture;
mod names;
mod picture;
mod reads;
mod render;
mod reply;
mod reveal;
mod save;
mod wait;

use crate::app::Command;
use crate::bars::{self, Bars, SafeArea};
use crate::input::{self, FrameInput};
use crate::journal;
use crate::keyboard::Keyboard;
use crate::options::{Options, check_size};
use crate::protocol::{
    DEFAULT_MAX_MS, ErrorKind, Format, Observe, Reply, Request, RevealFor, Surface, Target,
};
use crate::scene::{self, Asked, Filter, Scene, Widget};
use crate::sent::{self, Outcome, Sent};
use crate::server::{Msg, Shared};
use crate::surface::{self, Pointer};
use aim::Aim;
use egui::Rect;
use egui_kittest::TestRenderer as _;
use frame::{FRAME, fit, wake_on_repaint};
use picture::renderer;
use reads::{Handover, Seen, tooltip_places};
use reply::{
    bad_request, read_reply, refusal, status, target_words, with_note, with_notes, with_result,
    with_scrolled, with_tail,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use wait::Wanted;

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
    /// Textures the app let go of that a picture of its last frame may still show.
    let_go: Vec<egui::TextureId>,
    /// A held frame's picture is still to be drawn, so nothing in `let_go` is freed yet.
    holds_picture: bool,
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
    /// The words of widgets shown before the last whole read.
    seen_before: HashSet<String>,
    /// What a paste delivers: set by the agent or by the app's own copy.
    clipboard: String,
    copied: Option<String>,
    opened_link: Option<String>,
    cursor: egui::CursorIcon,
    frame_ms: f32,
    system_theme: Option<egui::Theme>,
    /// What the run tests, when it named one.
    surface: Option<Surface>,
    /// How it treats the device's bars.
    safe_area: SafeArea,
    /// The device's keyboard, as the next frame finds it.
    keyboard: Keyboard,
    /// What the frames since the last request came in showed.
    turn: Turn,
    /// Refs a reply that went out printed: the ones the agent can know from this run.
    printed: HashSet<String>,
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
    /// The ref of the control the request's name means.
    named: Option<String>,
    /// Refs the request wrote to a file, which its reply hands over as if it printed them.
    saved: Vec<String>,
    /// What the reply has to say of how the act was sent.
    notes: Vec<String>,
}

impl<A: eframe::App> Runner<A> {
    pub fn new(
        build: impl FnOnce(&eframe::CreationContext<'_>) -> A,
        commands: Vec<Command<A>>,
        options: &Options,
        safe_area: SafeArea,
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
            let_go: Vec::new(),
            holds_picture: false,
            tree: None,
            latest: Scene::default(),
            last_read: Scene::default(),
            handovers: Vec::new(),
            known_refs: HashMap::new(),
            book: scene::RefBook::default(),
            reads: 0,
            seen_since_read: HashMap::new(),
            seen_before: HashSet::new(),
            clipboard: String::new(),
            copied: None,
            opened_link: None,
            cursor: egui::CursorIcon::Default,
            frame_ms: 0.0,
            system_theme: options.system_theme,
            surface: options.surface,
            safe_area,
            keyboard: Keyboard::default(),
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
        self.turn = Turn {
            before: sent::act(&request).map(|_| self.latest.clone()),
            ..Turn::default()
        };
        let answer = self
            .acted(id, request)
            .map(|reply| self.introduced(reply))
            .unwrap_or_else(|refused| {
                let notes = self.turn.notes.iter();
                notes.fold(refused, |refused, note| with_tail(refused, note))
            });
        let printed = self.printed_in(&answer);
        match reply.send(answer) {
            Ok(()) => self.note_printed(printed),
            Err(_) => self.take_back(),
        }
    }

    /// The reply to a request, with what came of an act; or the reply that refused it.
    fn acted(&mut self, id: u64, request: Request) -> Result<Reply, Reply> {
        if let Some(why) = surface::refuse(self.surface, self.ctx.os(), &request) {
            return Err(bad_request(id, why));
        }
        let request = self.by_ref(id, request)?;
        let sent = sent::act(&request);
        let scrolls = match &request {
            Request::Scroll { observe, .. } | Request::Swipe { observe, .. } => Some(*observe),
            _ => None,
        };
        let before = scrolls.and_then(|_| scene::scroll_places(&self.ctx));
        let reply = self.handle(id, request)?;
        let reply = match &sent {
            Some(sent) => self.told(reply, sent),
            None => reply,
        };
        let after = before
            .as_ref()
            .and_then(|_| scene::scroll_places(&self.ctx));
        Ok(match (scrolls, before, after) {
            (Some(observe), Some(before), Some(after)) => {
                let what = scene::scrolled(&before, &after, &self.latest);
                with_scrolled(reply, observe, &what)
            }
            _ => reply,
        })
    }

    /// The reply with a note for each ref the request named that no reply had printed, and for
    /// what else the agent should know of how its act was sent.
    fn introduced(&self, reply: Reply) -> Reply {
        let strangers = self.turn.strangers.iter().filter_map(|(_, n)| n.as_ref());
        with_notes(reply, strangers.chain(&self.turn.notes).rev())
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
        let named = |w: &Widget| format!("{} {}", w.r#ref, scene::called(w));
        let [x, y] = match &sent.target {
            None | Some(Target::Named { .. }) => return String::new(),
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
            Request::SaveScene { path, max_ms } => self.save_scene(id, &path, max_ms),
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
                if key == egui::Key::BrowserBack && m.is_none() && self.keyboard.is_up() {
                    return Ok(self.close_keyboard(id, observe, max_ms));
                }
                let windows = self.ctx.os() == egui::os::OperatingSystem::Windows;
                let events = input::key_events(key, m, windows, &self.clipboard);
                let frames = input::held(events, m);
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
            Request::WaitGone {
                text,
                role,
                observe,
                max_ms,
            } => {
                let wanted = Wanted {
                    text: &text,
                    role: role.as_deref(),
                    region: None,
                };
                self.wait_gone(id, &wanted, observe, max_ms)
            }
            Request::Reveal {
                name,
                role,
                act,
                max_ms,
            } => {
                let asked = Asked {
                    name: &name,
                    role: role.as_deref(),
                    field: act == RevealFor::Type,
                };
                let aim = match act {
                    RevealFor::Hover => Aim::Hover,
                    RevealFor::Press | RevealFor::Type => Aim::Press,
                };
                self.reveal(id, &asked, aim, max_ms)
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

    /// The bars and keyboard the device lays over the app; `None` where it has none.
    fn bars(&self) -> Option<Bars> {
        bars::bars(self.surface, self.size).filter(|_| self.safe_area.shown)
    }

    /// The phone's Back with its keyboard up: the phone closes the keyboard and keeps the key.
    fn close_keyboard(&mut self, id: u64, observe: Observe, max_ms: u64) -> Reply {
        self.keyboard = self.keyboard.closed();
        let reply = self.act_saying_focus(id, Vec::new(), observe, max_ms, true);
        with_note(reply, "closed the keyboard; the app got no key")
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
                let keyboard = scene::keyboard_moved(&self.last_read, &s);
                let focus = focus.then(|| scene::focus_line(&s));
                let parts = [Some(status(&s)), keyboard, focus];
                let text = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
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

/// A region `[x, y, w, h]` from the wire as a box.
fn region_rect([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
