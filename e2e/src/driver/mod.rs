//! Window drivers: what a user can do and see in each window of metal-git.
//!
//! Scenarios use only these. The AT-SPI selectors live here, so a change in a
//! window's layout is fixed here and not in every scenario.

mod commit_window;
mod dialog;
mod history_window;
mod push_dialog;

pub use commit_window::{CommitWindowDriver, FileArea};
pub use dialog::DialogDriver;
pub use history_window::HistoryWindowDriver;
pub use push_dialog::{ForcePushConfirmation, PushDialogDriver};

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use waydriver::Session;

use crate::error::{Dialog, DriverError, Result};

/// The dialogs the app shows with gtk::AlertDialog: its errors, and the
/// force push confirmation
const DIALOG: &str = "//Dialog";
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// The dialog that is open, if any.
async fn open_dialog(session: &Arc<Session>) -> Result<Option<Dialog>> {
    let dialogs = session.locate(DIALOG).inspect_all().await?;
    let Some(dialog) = dialogs.first() else {
        return Ok(None);
    };
    let first = format!("({})[1]", DIALOG);
    let names = |role: &str| {
        let xpath = format!("{first}//{role}");
        async move {
            let elements = session.locate(&xpath).inspect_all().await?;
            Ok::<Vec<String>, DriverError>(elements.into_iter().filter_map(|e| e.name).collect())
        }
    };
    let mut texts = names("Label").await?;
    let buttons = names("Button").await?;
    // The buttons' own labels are labels too
    texts.retain(|text| !buttons.contains(text));
    if texts.is_empty() {
        texts.extend(dialog.name.clone());
    }
    Ok(Some(Dialog {
        message: texts.join("\n"),
        buttons,
    }))
}

/// Fails with `DialogOpen` when a dialog is still open, so the operation's
/// input does not go to it, and the dialog is not mistaken for the result
/// of the operation.
async fn ensure_no_dialog(session: &Arc<Session>) -> Result<()> {
    match open_dialog(session).await? {
        Some(dialog) => Err(DriverError::DialogOpen(dialog)),
        None => Ok(()),
    }
}

/// Waits until `done` holds. A dialog that appears meanwhile ends the wait
/// as `UnexpectedDialog` and stays open.
async fn wait_for_outcome<F, Fut>(session: &Arc<Session>, what: &str, mut done: F) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<bool>>,
{
    let deadline = Instant::now() + session.default_timeout();
    loop {
        if let Some(dialog) = open_dialog(session).await? {
            return Err(DriverError::UnexpectedDialog(dialog));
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
