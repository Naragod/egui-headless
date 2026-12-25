//! Run an egui app off screen and let an agent read and drive it as text.
//!
//! The app side: `egui_headless::app(name, |cc| MyApp::new(cc)).run()` behind
//! `egui_headless::wanted()`. The agent side lives in the `egui-headless-mcp` binary, which
//! speaks [`protocol`] to the app over loopback TCP.

pub mod protocol;
pub mod text;

#[cfg(feature = "runner")]
mod app;
#[cfg(feature = "runner")]
mod bars;
#[cfg(feature = "runner")]
mod check;
#[cfg(feature = "runner")]
mod finger;
#[cfg(feature = "runner")]
mod input;
#[cfg(feature = "runner")]
mod journal;
#[cfg(feature = "runner")]
mod keyboard;
#[cfg(feature = "runner")]
mod options;
#[cfg(feature = "runner")]
mod runner;
#[cfg(feature = "runner")]
pub mod scene;
#[cfg(feature = "runner")]
mod sent;
#[cfg(feature = "runner")]
mod server;
#[cfg(feature = "runner")]
mod surface;

#[cfg(feature = "runner")]
pub use app::{HeadlessApp, app};
#[cfg(feature = "runner")]
pub use keyboard::keyboard_up;
#[cfg(feature = "runner")]
pub use options::{ADDR_ENV, BARS_ENV, Options, TOKEN_ENV};
pub use protocol::{PIXELS_PER_POINT_ENV, THEME_ENV};
/// Re-exported so a command's types match the ones `.command(..)` takes.
#[cfg(feature = "runner")]
pub use {anyhow, serde_json};

/// Whether the app should start off screen: `EGUI_HEADLESS=1`.
pub fn wanted() -> bool {
    std::env::var(protocol::HEADLESS_ENV).is_ok_and(|v| v == "1")
}
