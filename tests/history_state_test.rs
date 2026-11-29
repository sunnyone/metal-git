extern crate git2;
extern crate metal_git;

use git2::Oid;
use metal_git::history_state::HistoryState;
use std::cell::RefCell;
use std::rc::Rc;

fn oid(n: u8) -> Oid {
	Oid::from_bytes(&[n; 20]).unwrap()
}

#[test]
pub fn nothing_is_chosen_at_first() {
	assert_eq!(None, HistoryState::new().selected_commit());
}

#[test]
pub fn the_parts_are_told_only_when_the_chosen_commit_changes() {
	let state = HistoryState::new();
	let seen = Rc::new(RefCell::new(Vec::new()));
	{
		let seen = seen.clone();
		let w = Rc::downgrade(&state);
		// Told once the commit is set, so that it can be read
		state.connect_selected_commit_changed(move || {
			seen.borrow_mut().push(w.upgrade().unwrap().selected_commit());
		});
	}

	state.select_commit(Some(oid(1)));
	state.select_commit(Some(oid(1)));
	state.select_commit(Some(oid(2)));
	state.select_commit(None);
	state.select_commit(None);

	assert_eq!(vec![Some(oid(1)), Some(oid(2)), None], *seen.borrow());
}
