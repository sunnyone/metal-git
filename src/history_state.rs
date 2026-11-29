//! The state of a history window that its parts share: for now, the commit
//! chosen in the history.

use git2::Oid;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What a history window has chosen. The window changes it, and the parts that
/// follow it, such as the diff of the chosen commit, are told when it changes.
#[derive(Default)]
pub struct HistoryState {
    selected_commit: Cell<Option<Oid>>,
    selected_commit_changed: RefCell<Vec<Box<dyn Fn()>>>,
}

impl HistoryState {
    pub fn new() -> Rc<HistoryState> {
        Rc::new(HistoryState::default())
    }

    /// The commit chosen in the history, if any.
    pub fn selected_commit(&self) -> Option<Oid> {
        self.selected_commit.get()
    }

    /// Chooses a commit, or none, and tells the parts that follow if it changed.
    /// They are told once the commit is set, so that they can read it.
    pub fn select_commit(&self, oid: Option<Oid>) {
        if self.selected_commit.replace(oid) == oid {
            return;
        }
        for callback in self.selected_commit_changed.borrow().iter() {
            callback();
        }
    }

    /// Calls `callback` whenever the chosen commit changes. A callback must not
    /// connect another, as the callbacks are borrowed while they are called.
    pub fn connect_selected_commit_changed(&self, callback: impl Fn() + 'static) {
        self.selected_commit_changed
            .borrow_mut()
            .push(Box::new(callback));
    }
}
