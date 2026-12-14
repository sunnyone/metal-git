use std::fmt;

/// Why a driver call failed.
#[derive(Debug)]
pub enum DriverError {
    /// The app reported that this operation failed (the text of its error dialog)
    App(String),
    /// An error dialog from something earlier was already open before the operation
    Unexpected(String),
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
            DriverError::App(message) => write!(f, "the app reported an error: {}", message),
            DriverError::Unexpected(message) => {
                write!(f, "an error dialog was already open: {}", message)
            }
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
