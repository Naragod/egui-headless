//! Acts that take more than one frame of input: taps, holds, drags, swipes, pinches, and typing.

use super::Runner;
use super::aim::{Aim, no_focus};
use super::picture::save_png;
use super::reply::{bad_request, with_data_of, with_note, with_notes, with_tail};
use crate::input::{self, FrameInput};
use crate::protocol::{DEFAULT_MAX_MS, ErrorKind, Observe, Reply, Target};
use crate::surface::Pointer;
use crate::{finger, scene};
use egui::Pos2;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// How long a tapping finger stays down: long enough to draw a pressed look, far short of
/// egui's long press.
const TAP: Duration = Duration::from_millis(80);
/// The least time from a click to the next finger down, in seconds. A hand takes longer, and
/// egui shows no tooltip for a pointer that landed within 0.1 s of a click.
const HAND_GAP: f32 = 0.12;
/// The longest a finger waits at a swipe's end for egui to read it as still. It takes about
/// 100 ms.
const STILL: Duration = Duration::from_millis(500);
/// What a run's first swipe may run into: egui 0.38 lets a finger drag a `ScrollArea` once it
/// has seen a touch, and tests a press against the frame before.
const FIRST_TOUCH: &str = "note: this is the run's first touch, and egui lets a finger scroll a list from the second one on. If a list did not move, swipe again";
const NO_SPEED: &str =
    "note: the finger had no speed at the lift, as when frames run slow, so nothing coasts";
/// How near to the app's long press a finger may lift and be read as neither.
const LONG_PRESS_GAP: f64 = 0.05;

impl<A: eframe::App> Runner<A> {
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
    pub(super) fn tap(&mut self, at: Pos2) -> (FrameInput, Option<String>) {
        self.land(at);
        let landed = self.last_step;
        if landed.elapsed() < TAP {
            self.rest(TAP);
        }
        let long = self.ctx.options(|o| o.input_options.max_click_duration);
        let lift = FrameInput::events(finger::up(finger::FIRST, at));
        (lift, held_too_long(landed.elapsed(), long))
    }

    /// Presses the field with what the run points with, then types after what it holds. A
    /// field that took no focus is refused, and the read goes back.
    pub(super) fn type_text(
        &mut self,
        id: u64,
        target: &Target,
        text: String,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        self.uncover(id, target, max_ms)?;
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

    /// Closes the keyboard when it lies over the widget `target` names, as a person would to
    /// reach the field.
    fn uncover(&mut self, id: u64, target: &Target, max_ms: u64) -> Result<(), Reply> {
        let Target::Ref(r) = target else {
            return Ok(());
        };
        let w = self.resolve(id, r)?;
        if !scene::waits_on_keyboard(&self.latest, &w) {
            return Ok(());
        }
        self.keyboard = self.keyboard.closed();
        self.settle(max_ms.min(DEFAULT_MAX_MS));
        let note = "closed the keyboard, which lay over the field";
        self.turn.notes.push(note.to_owned());
        Ok(())
    }

    /// Two fingers around the target's middle, as far apart as the box under them allows, and
    /// clear of what the device lays over the app.
    pub(super) fn pinch(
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
            Target::Point(_) | Target::Named { .. } => self.window(),
        };
        // A center under a guessed cover has no free part around it.
        let free = Some(scene::free_part(&self.latest.covers, self.window()));
        let room = free
            .filter(|free| free.contains(center))
            .unwrap_or(self.window());
        let reach = finger::pinch_reach(center, on.intersect(room), room, scale)
            .map_err(|e| bad_request(id, e))?;
        let fingers = finger::pinch_at(center, reach.0);
        // The strip beside the camera has the keyboard for a neighbour, not a room of its own.
        if scene::over(&self.latest.covers, center).is_none() {
            for at in fingers {
                let what = || format!("a finger of this pinch, at {:.0},{:.0},", at.x, at.y);
                self.clear(id, Aim::Press, &[at], what)?;
            }
        }
        self.land(fingers[0]);
        Ok(self.act(id, finger::pinch(center, reach), observe, max_ms))
    }

    /// Drops files at a point, or on the window's middle. A run with no mouse keeps no pointer
    /// where they fell.
    pub(super) fn drop_files(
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
    pub(super) fn hold(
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
        let shown = path.map(|path| {
            let covers = self.latest.covers.clone();
            (path, self.last_output.clone(), covers)
        });
        self.holds_picture = shown.is_some();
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
            .map(|(path, output, covers)| self.save_held(id, path, &output, &covers))
            .transpose();
        self.holds_picture = false;
        let picture = picture?;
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
        covers: &[scene::Cover],
    ) -> Result<Reply, Reply> {
        let saved = self
            .picture(output, covers)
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
    pub(super) fn drag(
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
    pub(super) fn swipe(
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
    pub(super) fn moved_by(&self, id: u64, from: Pos2, delta: egui::Vec2) -> Result<Pos2, Reply> {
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
    pub(super) fn long_enough(&self, id: u64, from: Pos2, to: Pos2) -> Result<(), Reply> {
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
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lift_within_50_ms_of_the_long_press_gets_a_note() {
        let noted = |ms| near_long_press(Duration::from_millis(ms), 0.4).is_some();
        assert_eq!([340, 360, 440, 460].map(noted), [false, true, true, false]);
    }
}
