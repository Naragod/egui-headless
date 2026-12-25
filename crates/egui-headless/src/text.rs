//! App text compared as a reader sees it.

/// `hay` holds `needle` as a reader sees them: case ignored, any run of space as one plain
/// space, and marks that draw nothing left out.
pub fn holds_words(hay: &str, needle: &str) -> bool {
    fold(hay).contains(&fold(needle))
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
