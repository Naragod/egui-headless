//! App text compared as a reader sees it.

/// `hay` holds `needle` as a reader sees them: case ignored, any run of space as one plain
/// space, and marks that draw nothing left out.
pub fn holds_words(hay: &str, needle: &str) -> bool {
    fold(hay).contains(&fold(needle))
}

/// [`holds_words`], and not by cutting a longer number: "12 open" does not hold "2 open".
#[cfg(feature = "runner")]
pub(crate) fn holds_whole(hay: &str, needle: &str) -> bool {
    holds_uncut(hay, needle, cuts_a_number)
}

/// [`holds_words`], and not by cutting a longer number, or by cutting a longer word: "Notes" does not hold "No".
pub fn holds_whole_words(hay: &str, needle: &str) -> bool {
    holds_uncut(hay, needle, |before, needle, after| {
        cuts_a_number(before, needle, after) || cuts_a_word(before, needle, after)
    })
}

/// `hay` holds `needle` in a place that `cuts` nothing, given the words before it, it, and
/// the words after it.
fn holds_uncut(hay: &str, needle: &str, cuts: impl Fn(&str, &str, &str) -> bool) -> bool {
    let (hay, needle) = (fold(hay), fold(needle));
    hay.match_indices(&needle)
        .any(|(at, _)| !cuts(&hay[..at], &needle, &hay[at + needle.len()..]))
}

/// `needle` starts or ends between two letters or digits.
fn cuts_a_word(before: &str, needle: &str, after: &str) -> bool {
    let joined = |left: &str, right: &str| {
        left.ends_with(char::is_alphanumeric) && right.starts_with(char::is_alphanumeric)
    };
    joined(before, needle) || joined(needle, after)
}

/// `needle` starts or ends inside a number that runs on into the words before or after it.
fn cuts_a_number(before: &str, needle: &str, after: &str) -> bool {
    let starts = needle.starts_with(char::is_numeric) && begins_with_number(before.chars().rev());
    let ends = needle.ends_with(char::is_numeric) && begins_with_number(after.chars());
    starts || ends
}

/// The first character is a digit, or a decimal or thousands mark with a digit past it.
fn begins_with_number(mut chars: impl Iterator<Item = char>) -> bool {
    let first = match chars.next() {
        Some('.' | ',') => chars.next(),
        first => first,
    };
    first.is_some_and(char::is_numeric)
}

pub(crate) fn fold(text: &str) -> String {
    let shown: String = text
        .chars()
        .filter(|c| !is_zero_width(*c))
        .flat_map(char::to_lowercase)
        .collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A mark that takes no room and draws nothing: zero-width spaces and joiners, direction
/// marks and controls, the byte order mark, variation selectors, and a soft hyphen.
pub(crate) fn is_zero_width(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
    )
}
