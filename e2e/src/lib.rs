//! End-to-end tests for metal-git.
//!
//! metal-git runs as its own process in a headless Mutter session, and the
//! tests drive it from outside through AT-SPI with waydriver, as a user would.

mod app;
pub mod driver;
mod error;
mod fixture;
mod git_cli;

pub use app::MetalGitApp;
pub use driver::{
    CommitWindowDriver, DialogDriver, FileArea, ForcePushConfirmation, HistoryWindowDriver,
    PushDialogDriver,
};
pub use error::{Dialog, DriverError, Result};
pub use fixture::Fixture;
pub use git_cli::GitCli;
