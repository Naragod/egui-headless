//! What differs between systems in how an app, and all it starts, begins and ends. Each file
//! gives the same names, so the rest of the server reads the same everywhere.

#[cfg(unix)]
mod unix;

#[cfg(unix)]
pub use unix::*;
