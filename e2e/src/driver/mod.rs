//! Window drivers: what a user can do and see in each window of metal-git.
//!
//! Scenarios use only these. The AT-SPI selectors live here, so a change in a
//! window's layout is fixed here and not in every scenario.

mod commit_window;
mod history_window;
mod push_dialog;

pub use commit_window::{CommitWindowDriver, FileArea};
pub use history_window::HistoryWindowDriver;
pub use push_dialog::PushDialogDriver;

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use waydriver::Session;

use crate::error::{DriverError, Result};

/// The error dialogs the app shows with gtk::AlertDialog
const ALERT: &str = "//Dialog";
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// The text of the error dialog that is open, if any.
async fn open_alert(session: &Arc<Session>) -> Result<Option<String>> {
    let alerts = session.locate(ALERT).inspect_all().await?;
    let Some(alert) = alerts.first() else {
        return Ok(None);
    };
    let labels = session
        .locate(&format!("({})[1]//Label", ALERT))
        .inspect_all()
        .await?;
    let mut texts: Vec<String> = labels.into_iter().filter_map(|label| label.name).collect();
    if texts.is_empty() {
        texts.extend(alert.name.clone());
    }
    Ok(Some(texts.join("\n")))
}

async fn close_alert(session: &Arc<Session>) -> Result<()> {
    session
        .locate(&format!("({})[1]//Button", ALERT))
        .first()
        .click()
        .await?;
    session.locate(ALERT).wait_for_count(0).await?;
    Ok(())
}

/// Fails with `Unexpected` when an error dialog from something earlier is
/// still open, so it is not mistaken for the result of the next operation.
async fn ensure_no_alert(session: &Arc<Session>) -> Result<()> {
    match open_alert(session).await? {
        Some(text) => Err(DriverError::Unexpected(text)),
        None => Ok(()),
    }
}

/// Waits until `done` holds, or until the app shows an error dialog.
/// An error dialog is closed and returned as `App`.
async fn wait_for_outcome<F, Fut>(session: &Arc<Session>, what: &str, mut done: F) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<bool>>,
{
    let deadline = Instant::now() + session.default_timeout();
    loop {
        if let Some(text) = open_alert(session).await? {
            close_alert(session).await?;
            return Err(DriverError::App(text));
        }
        if done().await? {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(DriverError::Timeout(what.to_string()));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Waits until the history window's status bar shows a message that differs
/// from `before` and that `finished` accepts, and returns it.
///
/// A long operation ends with a message of its own, so this is how its end
/// is seen. Two operations that end with the same message one after the
/// other cannot be told apart this way.
async fn wait_for_status(
    session: &Arc<Session>,
    before: &str,
    what: &str,
    finished: impl Fn(&str) -> bool,
) -> Result<String> {
    let message = std::sync::Mutex::new(String::new());
    wait_for_outcome(session, what, || async {
        let status = history_window::status_message(session).await?;
        let done = status != before && finished(&status);
        *message.lock().unwrap() = status;
        Ok(done)
    })
    .await?;
    Ok(message.into_inner().unwrap())
}

/// Quotes a string for an XPath 1.0 literal.
fn xpath_literal(value: &str) -> String {
    if !value.contains('\'') {
        format!("'{}'", value)
    } else if !value.contains('"') {
        format!("\"{}\"", value)
    } else {
        let parts: Vec<String> = value.split('\'').map(|part| format!("'{}'", part)).collect();
        format!("concat({})", parts.join(", \"'\", "))
    }
}
