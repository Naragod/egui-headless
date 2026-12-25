//! What differs between systems in how an app, and all it starts, begins and ends. Each file
//! gives the same names, so the rest of the server reads the same everywhere.

#[cfg(test)]
pub mod helper;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;
