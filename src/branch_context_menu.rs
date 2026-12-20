use crate::branch::{find_branch_candidates, BranchCandidate, BranchKind};
use crate::cherry_pick_operation::can_cherry_pick;
use crate::repository_manager::RepositoryManager;
use git2::{Error, Oid};
use gtk::gdk;
use gtk::gio;
use gtk::graphene;
use gtk::prelude::*;
use std::rc::Rc;

const SWITCH_BRANCH_LABEL: &str = "Switch branch";
const ACTION_GROUP_NAME: &str = "branch";
const SWITCH_BRANCH_ACTION: &str = "switch-branch";
const SWITCH_ACTION_PREFIX: &str = "switch-to-";
const ACTION_ATTRIBUTE: &str = "action";
const CHERRY_PICK_LABEL: &str = "Cherry-pick";
const CHERRY_PICK_ACTION: &str = "cherry-pick";

/// The menu of a history row: the branches at its commit to switch to, and
/// cherry-picking its commit onto HEAD. Its items are always the same: an item that does
/// not apply to the commit of the row is disabled, not left out. Only the
/// branches listed under "Switch branch" follow the commit.
///
/// The single popover shared by every history row. It lives on a widget that
/// outlives the rows, because ListView reuses rows and refreshing replaces them.
pub struct BranchContextMenu {
    parent: gtk::Box,
    popover: gtk::PopoverMenu,
    model: RowMenuModel,
    repository_manager: Rc<RepositoryManager>,
    is_busy: Box<dyn Fn() -> bool>,
    on_switch: Rc<dyn Fn(BranchCandidate)>,
    on_cherry_pick: Rc<dyn Fn(Oid)>,
}

impl BranchContextMenu {
    pub fn new(
        parent: &gtk::Box,
        repository_manager: Rc<RepositoryManager>,
        is_busy: impl Fn() -> bool + 'static,
        on_switch: impl Fn(BranchCandidate) + 'static,
        on_cherry_pick: impl Fn(Oid) + 'static,
    ) -> Rc<BranchContextMenu> {
        let model = RowMenuModel::new();
        let popover = gtk::PopoverMenu::from_model(Some(&model.root));
        popover.set_parent(parent);
        Rc::new(BranchContextMenu {
            parent: parent.clone(),
            popover,
            model,
            repository_manager,
            is_busy: Box::new(is_busy),
            on_switch: Rc::new(on_switch),
            on_cherry_pick: Rc::new(on_cherry_pick),
        })
    }

    pub fn attach(
        self: &Rc<Self>,
        row: &impl IsA<gtk::Widget>,
        commit_id: impl Fn() -> Option<Oid> + 'static,
    ) {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(gdk::BUTTON_SECONDARY);

        let menu = Rc::downgrade(self);
        let row_weak = row.upcast_ref::<gtk::Widget>().downgrade();
        gesture.connect_pressed(move |_, _, x, y| {
            let (Some(menu), Some(row), Some(commit_id)) =
                (menu.upgrade(), row_weak.upgrade(), commit_id())
            else {
                return;
            };
            menu.open_or_report(&row, x, y, commit_id);
        });

        row.add_controller(gesture);
    }

    /// Opens the menu from the keyboard, pointing at the middle of the row.
    pub fn open_for_row(&self, row: &gtk::Widget, commit_id: Oid) {
        let x = f64::from(row.width()) / 2.0;
        let y = f64::from(row.height()) / 2.0;
        self.open_or_report(row, x, y, commit_id);
    }

    fn open_or_report(&self, row: &gtk::Widget, x: f64, y: f64, commit_id: Oid) {
        if let Err(error) = self.open(row, x, y, commit_id) {
            crate::gtk_utils::message_box_error(&format!(
                "Failed to load branch candidates: {error:?}"
            ));
        }
    }

    fn open(&self, row: &gtk::Widget, x: f64, y: f64, commit_id: Oid) -> Result<(), Error> {
        let action_group = prepare_menu_for_commit(
            &self.model,
            commit_id,
            &self.repository_manager,
            (self.is_busy)(),
            Rc::clone(&self.on_switch),
            Rc::clone(&self.on_cherry_pick),
        )?;
        self.parent
            .insert_action_group(ACTION_GROUP_NAME, Some(&action_group));

        let point = row
            .compute_point(&self.parent, &graphene::Point::new(x as f32, y as f32))
            .ok_or_else(|| Error::from_str("Failed to locate the history row"))?;
        self.popover.set_pointing_to(Some(&gdk::Rectangle::new(
            point.x() as i32,
            point.y() as i32,
            1,
            1,
        )));
        self.popover.popup();
        Ok(())
    }

    #[cfg(test)]
    pub fn popover(&self) -> &gtk::PopoverMenu {
        &self.popover
    }
}

