use super::*;
use git2::{BranchType, Commit, Repository, Signature};
use std::cell::RefCell;
use tempfile::TempDir;

const SUBMENU_LINK_NAME: &str = "submenu";

struct MenuTestRepo {
    _temp_dir: TempDir,
    repository_manager: Rc<RepositoryManager>,
    parent: Oid,
    tip: Oid,
}

impl MenuTestRepo {
    fn new() -> Self {
        let temp_dir = TempDir::with_prefix("branch-context-menu").unwrap();
        let repo = Repository::init(temp_dir.path()).unwrap();
        let parent = commit(&repo, "parent", &[]);
        let parent_commit = repo.find_commit(parent).unwrap();
        let tip = commit(&repo, "tip", &[&parent_commit]);
        repo.set_head("refs/heads/master").unwrap();

        let repository_manager = RepositoryManager::new();
        repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());
        Self {
            _temp_dir: temp_dir,
            repository_manager,
            parent,
            tip,
        }
    }

    fn create_local_branch(&self, name: &str, target: Oid) {
        let repo = self.repository_manager.open().unwrap();
        let commit = repo.find_commit(target).unwrap();
        repo.branch(name, &commit, false).unwrap();
    }

    fn create_remote_branch(&self, name: &str, target: Oid) {
        let repo = self.repository_manager.open().unwrap();
        let (remote_name, _) = name.split_once('/').unwrap();
        repo.remote(remote_name, "https://example.invalid/repository.git")
            .unwrap();
        repo.reference(
            &format!("refs/remotes/{name}"),
            target,
            false,
            "test remote-tracking branch",
        )
        .unwrap();
    }

    fn head_name(&self) -> String {
        self.repository_manager
            .open()
            .unwrap()
            .head()
            .unwrap()
            .shorthand()
            .unwrap()
            .to_owned()
    }

    fn upstream_name(&self, branch_name: &str) -> String {
        self.repository_manager
            .open()
            .unwrap()
            .find_branch(branch_name, BranchType::Local)
            .unwrap()
            .upstream()
            .unwrap()
            .name()
            .unwrap()
            .unwrap()
            .to_owned()
    }
}

