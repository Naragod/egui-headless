//! Refs that follow content, never egui's id counter, so a stale ref never lands on the
//! wrong row after a row above it goes away.

use super::Widget;
use ahash::{AHashMap as HashMap, AHashSet as HashSet};

/// Two boxes whose middles sit this close share a visual row.
pub const ROW_BAND: f32 = 6.0;
/// Base32 characters in a ref after its `w`: 30 bits, so a clash among a few thousand
/// widgets stays rare.
const REF_LEN: usize = 6;
/// The characters a ref is made of, after its `w`.
const ABC: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
/// A control taller than this spans many rows; the text beside its middle says nothing of it.
pub(super) const TALL: f32 = 6.0 * ROW_BAND;
/// The bits of the mixed hash a ref keeps: 5 a character.
const REF_BITS: u64 = (1 << (5 * REF_LEN)) - 1;

/// Refs handed out so far, so a ref keeps to one widget from frame to frame.
#[derive(Debug, Default)]
pub struct RefBook {
    /// The ref each widget took, by its egui id and key.
    taken: HashMap<(u64, u64), String>,
    /// The egui id and key each ref was first handed to.
    owner: HashMap<String, (u64, u64)>,
}

/// More refs than this, and the book starts over, so a long run keeps its memory bounded.
const BOOK_CAP: usize = 500_000;

impl RefBook {
    /// Whether `r` may name a widget of egui id `id` and key `base`: it is new, or it named
    /// one with the same key; for a key a widget's words alone make, the same widget.
    fn fits(&self, r: &str, id: u64, base: u64, strong: bool) -> bool {
        self.owner.get(r).is_none_or(|(was_id, was_base)| {
            *was_base == base && (strong || id == 0 || *was_id == id)
        })
    }

    fn note(&mut self, r: &str, id: u64, base: u64) {
        if self.owner.len() > BOOK_CAP {
            self.taken.clear();
            self.owner.clear();
        }
        if id != 0 {
            self.taken.insert((id, base), r.to_owned());
        }
        self.owner.entry(r.to_owned()).or_insert((id, base));
    }
}

/// A widget's key, hashed:
/// - a control under an id the app chose: its role and that id;
/// - a control: its role, the words of the first plain text on its row in its container,
///   panel, layer, and scroll area (its anchor), its own words, and its container;
/// - a tall control, or one with no text on its row: its own words, else its egui id;
/// - text, an image, custom paint: its role, its words, and its container.
///
/// Widgets that share a key tell apart by their egui id, which stays as one of them changes
/// its words; paint, which has none, by its place among the same. A widget keeps the ref
/// `book` holds for its id and key; a fresh ref skips one the book gave a widget of another
/// key, or, for a key its words alone make, another widget.
///
/// A ref made any other way than from its key alone is marked `by_order`: egui numbers its
/// widgets by place, so in another run it may name another widget.
pub fn assign(ws: &mut [Widget], book: &mut RefBook) {
    let mut texts: Vec<(f32, usize)> = ws
        .iter()
        .enumerate()
        .filter(|(_, w)| is_plain_text(w))
        .map(|(i, w)| (w.rect.center().y, i))
        .collect();
    texts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut ids: HashMap<u64, u32> = HashMap::with_capacity(ws.len());
    for w in ws.iter().filter(|w| w.id != 0) {
        *ids.entry(w.id).or_insert(0) += 1;
    }
    let keys: Vec<(u64, bool)> = ws
        .iter()
        .map(|w| base_key(ws, &texts, w, w.named_id && ids.get(&w.id) == Some(&1)))
        .collect();
    let mut shared: HashMap<u64, u32> = HashMap::with_capacity(ws.len());
    for (base, _) in &keys {
        *shared.entry(*base).or_insert(0) += 1;
    }
    let mut seen: HashSet<u64> = HashSet::with_capacity(ws.len());
    let mut refs: Vec<Option<String>> = vec![None; ws.len()];
    // Refs the book holds go first, so a fresh ref never takes one a widget here still owns.
    for (i, (w, (base, _))) in ws.iter().zip(&keys).enumerate() {
        let Some(r) = book.taken.get(&(w.id, *base)).filter(|_| w.id != 0) else {
            continue;
        };
        if seen.insert(ref_bits(r)) {
            refs[i] = Some(r.clone());
        }
    }
    let mut count: HashMap<u64, u32> = HashMap::with_capacity(ws.len());
    for (i, (w, (base, strong))) in ws.iter().zip(&keys).enumerate() {
        let nth = count.entry(*base).or_insert(0);
        let mut h = match (shared[base] > 1, w.id) {
            (true, id) if id != 0 => Fnv(*base).field("twin").bytes(&id.to_le_bytes()).0,
            _ => nth_of(*base, *nth),
        };
        *nth += 1;
        if refs[i].is_some() {
            continue;
        }
        // A collision would point two widgets at one ref; rehash the later one until unique.
        while seen.contains(&(mix(h) & REF_BITS)) || !book.fits(&short_ref(h), w.id, *base, *strong)
        {
            h = Fnv(h).bytes(b"+").0;
        }
        seen.insert(mix(h) & REF_BITS);
        refs[i] = Some(short_ref(h));
    }
    for ((w, (base, strong)), r) in ws.iter_mut().zip(&keys).zip(refs) {
        w.r#ref = r.unwrap_or_default();
        let wordless = w.name.is_empty() && !strong;
        w.by_order = shared[base] > 1 || wordless || w.r#ref != short_ref(nth_of(*base, 0));
        book.note(&w.r#ref, w.id, *base);
    }
}

/// The hash of the `nth` widget of a key, for one alone or for paint, which has no egui id.
fn nth_of(base: u64, nth: u32) -> u64 {
    Fnv(base).bytes(&nth.to_le_bytes()).0
}

/// The refs a reply's text prints. A word of the same shape counts as one too.
pub fn refs_in(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| {
            word.strip_prefix('w')
                .is_some_and(|rest| rest.len() == REF_LEN && rest.bytes().all(|b| ABC.contains(&b)))
        })
}

