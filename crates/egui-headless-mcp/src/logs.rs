//! Reading an app's captured output: capped chunks, tails, sections, and the panic in it. Pure.

use schemars::JsonSchema;
use serde::Deserialize;

/// Lines a section shows when no `since` is given.
const SECTION_LINES: usize = 40;

// Which output `app_log` reads. No doc comments here: they would grow the tool's schema.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    #[default]
    All,
    Stdout,
    Stderr,
    App,
}

impl Stream {
    pub fn files(self) -> &'static [&'static str] {
        match self {
            Stream::All => &["stdout", "stderr"],
            Stream::Stdout => &["stdout"],
            Stream::Stderr => &["stderr"],
            Stream::App => &[],
        }
    }

    pub fn has_records(self) -> bool {
        matches!(self, Stream::All | Stream::App)
    }
}

/// Bytes one log read holds at most, so a chatty app cannot fill this server's memory.
pub const READ_CAP: u64 = 64 * 1024;

/// Part of a captured stream: its text and the byte offset it ends at.
#[derive(Debug, Default, PartialEq)]
pub struct Chunk {
    pub text: String,
    pub end: u64,
    /// Bytes after the asked start that the cap left out.
    pub skipped: u64,
}

/// Where a read of a `len`-byte file starts: at `since`, or the cap's width before the end
/// when there is none or `since` lies further back.
pub fn read_start(len: u64, since: Option<u64>) -> u64 {
    let floor = len.saturating_sub(READ_CAP);
    since.unwrap_or(floor).clamp(floor, len)
}

impl Chunk {
    /// Bytes read from `start` on. Bad UTF-8 turns into U+FFFD rather than losing the read,
    /// and a read that starts mid-file where nobody asked drops its first, partial line.
    pub fn new(bytes: &[u8], start: u64, since: Option<u64>) -> Self {
        let text = String::from_utf8_lossy(bytes);
        let text = match start > 0 && since != Some(start) {
            true => text.split_once('\n').map_or("", |(_, rest)| rest),
            false => &text,
        };
        Self {
            text: text.to_owned(),
            end: start + bytes.len() as u64,
            skipped: since.map_or(0, |since| start.saturating_sub(since)),
        }
    }
}

/// The last `n` lines.
pub fn tail(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// A stream's text from `since` on, or its last lines, headed with the byte offset to pass
/// as `since` next time.
pub fn section(name: &str, chunk: &Chunk, since: Option<u64>) -> String {
    let body = match since {
        Some(_) => chunk.text.trim_end().to_owned(),
        None => tail(&chunk.text, SECTION_LINES),
    };
    let (shown, lines) = (body.lines().count(), chunk.text.lines().count());
    let skipped = match (chunk.skipped, since) {
        (0, None) if shown < lines => format!("last {shown} lines of {lines}, "),
        (0, _) => String::new(),
        (n, _) => format!("skipped {n} bytes, "),
    };
    match body.is_empty() {
        true => format!("{name} ({skipped}next {}): (nothing new)", chunk.end),
        false => format!("{name} ({skipped}next {}):\n{body}", chunk.end),
    }
}

/// The last panic in Rust's stderr format: the "panicked at" line and the message under it.
pub fn panic_text(stderr: &str) -> Option<String> {
    let lines: Vec<&str> = stderr.lines().collect();
    let at = lines.iter().rposition(|l| l.contains(" panicked at "))?;
    let message = lines
        .get(at + 1)
        .filter(|l| !l.starts_with("note:") && !l.trim().is_empty());
    Some(match message {
        Some(message) => format!("{}\n{message}", lines[at]),
        None => lines[at].to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail("a\nb\nc\n", 2), "b\nc");
        assert_eq!(tail("", 2), "");
    }

    fn chunk(text: &str, start: u64, since: Option<u64>) -> Chunk {
        Chunk::new(text.as_bytes(), start, since)
    }

    #[test]
    fn a_section_starts_at_since_and_says_where_to_go_next() {
        assert_eq!(
            section("stderr", &chunk("b\nc\n", 2, Some(2)), Some(2)),
            "stderr (next 6):\nb\nc"
        );
        assert_eq!(
            section("stderr", &chunk("", 4, Some(4)), Some(4)),
            "stderr (next 4): (nothing new)"
        );
        assert_eq!(
            section("stdout", &chunk("a\n", 0, None), None),
            "stdout (next 2):\na"
        );
    }

    #[test]
    fn a_section_cut_to_its_last_lines_says_so() {
        let log: String = (0..60).map(|i| format!("line {i}\n")).collect();
        let cut = section("app records", &chunk(&log, 0, None), None);
        assert!(
            cut.starts_with("app records (last 40 lines of 60, next "),
            "{cut}"
        );
        assert!(
            cut.contains("\nline 20\n") && !cut.contains("line 19\n"),
            "{cut}"
        );
        let whole = section("app records", &chunk(&log, 0, Some(0)), Some(0));
        assert!(whole.starts_with("app records (next ") && whole.contains("line 0\n"));
    }

    #[test]
    fn a_read_starts_no_more_than_the_cap_before_the_end() {
        assert_eq!(read_start(100, None), 0);
        assert_eq!(read_start(100, Some(40)), 40);
        assert_eq!(read_start(100, Some(400)), 100);
        let big = READ_CAP * 10;
        assert_eq!(read_start(big, None), big - READ_CAP);
        assert_eq!(read_start(big, Some(0)), big - READ_CAP);
    }

    #[test]
    fn a_capped_read_drops_its_partial_first_line_and_says_what_it_skipped() {
        let got = chunk("ial line\nwhole\n", 1000, Some(10));
        assert_eq!(got.text, "whole\n");
        assert_eq!((got.end, got.skipped), (1015, 990));
        assert!(
            section("stdout", &got, Some(10)).starts_with("stdout (skipped 990 bytes, next 1015):")
        );
        assert_eq!(chunk("ial\nwhole\n", 1000, None).text, "whole\n");
    }

    #[test]
    fn a_tail_of_a_large_log_keeps_its_last_lines() {
        let log: String = (0..100_000).map(|i| format!("line {i}\n")).collect();
        let len = log.len() as u64;
        let start = read_start(len, None);
        let got = chunk(&log[start as usize..], start, None);
        assert!(got.text.len() as u64 <= READ_CAP);
        assert_eq!(tail(&got.text, 2), "line 99998\nline 99999");
    }

    #[test]
    fn bad_bytes_keep_the_panic_readable() {
        let bytes = b"\xff\xfe junk\nthread 'main' panicked at src/main.rs:3:5:\nboom\n";
        let got = Chunk::new(bytes, 0, None);
        assert_eq!(
            panic_text(&got.text).as_deref(),
            Some("thread 'main' panicked at src/main.rs:3:5:\nboom")
        );
    }

    #[test]
    fn finds_the_panic_and_its_message() {
        let stderr = "Compiling todo\nthread 'main' panicked at src/main.rs:3:5:\nboom\nnote: run with `RUST_BACKTRACE=1`\n";
        assert_eq!(
            panic_text(stderr).as_deref(),
            Some("thread 'main' panicked at src/main.rs:3:5:\nboom")
        );
        assert_eq!(panic_text("all fine\n"), None);
    }
}
