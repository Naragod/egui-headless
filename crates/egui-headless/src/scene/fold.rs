//! Flag lines, with flags of one cause on one line: nine boxes with no name are one fault to
//! mend, and nine lines would bury the rest.

use super::{Flag, Fold};
use crate::protocol::Severity;

/// The names one line gives before it counts the rest.
const NAMES: usize = 3;

/// The `flags:` part of a read, each line opening with `prefix`; `full` gives every flag a
/// line of its own.
pub(super) fn flag_lines(flags: &[&Flag], prefix: &str, full: bool) -> String {
    if flags.is_empty() {
        return String::new();
    }
    let lines: String = groups(flags, full)
        .iter()
        .map(|g| format!("{}\n", group_line(g, prefix)))
        .collect();
    format!("flags:\n{lines}")
}

/// The flag lines with nothing round them, for a reply that sets them in its own text.
pub(super) fn bare_lines(flags: &[&Flag]) -> Vec<String> {
    let groups = groups(flags, false);
    groups.iter().map(|g| group_line(g, "")).collect()
}

/// Flags of one severity, kind, and cause together, each group where its first flag lies.
fn groups<'a>(flags: &[&'a Flag], full: bool) -> Vec<Vec<&'a Flag>> {
    let mut out: Vec<Vec<&Flag>> = Vec::new();
    for f in flags {
        let cause = cause(f).filter(|_| !full);
        let twin = out
            .iter_mut()
            .find(|g| cause.is_some() && self::cause(g[0]) == cause);
        match twin {
            Some(g) => g.push(f),
            None => out.push(vec![f]),
        }
    }
    out
}

fn cause(f: &Flag) -> Option<(Severity, &str, &str)> {
    let fold = f.fold.as_ref()?;
    Some((f.severity, f.kind, &fold.what))
}

fn group_line(group: &[&Flag], prefix: &str) -> String {
    let first = group[0];
    let severity = format!("{:?}", first.severity).to_lowercase();
    let text = match (&first.fold, group.len()) {
        (Some(fold), 2..) => format!("{}: {}", fold.what, who(group)),
        _ => first.detail.clone(),
    };
    format!("! {prefix}{severity} {} {text}", first.kind)
}

/// The first few a group's flags name, each once with how often, then how many are left.
fn who(group: &[&Flag]) -> String {
    let mut names: Vec<(&str, usize)> = Vec::new();
    for Fold { who, .. } in group.iter().filter_map(|f| f.fold.as_ref()) {
        match names.iter_mut().find(|(n, _)| n == who) {
            Some((_, times)) => *times += 1,
            None => names.push((who, 1)),
        }
    }
    let shown = names.iter().take(NAMES).map(|(n, times)| match times {
        1 => (*n).to_owned(),
        _ => format!("{n} x{times}"),
    });
    let mut out: Vec<String> = shown.collect();
    let left: usize = names.iter().skip(NAMES).map(|(_, times)| times).sum();
    if left > 0 {
        out.push(format!("and {left} more"));
    }
    format!("{} in all, {}", group.len(), out.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(severity: Severity, what: Option<&str>, who: &str) -> Flag {
        Flag {
            severity,
            kind: "COVERED",
            detail: format!("{who} alone"),
            refs: Vec::new(),
            fold: what.map(|what| Fold {
                what: what.into(),
                who: who.into(),
            }),
        }
    }

    fn printed(flags: &[Flag], full: bool) -> Vec<String> {
        let refs: Vec<&Flag> = flags.iter().collect();
        let text = flag_lines(&refs, "", full);
        text.lines().skip(1).map(str::to_owned).collect()
    }

    #[test]
    fn flags_of_one_cause_share_a_line_where_the_first_lies() {
        let warn = |what, who| flag(Severity::Warn, what, who);
        let flags = [
            warn(Some("under a card"), "w1"),
            warn(None, "w2"),
            warn(Some("under a card"), "w3"),
            warn(Some("under a bar"), "w4"),
            flag(Severity::Error, Some("under a card"), "w5"),
            warn(None, "w6"),
        ];
        assert_eq!(
            printed(&flags, false),
            [
                "! warn COVERED under a card: 2 in all, w1, w3",
                "! warn COVERED w2 alone",
                "! warn COVERED w4 alone",
                "! error COVERED w5 alone",
                "! warn COVERED w6 alone",
            ]
        );
        assert_eq!(printed(&flags, true).len(), 6, "full folds none");
    }

    #[test]
    fn a_line_names_three_and_counts_the_rest() {
        let flags = ["a", "b", "a", "c", "d", "d"].map(|who| flag(Severity::Warn, Some("w"), who));
        assert_eq!(
            printed(&flags, false),
            ["! warn COVERED w: 6 in all, a x2, b, c, and 2 more"]
        );
        assert_eq!(flag_lines(&[], "", false), "", "no flags, no heading");
    }
}
