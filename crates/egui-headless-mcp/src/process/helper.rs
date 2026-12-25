//! A stand-in for an app: this test binary run again to follow a short script, so the tests
//! need no shell and run the same on every system.

use std::io::Read;
use std::process::Command;
use std::time::Duration;

use egui_headless::protocol::READY_ENV;

use crate::launch::Spec;

const SCRIPT: &str = "STAND_IN_SCRIPT";
/// The script of the process a `start` step starts.
pub const CHILD: &str = "STAND_IN_CHILD";
/// Runs `stand_in` below alone.
const ARGS: [&str; 6] = [
    "process::helper::stand_in",
    "--exact",
    "--ignored",
    "--nocapture",
    "--test-threads=1",
    "-q",
];

/// What starts a stand-in that takes the steps of `script`, split by `;`, then exits.
pub fn spec(script: &str) -> Spec {
    let exe = std::env::current_exe().expect("exe");
    Spec {
        command: exe.display().to_string(),
        args: ARGS.map(str::to_owned).to_vec(),
        env: [(SCRIPT.to_owned(), script.to_owned())].into(),
        ..Default::default()
    }
}

#[test]
#[ignore = "the app the other tests start"]
fn stand_in() {
    let Ok(script) = std::env::var(SCRIPT) else {
        return;
    };
    for step in script.split(';') {
        let (word, rest) = step.split_once(' ').unwrap_or((step, ""));
        take(word, rest);
    }
    std::process::exit(0);
}

fn take(word: &str, rest: &str) {
    match word {
        "exit" => std::process::exit(rest.parse().expect("a code")),
        "say" => eprintln!("{rest}"),
        "sleep" => std::thread::sleep(Duration::from_millis(rest.parse().expect("ms"))),
        // Waits until stdin closes.
        "stdin" => {
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
        }
        "write" => std::fs::write(rest, "").expect("write"),
        "ready" => std::fs::write(std::env::var(READY_ENV).expect("path"), "").expect("ready"),
        "start" => start_child(),
        _ => panic!("no step {word}"),
    }
}

/// Left running on purpose: the tests look at what becomes of it.
#[allow(clippy::zombie_processes)]
fn start_child() {
    Command::new(std::env::current_exe().expect("exe"))
        .args(ARGS)
        .env(SCRIPT, std::env::var(CHILD).expect("a child's script"))
        .spawn()
        .expect("a child");
}
