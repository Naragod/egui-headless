//! What the app did that no screen shows: panics, links it opened, text it copied, cursor
//! changes, window commands. A ring buffer that the log request and the scene header read.

use crate::protocol::Reply;
use serde::Serialize;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread::ThreadId;

const CAPACITY: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Record {
    pub seq: u64,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub(crate) struct Journal {
    records: VecDeque<Record>,
    next_seq: u64,
}

impl Journal {
    /// Adds a record, dropping the oldest when full. A repeat of the newest record is skipped,
    /// so an app that sets its title every frame leaves one line.
    pub fn push(&mut self, kind: &str, text: impl Into<String>) {
        let text = text.into();
        if self
            .records
            .back()
            .is_some_and(|r| r.kind == kind && r.text == text)
        {
            return;
        }
        if self.records.len() == CAPACITY {
            self.records.pop_front();
        }
        self.records.push_back(Record {
            seq: self.next_seq,
            kind: kind.to_owned(),
            text,
        });
        self.next_seq += 1;
    }

    pub fn since(&self, seq: u64) -> Vec<Record> {
        self.records
            .iter()
            .filter(|r| r.seq >= seq)
            .cloned()
            .collect()
    }

    /// The sequence number the next record gets.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }
}

/// Locks `m` even after a panic poisoned it: a journal or a deadline stays usable.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The reply to `Request::Log`.
pub(crate) fn log_reply(id: u64, journal: &Mutex<Journal>, since: u64) -> Reply {
    let journal = lock(journal);
    let records = journal.since(since);
    let mut text = String::new();
    for r in &records {
        let _ = writeln!(text, "{} {} {}", r.seq, r.kind, r.text);
    }
    if records.is_empty() {
        let _ = writeln!(text, "no records since {since}");
    }
    let data = serde_json::json!({ "records": records, "next": journal.next_seq() });
    Reply {
        data: Some(data),
        ..Reply::ok(id, text)
    }
}

/// Records every panic with its thread name, then runs the hook that was there before. A panic
/// on the UI thread ends the process, as it ends a windowed app, so the agent sees an exit
/// instead of a socket that never answers.
pub(crate) fn record_panics(journal: Arc<Mutex<Journal>>, ui_thread: ThreadId) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let text = format!("thread '{}' {info}", thread.name().unwrap_or("unnamed"));
        // `try_lock`: a panic while this thread holds the journal must not deadlock here.
        match journal.try_lock() {
            Ok(mut j) => j.push("panic", text),
            Err(TryLockError::Poisoned(p)) => p.into_inner().push("panic", text),
            Err(TryLockError::WouldBlock) => {}
        }
        previous(info);
        if thread.id() == ui_thread {
            std::process::exit(101);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_count_up_and_filter_by_sequence() {
        let mut j = Journal::default();
        j.push("open_url", "https://example.com");
        j.push("copy", "Pay rent");
        assert_eq!(j.next_seq(), 2);
        let late = j.since(1);
        assert_eq!(late.len(), 1);
        assert_eq!(late[0].text, "Pay rent");
    }

    #[test]
    fn a_repeat_of_the_newest_record_is_skipped() {
        let mut j = Journal::default();
        j.push("viewport", "Title(\"Tasks\")");
        j.push("viewport", "Title(\"Tasks\")");
        j.push("cursor", "PointingHand");
        j.push("viewport", "Title(\"Tasks\")");
        assert_eq!(j.since(0).len(), 3);
    }

    #[test]
    fn the_ring_drops_the_oldest() {
        let mut j = Journal::default();
        for i in 0..CAPACITY + 5 {
            j.push("copy", i.to_string());
        }
        let all = j.since(0);
        assert_eq!(all.len(), CAPACITY);
        assert_eq!(all[0].seq, 5);
        assert_eq!(j.next_seq(), (CAPACITY + 5) as u64);
    }

    #[test]
    fn the_log_reply_carries_records_and_next() {
        let j = Mutex::new(Journal::default());
        lock(&j).push("panic", "thread 'worker' panicked at x.rs:1:1:\nboom");
        let reply = log_reply(4, &j, 0);
        assert!(reply.ok);
        assert!(reply.text.contains("worker"), "{}", reply.text);
        let data = reply.data.expect("data");
        assert_eq!(data["next"], 1);
        assert_eq!(data["records"][0]["kind"], "panic");
    }
}
