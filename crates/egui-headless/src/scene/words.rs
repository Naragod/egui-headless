//! App text as an agent reads it: escaped, cut, and folded for a search.

use std::fmt::Write as _;

/// Words longer than this are cut in view; matching still reads them whole.
const MAX_WORDS: usize = 100;

/// Words as shown, on one line inside quotes: cut at [`MAX_WORDS`] characters, then quotes,
/// backslashes, tabs, line ends, and other control characters escaped, so app text can never
/// end a quote, a cell, or a line. Marks that draw nothing drop; an icon font's private
/// glyph prints as its code, so an icon never reads as empty words.
pub(super) fn words(text: &str) -> String {
    words_in(text, false)
}

/// [`words`]; with `full`, never cut.
pub(super) fn words_in(text: &str, full: bool) -> String {
    let most = match full {
        true => usize::MAX,
        false => MAX_WORDS,
    };
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !is_zero_width(*c)).take(most) {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() || is_private_use(c) || matches!(c, '\u{2028}' | '\u{2029}') => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    if text
        .chars()
        .filter(|c| !is_zero_width(*c))
        .nth(most)
        .is_some()
    {
        out.push_str("[...]");
    }
    out
}

/// A mark that takes no room and draws nothing: zero-width spaces and joiners, direction
/// marks and controls, the byte order mark, variation selectors, and a soft hyphen.
pub(super) fn is_zero_width(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
    )
}

/// A character Unicode leaves to each font, like an icon font's glyphs.
fn is_private_use(c: char) -> bool {
    matches!(
        c,
        '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}'
    )
}

/// `hay` holds `needle` as a reader sees them: case ignored, any run of space as one plain
/// space, and marks that draw nothing left out.
pub fn holds_words(hay: &str, needle: &str) -> bool {
    fold(hay).contains(&fold(needle))
}

fn fold(text: &str) -> String {
    let shown: String = text
        .chars()
        .filter(|c| !is_zero_width(*c))
        .flat_map(char::to_lowercase)
        .collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}