/// The bits a ref holds, read back from its characters.
fn ref_bits(r: &str) -> u64 {
    r.bytes().skip(1).enumerate().fold(0, |bits, (i, c)| {
        let v = ABC.iter().position(|a| *a == c).unwrap_or(0) as u64;
        bits | (v << (5 * i))
    })
}

/// A short ref from a hash: `w` plus [`REF_LEN`] base32 characters of its mixed low bits.
fn short_ref(hash: u64) -> String {
    let mut out = String::from("w");
    let mut v = mix(hash);
    for _ in 0..REF_LEN {
        out.push(ABC[(v & 31) as usize] as char);
        v >>= 5;
    }
    out
}

/// Folds high bits into the low ones a ref keeps.
fn mix(hash: u64) -> u64 {
    hash ^ (hash >> 29)
}

pub fn is_plain_text(w: &Widget) -> bool {
    !w.clickable && matches!(w.role.as_str(), "label" | "text") && !w.name.trim().is_empty()
}

/// FNV-1a, fed piece by piece so a key never needs a string of its own.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(mut self, b: &[u8]) -> Self {
        for x in b {
            self.0 = (self.0 ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3);
        }
        self
    }

    /// A field and its end mark, so "ab|c" and "a|bc" differ.
    fn field(self, s: &str) -> Self {
        self.bytes(s.as_bytes()).bytes(&[0xff])
    }
}

/// The key, and whether more than a widget's words make it: an app's id or a row's anchor.
fn base_key(ws: &[Widget], texts: &[(f32, usize)], w: &Widget, named: bool) -> (u64, bool) {
    let start = Fnv::new().field(&w.role);
    if named {
        return (start.field("named").bytes(&w.id.to_le_bytes()).0, true);
    }
    if !w.clickable {
        return (
            start.field("words").field(&w.name).field(&w.container).0,
            false,
        );
    }
    let row = match w.rect.height() > TALL {
        true => None,
        false => anchor(ws, texts, w),
    };
    if let Some(row) = row {
        let key = start
            .field("row")
            .field(&row.name)
            .field(&w.name)
            .field(&w.container)
            .0;
        return (key, true);
    }
    if !w.name.is_empty() {
        return (
            start.field("own").field(&w.name).field(&w.container).0,
            false,
        );
    }
    (start.field("id").bytes(&w.id.to_le_bytes()).0, false)
}

/// A floating window or popup sits on a layer of its own, named or not.
fn same_layer(a: &Widget, b: &Widget) -> bool {
    match (a.layer, b.layer) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

/// The first plain text on a control's row in the same container, panel, layer, and scroll
/// area: the row's name. Later text, like a count or a status, changes on its own and must
/// not move the ref. The name lies in the control's own row box, else before the control;
/// text after a control with words of its own, outside its row box, belongs to something
/// else, like the page beside a rail. `texts` holds the plain text's middles, sorted.
fn anchor<'a>(ws: &'a [Widget], texts: &[(f32, usize)], w: &Widget) -> Option<&'a Widget> {
    let cy = w.rect.center().y;
    let start = texts.partition_point(|(y, _)| *y <= cy - ROW_BAND);
    let on_row: Vec<&Widget> = texts[start..]
        .iter()
        .take_while(|(y, _)| *y < cy + ROW_BAND)
        .map(|(_, i)| &ws[*i])
        .filter(|o| {
            o.container == w.container
                && o.viewport == w.viewport
                && o.pane == w.pane
                && same_layer(o, w)
        })
        .collect();
    let first = |keep: &dyn Fn(&Widget) -> bool| {
        on_row
            .iter()
            .copied()
            .filter(|o| keep(o))
            .min_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x))
    };
    let in_row = |o: &Widget| {
        w.row_box
            .is_some_and(|b| b.expand(0.5).contains(o.rect.center()))
    };
    first(&in_row)
        .or_else(|| first(&|o| o.rect.center().x < w.rect.min.x))
        .or_else(|| first(&|_| w.name.is_empty()))
}
