//! The MCP server agents talk to. It starts egui apps off screen and forwards tool calls to
//! them. With `test` it runs saved tests in place of serving.

mod apps;
mod args;
mod batch;
mod client;
mod faults;
mod launch;
mod logs;
mod outcome;
mod replay;
mod saved;
mod schema;
mod server;

use std::path::PathBuf;
use std::sync::Arc;

use replay::Verdict;
use rmcp::ServiceExt;
use tokio::signal::unix::{SignalKind, signal};

const HELP: &str = "\
egui-headless-mcp                           serve an agent over stdin and stdout
egui-headless-mcp test FILE_OR_FOLDER...    run saved tests on every screen they name

A test ends with 0 when every screen passed, 1 when one failed, and 2 when a file is wrong.
How to write one: https://github.com/Naragod/egui-headless/blob/main/docs/agent-guide.md";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Asked {
    Serve,
    Test(Vec<PathBuf>),
    Say(String),
    Wrong(String),
}

fn asked(args: &[String]) -> Asked {
    match args.first().map(String::as_str) {
        None => Asked::Serve,
        Some("test") => Asked::Test(args[1..].iter().map(PathBuf::from).collect()),
        Some("--help" | "-h" | "help") => Asked::Say(HELP.into()),
        Some("--version" | "-V") => {
            Asked::Say(format!("egui-headless-mcp {}", env!("CARGO_PKG_VERSION")))
        }
        Some(other) => Asked::Wrong(format!("no command {other:?}\n\n{HELP}")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match asked(&args) {
        Asked::Serve => run(async {
            serve().await;
            0
        }),
        Asked::Test(paths) => run(test(paths)),
        Asked::Say(text) => {
            println!("{text}");
            0
        }
        Asked::Wrong(why) => {
            eprintln!("egui-headless-mcp: {why}");
            Verdict::Wrong as i32
        }
    };
    std::process::exit(code);
}

fn run(work: impl Future<Output = i32>) -> i32 {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("egui-headless-mcp: {e}");
            return 1;
        }
    };
    let code = runtime.block_on(work);
    // stdin is read on a blocking thread that nothing can cancel, so a wait for it would keep
    // this process alive after a signal until stdin closed.
    runtime.shutdown_background();
    code
}

/// Runs saved tests until they end or a signal does: the app that runs goes with this process.
async fn test(paths: Vec<PathBuf>) -> i32 {
    let tests = match replay::load(&paths).and_then(|tests| match leftover() {
        Some(var) => Err(vec![format!(
            "{var} is set, which would change every screen; unset it"
        )]),
        None => Ok(tests),
    }) {
        Ok(tests) => tests,
        Err(wrong) => {
            for why in wrong {
                eprintln!("egui-headless-mcp: {why}");
            }
            return Verdict::Wrong as i32;
        }
    };
    let apps = apps::Apps::default();
    let verdict = tokio::select! {
        verdict = replay::run(&tests, &apps, |line| println!("{line}")) => verdict,
        _ = shutdown_signal() => Verdict::Failed,
    };
    apps.stop_all().await;
    verdict as i32
}

/// A setting of the shell's own that each app would take up.
fn leftover() -> Option<String> {
    let mut vars = std::env::vars_os().filter_map(|(k, _)| k.into_string().ok());
    vars.find(|k| k.starts_with("EGUI_HEADLESS_"))
}

async fn serve() {
    let apps = Arc::new(apps::Apps::default());
    let service = server::Server::new(apps.clone())
        .serve(rmcp::transport::stdio())
        .await;
    // Apps die with this server however it ends: stdin closing, a signal, or a failed start.
    match service {
        Ok(service) => {
            tokio::select! {
                _ = service.waiting() => {}
                _ = shutdown_signal() => {}
            }
        }
        Err(e) => eprintln!("egui-headless-mcp: {e}"),
    }
    apps.stop_all().await;
}

async fn shutdown_signal() {
    let streams = [
        SignalKind::terminate(),
        SignalKind::interrupt(),
        SignalKind::hangup(),
    ]
    .map(signal);
    let [Ok(mut term), Ok(mut int), Ok(mut hup)] = streams else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
        _ = hup.recv() => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_argument_serves_and_a_stray_one_is_refused() {
        let ask = |line: &str| {
            let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            asked(&args)
        };
        assert_eq!(ask(""), Asked::Serve);
        assert_eq!(
            ask("test a.json b"),
            Asked::Test(vec!["a.json".into(), "b".into()])
        );
        assert!(matches!(ask("--help"), Asked::Say(text) if text.contains("FILE_OR_FOLDER")));
        assert!(
            matches!(ask("--version"), Asked::Say(text) if text.contains("egui-headless-mcp "))
        );
        assert!(matches!(ask("tset a.json"), Asked::Wrong(why) if why.contains("\"tset\"")));
    }
}
