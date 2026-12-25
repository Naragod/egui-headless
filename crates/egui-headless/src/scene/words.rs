//! App text as an agent reads it: escaped, cut, and folded for a search.

use std::fmt::Write as _;

use crate::text::{fold, is_zero_width};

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

/// A character Unicode leaves to each font, like an icon font's glyphs.
pub(super) fn is_private_use(c: char) -> bool {
    matches!(
        c,
        '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}'
    )
}

/// Both read the same to a reader, as [`holds_words`] compares.
pub(super) fn same_words(a: &str, b: &str) -> bool {
    fold(a) == fold(b)
}

/// Whether `text` has anything to read.
pub(crate) fn has_words(text: &str) -> bool {
    !fold(text).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{holds_whole, holds_whole_words, holds_words};

    #[test]
    fn a_number_is_held_whole_or_not_at_all() {
        for (hay, needle) in [
            ("12 open", "2 open"),
            ("$15.00", "5.00"),
            ("1,234", "234"),
            ("5.00", "5"),
            ("20 open", "2"),
            ("v0.38", "38"),
        ] {
            assert!(holds_words(hay, needle), "{needle} in {hay}");
            assert!(!holds_whole(hay, needle), "{needle} in {hay}");
        }
        for (hay, needle) in [
            ("12 open, 2 open", "2 open"),
            ("Total: 5. Next", "5"),
            ("2 OPEN", "2  open"),
            ("Categories", "categor"),
            ("30 days", "30 d"),
            ("$5.00", "5.00"),
            ("Bill, 5", "5"),
        ] {
            assert!(holds_whole(hay, needle), "{needle} in {hay}");
        }
    }

    #[test]
    fn a_word_is_held_whole_or_not_at_all() {
        for (hay, needle) in [
            ("Delete 10", "Delete 1"),
            ("Book a flight", "OK"),
            ("Notes", "No"),
            ("Zoom 1.5", "Zoom 1"),
        ] {
            assert!(holds_words(hay, needle), "{needle} in {hay}");
            assert!(!holds_whole_words(hay, needle), "{needle} in {hay}");
        }
        for (hay, needle) in [
            ("Book a flight", "book"),
            ("Add a task Enter", "Add a task"),
            ("+Add", "add"),
            ("Notes, no", "No"),
        ] {
            assert!(holds_whole_words(hay, needle), "{needle} in {hay}");
        }
    }

    #[test]
    fn marks_that_draw_nothing_are_no_words() {
        assert!(!has_words(" \u{200b}\n"));
        assert!(has_words("+"));
        assert!(same_words("Save\u{a0}as ", "save  AS"));
        assert!(!same_words("Save", "Save as"));
    }
}
