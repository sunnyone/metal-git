use std::fmt;

/// A dialog the app showed, as the drivers read it: its text and the names
/// of its buttons. The app shows its errors this way, and asks for some
/// confirmations this way too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    pub message: String,
    pub buttons: Vec<String>,
}

impl fmt::Display for Dialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} (buttons: {})", self.message, self.buttons.join(", "))
    }
}

/// Why a driver call failed.
#[derive(Debug)]
pub enum DriverError {
    /// A dialog the operation did not expect appeared while the driver waited
    /// for its outcome. The driver leaves it open: what it means, and which
    /// button to press, is for the scenario to decide.
    UnexpectedDialog(Dialog),
    /// A dialog was already open before the operation, so the operation was
    /// not done: its input would have gone to the dialog.
    DialogOpen(Dialog),
    /// What the driver waited for did not happen in time, including a control
    /// that stayed disabled
    Timeout(String),
    /// Nothing matched the selector
    NotFound(String),
    /// More than one element matched where one was expected
    Ambiguous(String),
    /// The app did not start, or the test set up something wrongly
    Setup(String),
    /// Any other failure from waydriver
    Waydriver(waydriver::Error),
}

pub type Result<T> = std::result::Result<T, DriverError>;

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriverError::UnexpectedDialog(dialog) => {
                write!(f, "an unexpected dialog appeared: {}", dialog)
            }
            DriverError::DialogOpen(dialog) => write!(f, "a dialog was already open: {}", dialog),
            DriverError::Timeout(message) => write!(f, "timed out: {}", message),
            DriverError::NotFound(message) => write!(f, "not found: {}", message),
            DriverError::Ambiguous(message) => write!(f, "ambiguous: {}", message),
            DriverError::Setup(message) => write!(f, "setup failed: {}", message),
            DriverError::Waydriver(error) => write!(f, "waydriver: {}", error),
        }
    }
}

impl std::error::Error for DriverError {}

impl From<waydriver::Error> for DriverError {
    fn from(error: waydriver::Error) -> Self {
        match error {
            waydriver::Error::Timeout(message) => DriverError::Timeout(message),
            waydriver::Error::ElementNotFound { xpath } => DriverError::NotFound(xpath),
            waydriver::Error::AmbiguousSelector { .. } => DriverError::Ambiguous(error.to_string()),
            other => DriverError::Waydriver(other),
        }
    }
}
