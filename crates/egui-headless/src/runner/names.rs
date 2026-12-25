//! Acts by name: the control a name means on this frame, as the ref the act then goes to.

use super::reply::bad_request;
use super::{Runner, Turn};
use crate::protocol::{DEFAULT_MAX_MS, Reply, Request, Target};
use crate::scene::{self, Asked, Widget};

impl<A: eframe::App> Runner<A> {
    /// The request with a target given by name turned into the ref of the one control that has
    /// it, so every rule for a ref holds from here on. The reply opens with the control.
    pub(super) fn by_ref(&mut self, id: u64, mut request: Request) -> Result<Request, Reply> {
        let field = matches!(request, Request::TypeText { .. });
        let (Request::Click { target, .. }
        | Request::Tap { target, .. }
        | Request::Hold { target, .. }
        | Request::Hover { target, .. }
        | Request::TypeText { target, .. }) = &mut request
        else {
            return Ok(request);
        };
        if let Target::Named { name, role } = target {
            let asked = Asked {
                name,
                role: role.as_deref(),
                field,
            };
            *target = Target::Ref(self.named(id, &asked)?);
        }
        Ok(request)
    }

    /// The ref of the one control a name means. Its very name comes first; names that hold the
    /// words count only once the app has settled, as the very name may still be on its way.
    fn named(&mut self, id: u64, asked: &Asked) -> Result<String, Reply> {
        self.step_if_due();
        if asked.exact(&self.latest).is_empty() {
            self.look();
        }
        let exact = asked.exact(&self.latest);
        let found = match exact.is_empty() {
            true => asked.holding(&self.latest),
            false => exact,
        };
        let found: Vec<Widget> = found.into_iter().cloned().collect();
        if let [one] = found.as_slice() {
            self.turn.notes.push(scene::found(asked, one));
        }
        self.the_one(id, asked, found)
    }

    /// The ref of the one control `found` for a name; a refusal when it holds none or several.
    pub(super) fn the_one(
        &mut self,
        id: u64,
        asked: &Asked,
        found: Vec<Widget>,
    ) -> Result<String, Reply> {
        let (shown, answer) = match found.as_slice() {
            [one] => {
                let r = one.r#ref.clone();
                self.turn.named = Some(r.clone());
                (found, Ok(r))
            }
            [] => {
                let near = scene::closest(asked, &self.latest);
                let why = scene::none(asked, &near);
                self.turn.notes.extend(scene::unlaid_rows(&self.latest));
                let near = near.into_iter().cloned().collect();
                (near, Err(bad_request(id, why)))
            }
            many => {
                let why = scene::several(asked, many);
                (found, Err(bad_request(id, why)))
            }
        };
        // A ref this reply gives acts on the widget it was given for.
        let known = shown.into_iter().map(|w| (w.r#ref.clone(), w));
        self.known_refs.extend(known);
        answer
    }

    /// Waits once a request for the app to settle, so what it is still drawing can show. What
    /// it drew on its own is not what the act changed.
    pub(super) fn look(&mut self) {
        if self.turn.looked {
            return;
        }
        self.settle(DEFAULT_MAX_MS);
        self.turn = Turn {
            before: self.turn.before.is_some().then(|| self.latest.clone()),
            strangers: std::mem::take(&mut self.turn.strangers),
            notes: std::mem::take(&mut self.turn.notes),
            looked: true,
            ..Turn::default()
        };
    }
}