/// Fills the menu with the branches of the commit, and returns the actions
/// that enable its items for the commit. While another task is running,
/// cherry-picking is disabled like switching, for the task runner would
/// refuse to start it.
fn prepare_menu_for_commit(
    model: &RowMenuModel,
    commit_id: Oid,
    repository_manager: &RepositoryManager,
    is_busy: bool,
    on_switch: Rc<dyn Fn(BranchCandidate)>,
    on_cherry_pick: Rc<dyn Fn(Oid)>,
) -> Result<gio::SimpleActionGroup, Error> {
    let candidates = find_candidates(commit_id, repository_manager, is_busy)?;
    let cherry_pick_enabled =
        !is_busy && can_cherry_pick(&repository_manager.open()?, commit_id)?;
    let actions = create_action_group(&candidates, on_switch);
    actions.add_action(&create_cherry_pick_action(
        commit_id,
        cherry_pick_enabled,
        on_cherry_pick,
    ));
    model.set_candidates(&candidates);
    Ok(actions)
}

/// While another task is running there are no candidates, so nothing can be
/// picked that the task runner would refuse to start.
fn find_candidates(
    commit_id: Oid,
    repository_manager: &RepositoryManager,
    is_busy: bool,
) -> Result<Vec<BranchCandidate>, Error> {
    if is_busy {
        return Ok(Vec::new());
    }
    find_branch_candidates(&repository_manager.open()?, commit_id)
}

/// The items of the row menu, made once and kept for every row.
struct RowMenuModel {
    root: gio::Menu,
    /// The branches to switch to, which change with the commit
    switch_branch: gio::Menu,
}

impl RowMenuModel {
    fn new() -> RowMenuModel {
        let root = gio::Menu::new();
        let switch_branch = gio::Menu::new();
        let item = gio::MenuItem::new_submenu(Some(SWITCH_BRANCH_LABEL), &switch_branch);
        // The action only makes the item follow whether there is a branch to
        // switch to: GTK still opens the submenu, and does not activate it
        item.set_attribute_value(
            ACTION_ATTRIBUTE,
            Some(&format!("{ACTION_GROUP_NAME}.{SWITCH_BRANCH_ACTION}").to_variant()),
        );
        root.append_item(&item);
        let cherry_pick_action = format!("{ACTION_GROUP_NAME}.{CHERRY_PICK_ACTION}");
        root.append(Some(CHERRY_PICK_LABEL), Some(&cherry_pick_action));
        RowMenuModel { root, switch_branch }
    }

    fn set_candidates(&self, candidates: &[BranchCandidate]) {
        self.switch_branch.remove_all();
        for (index, candidate) in candidates.iter().enumerate() {
            let action = format!("{ACTION_GROUP_NAME}.{SWITCH_ACTION_PREFIX}{index}");
            let label = candidate_menu_label(candidate, candidates);
            self.switch_branch.append(Some(&label), Some(&action));
        }
    }
}

fn candidate_menu_label(candidate: &BranchCandidate, candidates: &[BranchCandidate]) -> String {
    let has_duplicate_name = candidates
        .iter()
        .filter(|other| other.name == candidate.name)
        .nth(1)
        .is_some();
    let label = if has_duplicate_name {
        let kind = match candidate.kind {
            BranchKind::Local => "local",
            BranchKind::Remote => "remote",
        };
        format!("{} ({kind})", candidate.name)
    } else {
        candidate.name.clone()
    };
    label.replace('_', "__")
}

/// The actions of the row menu for one commit. Each item of the menu has its
/// action here, enabled only when the item applies to the commit.
fn create_action_group(
    candidates: &[BranchCandidate],
    on_switch: Rc<dyn Fn(BranchCandidate)>,
) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();

    let switch_branch = gio::SimpleAction::new(SWITCH_BRANCH_ACTION, None);
    switch_branch.set_enabled(!candidates.is_empty());
    group.add_action(&switch_branch);

    for (index, candidate) in candidates.iter().cloned().enumerate() {
        let action = gio::SimpleAction::new(&format!("{SWITCH_ACTION_PREFIX}{index}"), None);
        action.set_enabled(!candidate.is_current);

        let on_switch = Rc::clone(&on_switch);
        action.connect_activate(move |_, _| on_switch(candidate.clone()));
        group.add_action(&action);
    }

    group
}

fn create_cherry_pick_action(
    commit_id: Oid,
    enabled: bool,
    on_cherry_pick: Rc<dyn Fn(Oid)>,
) -> gio::SimpleAction {
    let action = gio::SimpleAction::new(CHERRY_PICK_ACTION, None);
    action.set_enabled(enabled);
    action.connect_activate(move |_, _| on_cherry_pick(commit_id));
    action
}

#[cfg(test)]
#[path = "branch_context_menu_tests.rs"]
mod tests;