fn commit(repo: &Repository, message: &str, parents: &[&Commit<'_>]) -> Oid {
    let signature = Signature::now("test", "test@example.com").unwrap();
    let tree_oid = repo.treebuilder(None).unwrap().write().unwrap();
    let tree = repo.find_tree(tree_oid).unwrap();
    repo.commit(
        Some("refs/heads/master"),
        &signature,
        &signature,
        message,
        &tree,
        parents,
    )
    .unwrap()
}

fn candidate(name: &str, kind: BranchKind, is_current: bool) -> BranchCandidate {
    BranchCandidate {
        name: name.to_owned(),
        kind,
        is_current,
    }
}

fn action_group(candidates: Vec<BranchCandidate>) -> gio::SimpleActionGroup {
    create_action_group(&candidates, Rc::new(|_| {}))
}

fn create_menu_model(candidates: &[BranchCandidate]) -> gio::Menu {
    let model = RowMenuModel::new();
    model.set_candidates(candidates);
    model.root
}

fn create_menu_for_commit(
    commit_id: Oid,
    repository_manager: &RepositoryManager,
    is_busy: bool,
    on_switch: Rc<dyn Fn(BranchCandidate)>,
) -> Result<(gio::Menu, gio::SimpleActionGroup), Error> {
    let model = RowMenuModel::new();
    let group = prepare_menu_for_commit(
        &model,
        commit_id,
        repository_manager,
        is_busy,
        on_switch,
        Rc::new(|_| {}),
    )?;
    Ok((model.root, group))
}

fn item_action(menu: &gio::Menu, index: i32) -> Option<String> {
    menu.item_attribute_value(index, ACTION_ATTRIBUTE, None)
        .and_then(|value| value.get::<String>())
}

fn switch_branch_action(group: &gio::SimpleActionGroup) -> gio::Action {
    group.lookup_action(SWITCH_BRANCH_ACTION).unwrap()
}

fn submenu(menu: &gio::Menu) -> gio::MenuModel {
    menu.item_link(0, SUBMENU_LINK_NAME).unwrap()
}

fn action_for_label(menu: &gio::Menu, group: &gio::SimpleActionGroup, label: &str) -> gio::Action {
    let submenu = submenu(menu);
    let model_label = label.replace('_', "__");
    let index = (0..submenu.n_items())
        .find(|index| {
            submenu
                .item_attribute_value(*index, "label", None)
                .and_then(|value| value.get::<String>())
                .as_deref()
                == Some(model_label.as_str())
        })
        .unwrap();
    group
        .lookup_action(&format!("{SWITCH_ACTION_PREFIX}{index}"))
        .unwrap()
}

#[test]
fn should_keep_the_switch_branch_submenu_and_disable_it_without_candidates() {
    let menu = create_menu_model(&[]);
    let group = action_group(Vec::new());

    assert_eq!(2, menu.n_items());
    assert_eq!(0, submenu(&menu).n_items());
    assert_eq!(
        Some(format!("{ACTION_GROUP_NAME}.{SWITCH_BRANCH_ACTION}")),
        item_action(&menu, 0)
    );
    assert!(!switch_branch_action(&group).is_enabled());
}

#[test]
fn should_enable_the_switch_branch_submenu_with_candidates() {
    let candidates = vec![candidate("master", BranchKind::Local, true)];
    let menu = create_menu_model(&candidates);
    let group = action_group(candidates);

    assert_eq!(
        Some(format!("{ACTION_GROUP_NAME}.{SWITCH_BRANCH_ACTION}")),
        item_action(&menu, 0)
    );
    // Enabled even when the only branch is the current one, which is then
    // disabled in the submenu
    assert!(switch_branch_action(&group).is_enabled());
}

#[test]
fn should_keep_the_same_items_for_every_commit() {
    let test_repo = MenuTestRepo::new();
    test_repo.create_local_branch("feature", test_repo.tip);
    let model = RowMenuModel::new();

    let tip_group = prepare_menu_for_commit(
        &model,
        test_repo.tip,
        &test_repo.repository_manager,
        false,
        Rc::new(|_| {}),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(2, model.root.n_items());
    assert_eq!(2, model.switch_branch.n_items());
    assert!(switch_branch_action(&tip_group).is_enabled());

    let parent_group = prepare_menu_for_commit(
        &model,
        test_repo.parent,
        &test_repo.repository_manager,
        false,
        Rc::new(|_| {}),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(2, model.root.n_items());
    assert_eq!(0, model.switch_branch.n_items());
    assert!(!switch_branch_action(&parent_group).is_enabled());
}

#[test]
fn should_disable_only_the_current_branch_action() {
    let candidates = vec![
        candidate("master", BranchKind::Local, true),
        candidate("feature", BranchKind::Local, false),
    ];
    let menu = create_menu_model(&candidates);
    let group = action_group(candidates);

    assert!(!action_for_label(&menu, &group, "master").is_enabled());
    assert!(action_for_label(&menu, &group, "feature").is_enabled());
}

#[test]
fn should_add_every_candidate_to_the_switch_branch_submenu() {
    let candidates = vec![
        candidate("feature", BranchKind::Local, false),
        candidate("origin/release", BranchKind::Remote, false),
    ];

    let menu = create_menu_model(&candidates);

    assert_eq!(2, submenu(&menu).n_items());
}

#[test]
fn should_escape_mnemonics_in_local_and_remote_candidate_labels() {
    let candidates = vec![
        candidate("feature_test", BranchKind::Local, false),
        candidate("origin/group_feature", BranchKind::Remote, false),
    ];
    let menu = create_menu_model(&candidates);
    let submenu = submenu(&menu);

    assert_eq!(
        Some("feature__test".to_owned()),
        submenu
            .item_attribute_value(0, "label", None)
            .and_then(|value| value.get::<String>())
    );
    assert_eq!(
        Some("origin/group__feature".to_owned()),
        submenu
            .item_attribute_value(1, "label", None)
            .and_then(|value| value.get::<String>())
    );
}

#[test]
fn should_distinguish_same_named_local_and_remote_candidates_and_preserve_actions() {
    let test_repo = MenuTestRepo::new();
    test_repo.create_local_branch("origin/feature", test_repo.tip);
    test_repo.create_remote_branch("origin/feature", test_repo.tip);
    let switched = Rc::new(RefCell::new(Vec::new()));
    let switched_for_action = Rc::clone(&switched);
    let (menu, group) = create_menu_for_commit(
        test_repo.tip,
        &test_repo.repository_manager,
        false,
        Rc::new(move |candidate| switched_for_action.borrow_mut().push(candidate)),
    )
    .unwrap();

    action_for_label(&menu, &group, "origin/feature (local)").activate(None);
    action_for_label(&menu, &group, "origin/feature (remote)").activate(None);

    assert_eq!(
        vec![
            candidate("origin/feature", BranchKind::Local, false),
            candidate("origin/feature", BranchKind::Remote, false),
        ],
        *switched.borrow()
    );
}

#[test]
fn should_use_the_right_clicked_commit_to_build_candidates() {
    let test_repo = MenuTestRepo::new();
    test_repo.create_local_branch("older", test_repo.parent);

    let (menu, _) = create_menu_for_commit(
        test_repo.parent,
        &test_repo.repository_manager,
        false,
        Rc::new(|_| {}),
    )
    .unwrap();
    let submenu = submenu(&menu);

    assert_eq!(1, submenu.n_items());
    assert_eq!(
        Some("older".to_owned()),
        submenu
            .item_attribute_value(0, "label", None)
            .and_then(|value| value.get::<String>())
    );
}

#[test]
fn should_only_report_the_candidate_when_action_is_activated() {
    let test_repo = MenuTestRepo::new();
    test_repo.create_local_branch("feature_test", test_repo.tip);
    let head_before = test_repo.head_name();
    let switched = Rc::new(RefCell::new(Vec::new()));
    let switched_for_action = Rc::clone(&switched);
    let (menu, group) = create_menu_for_commit(
        test_repo.tip,
        &test_repo.repository_manager,
        false,
        Rc::new(move |candidate| switched_for_action.borrow_mut().push(candidate)),
    )
    .unwrap();

    action_for_label(&menu, &group, "feature_test").activate(None);

    assert_eq!(head_before, test_repo.head_name());
    assert_eq!(
        vec![candidate("feature_test", BranchKind::Local, false)],
        *switched.borrow()
    );
}

#[test]
fn should_disable_the_switch_branch_item_while_another_task_is_running() {
    let test_repo = MenuTestRepo::new();
    test_repo.create_local_branch("feature_test", test_repo.tip);

    let (menu, group) = create_menu_for_commit(
        test_repo.tip,
        &test_repo.repository_manager,
        true,
        Rc::new(|_| {}),
    )
    .unwrap();

    assert_eq!(0, submenu(&menu).n_items());
    assert!(!switch_branch_action(&group).is_enabled());
}

fn cherry_pick_menu(
    test_repo: &MenuTestRepo,
    commit_id: Oid,
    is_busy: bool,
    picked: Rc<RefCell<Vec<Oid>>>,
) -> (gio::Menu, gio::SimpleActionGroup) {
    let model = RowMenuModel::new();
    let group = prepare_menu_for_commit(
        &model,
        commit_id,
        &test_repo.repository_manager,
        is_busy,
        Rc::new(|_| {}),
        Rc::new(move |commit_id| picked.borrow_mut().push(commit_id)),
    )
    .unwrap();
    (model.root, group)
}

fn cherry_pick_action(group: &gio::SimpleActionGroup) -> gio::Action {
    group.lookup_action(CHERRY_PICK_ACTION).unwrap()
}

fn assert_cherry_pick_item(menu: &gio::Menu) {
    assert_eq!(2, menu.n_items());
    assert_eq!(
        Some(CHERRY_PICK_LABEL.to_owned()),
        menu.item_attribute_value(1, "label", None)
            .and_then(|value| value.get::<String>())
    );
    assert_eq!(
        Some(format!("{ACTION_GROUP_NAME}.{CHERRY_PICK_ACTION}")),
        item_action(menu, 1)
    );
}

#[test]
fn should_report_the_right_clicked_commit_when_cherry_pick_is_activated() {
    let test_repo = MenuTestRepo::new();
    let picked = Rc::new(RefCell::new(Vec::new()));
    let (menu, group) = cherry_pick_menu(&test_repo, test_repo.parent, false, Rc::clone(&picked));

    assert_cherry_pick_item(&menu);
    let action = cherry_pick_action(&group);
    assert!(action.is_enabled());
    action.activate(None);

    assert_eq!(vec![test_repo.parent], *picked.borrow());
    // Only the history window runs the cherry-pick
    assert_eq!(
        test_repo.tip,
        test_repo.repository_manager.open().unwrap().head().unwrap().target().unwrap()
    );
}

#[test]
fn should_disable_cherry_pick_for_the_head_commit() {
    let test_repo = MenuTestRepo::new();
    let (menu, group) = cherry_pick_menu(&test_repo, test_repo.tip, false, Rc::default());

    assert_cherry_pick_item(&menu);
    assert!(!cherry_pick_action(&group).is_enabled());
}

#[test]
fn should_disable_cherry_pick_for_a_merge_commit() {
    let test_repo = MenuTestRepo::new();
    let merge = {
        let repo = test_repo.repository_manager.open().unwrap();
        let signature = Signature::now("test", "test@example.com").unwrap();
        let tip = repo.find_commit(test_repo.tip).unwrap();
        let parent = repo.find_commit(test_repo.parent).unwrap();
        let tree = tip.tree().unwrap();
        repo.commit(None, &signature, &signature, "merge", &tree, &[&tip, &parent])
            .unwrap()
    };
    let (menu, group) = cherry_pick_menu(&test_repo, merge, false, Rc::default());

    assert_cherry_pick_item(&menu);
    assert!(!cherry_pick_action(&group).is_enabled());
}

#[test]
fn should_disable_cherry_pick_while_another_task_is_running() {
    let test_repo = MenuTestRepo::new();
    let (menu, group) = cherry_pick_menu(&test_repo, test_repo.parent, true, Rc::default());

    assert_cherry_pick_item(&menu);
    assert!(!cherry_pick_action(&group).is_enabled());
}
