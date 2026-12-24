//! When a phone's keyboard is up, from what each frame says.

use egui::{Context, Id};

/// How many frames in a row with no ask for text drop the keyboard: a tap from one field to
/// the next clears egui's ask for a frame.
const QUIET: u8 = 3;

/// Whether the phone's or tablet's keyboard is up over the app, for an app that changes its
/// page by it. False on any other run, and in a window.
pub fn keyboard_up(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(told_at())).unwrap_or(false)
}

/// Tells the app what [`keyboard_up`] says from here on, until its memory is cleared.
pub(crate) fn tell(ctx: &Context, up: bool) {
    ctx.data_mut(|d| d.insert_temp(told_at(), up));
}

fn told_at() -> Id {
    Id::unique("egui_headless keyboard up")
}

/// What a frame asked of the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Nothing,
    /// A field takes text.
    Text,
    /// A field that takes text wants its input started over, as on a tap in it.
    Again,
}

impl Ask {
    pub fn of(ime: Option<&egui::output::IMEOutput>) -> Self {
        match ime {
            None => Self::Nothing,
            Some(ime) if ime.should_interrupt_composition => Self::Again,
            Some(_) => Self::Text,
        }
    }
}

/// What a frame showed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {
    pub ask: Ask,
    pub focus: Option<Id>,
    pub finger_down: bool,
}

/// The keyboard. It follows egui's asks for text, with two steadying rules: it never moves
/// under a finger, and it stays up while the field that asked keeps focus. A page that makes
/// room for the keyboard may push its own field out of view, which stops the ask; without
/// that rule the two would chase each other for ever.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Keyboard {
    up: bool,
    wanted: bool,
    /// The last frame asked.
    asked: bool,
    /// What had focus when a frame last asked.
    field: Option<Id>,
    /// Frames in a row that asked for nothing.
    quiet: u8,
    /// The field Back closed it over, while that field keeps focus.
    closed_on: Option<Id>,
}

impl Keyboard {
    pub fn is_up(self) -> bool {
        self.up
    }

    /// The keyboard after a frame.
    pub fn after(self, seen: &Seen) -> Self {
        let asks = seen.ask != Ask::Nothing;
        let field = match asks {
            true => seen.focus,
            false => self.field,
        };
        // A field out of view that keeps focus is no quiet: the next one still gets its frames.
        let holds = field.is_some() && seen.focus == field;
        let quiet = match asks || holds {
            true => 0,
            false => self.quiet.saturating_add(1),
        };
        // The room Back gives a page may bring the field into view again, which is no new ask.
        let closed_on = self.closed_on.filter(|f| seen.focus == Some(*f));
        let anew = seen.ask == Ask::Again || (asks && !self.asked && closed_on.is_none());
        let let_go = quiet >= QUIET;
        let wanted = anew || (self.wanted && !let_go);
        Self {
            up: match seen.finger_down {
                true => self.up,
                false => wanted,
            },
            wanted,
            asked: asks,
            field,
            quiet,
            closed_on: closed_on.filter(|_| !anew),
        }
    }

    /// The keyboard once the phone's Back closed it: down until a frame asks anew.
    pub fn closed(self) -> Self {
        Self {
            up: false,
            wanted: false,
            closed_on: self.field,
            ..self
        }
    }

    /// Whether it waits on more frames to tell a field's end from a move to the next one.
    pub fn is_counting(self) -> bool {
        self.wanted && self.quiet > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(ask: Ask, focus: Option<&str>) -> Seen {
        Seen {
            ask,
            focus: focus.map(Id::unique),
            finger_down: false,
        }
    }

    /// Whether the keyboard is up after each frame.
    fn run(mut k: Keyboard, frames: &[Seen]) -> (Keyboard, Vec<bool>) {
        let ups = frames
            .iter()
            .map(|s| {
                k = k.after(s);
                k.is_up()
            })
            .collect();
        (k, ups)
    }

    fn raised() -> Keyboard {
        run(Keyboard::default(), &[seen(Ask::Text, Some("name"))]).0
    }

    #[test]
    fn it_rises_when_a_field_asks_and_drops_once_focus_leaves() {
        assert!(raised().is_up());
        let gone = [seen(Ask::Nothing, None); 4];
        assert_eq!(run(raised(), &gone).1, [true, true, false, false]);
    }

    #[test]
    fn it_stays_up_from_one_field_to_the_next() {
        let frames = [
            seen(Ask::Nothing, Some("city")),
            seen(Ask::Text, Some("city")),
        ];
        assert_eq!(run(raised(), &frames).1, [true, true]);
    }

    #[test]
    fn it_stays_up_while_a_field_out_of_view_keeps_focus() {
        let (k, ups) = run(raised(), &[seen(Ask::Nothing, Some("name")); 40]);
        assert!(ups.iter().all(|up| *up), "{ups:?}");
        assert!(!k.is_counting());
        let next = [
            seen(Ask::Nothing, Some("city")),
            seen(Ask::Text, Some("city")),
        ];
        assert_eq!(run(k, &next).1, [true, true], "and from it to the next");
    }

    #[test]
    fn it_never_moves_under_a_finger() {
        let pressed = |s: Seen| Seen {
            finger_down: true,
            ..s
        };
        let ask = seen(Ask::Text, Some("name"));
        assert_eq!(
            run(Keyboard::default(), &[pressed(ask), pressed(ask), ask]).1,
            [false, false, true]
        );
        let gone = seen(Ask::Nothing, None);
        let held = [pressed(gone); 5];
        let (k, ups) = run(raised(), &held);
        assert_eq!(ups, [true; 5]);
        assert!(!k.after(&gone).is_up());
    }

    #[test]
    fn once_closed_it_waits_for_a_new_ask() {
        let still = seen(Ask::Text, Some("name"));
        let (closed, ups) = run(raised().closed(), &[still; 3]);
        assert_eq!(ups, [false; 3]);
        let again = seen(Ask::Again, Some("name"));
        assert!(closed.after(&again).is_up());
        let gone = seen(Ask::Nothing, Some("name"));
        assert_eq!(
            run(closed, &[gone, still]).1,
            [false; 2],
            "the same field, back in view"
        );
        let elsewhere = [seen(Ask::Nothing, Some("city")), still];
        assert_eq!(run(closed, &elsewhere).1, [false, true]);
    }

    #[test]
    fn it_counts_frames_only_while_a_drop_is_in_doubt() {
        let mut k = raised();
        let mut counting = vec![k.is_counting()];
        for _ in 0..3 {
            k = k.after(&seen(Ask::Nothing, None));
            counting.push(k.is_counting());
        }
        assert_eq!(counting, [false, true, true, false]);
    }
}
