//! The MCP server agents talk to. It starts egui apps off screen and forwards tool calls to them.

mod apps;
mod args;
mod batch;
mod client;
mod launch;
mod logs;
mod outcome;
mod schema;
mod server;

use std::sync::Arc;

use rmcp::ServiceExt;
use tokio::signal::unix::{SignalKind, signal};

fn main() {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("egui-headless-mcp: {e}");
            std::process::exit(1);
        }
    };
    runtime.block_on(serve());
    // stdin is read on a blocking thread that nothing can cancel, so a wait for it would keep
    // this process alive after a signal until stdin closed.
    runtime.shutdown_background();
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
