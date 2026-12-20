use super::*;
use git2::{Commit, Repository, Signature};
use gtk::gio;
use std::rc::Weak;
use tempfile::TempDir;

const ACTION_ATTRIBUTE_NAME: &str = "action";
const LABEL_ATTRIBUTE_NAME: &str = "label";
const SUBMENU_LINK_NAME: &str = "submenu";

struct HistoryWindowTestRepo {
    _temp_dir: TempDir,
    repository_manager: Rc<RepositoryManager>,
    root: git2::Oid,
    middle: git2::Oid,
    tip: git2::Oid,
}

impl HistoryWindowTestRepo {
    fn new() -> Self {
        let temp_dir = TempDir::with_prefix("history-window").unwrap();
        let repo = Repository::init(temp_dir.path()).unwrap();
        let root = commit(&repo, "root", &[]);
        let root_commit = repo.find_commit(root).unwrap();
        let middle = commit(&repo, "middle", &[&root_commit]);
        let middle_commit = repo.find_commit(middle).unwrap();
        let tip = commit(&repo, "tip", &[&middle_commit]);
        repo.branch("feature_test", &middle_commit, false).unwrap();
        repo.remote("origin", "https://example.invalid/repository.git")
            .unwrap();
        repo.reference(
            "refs/remotes/origin/master",
            tip,
            false,
            "test remote-tracking branch",
        )
        .unwrap();
        repo.reference(
            "refs/remotes/origin/group_feature",
            tip,
            false,
            "test remote-tracking branch",
        )
        .unwrap();
        repo.set_head("refs/heads/master").unwrap();

        let repository_manager = RepositoryManager::new();
        repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());
        Self {
            _temp_dir: temp_dir,
            repository_manager,
            root,
            middle,
            tip,
        }
    }
}

fn commit(repo: &Repository, message: &str, parents: &[&Commit<'_>]) -> git2::Oid {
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

fn row_for_commit(history_window: &HistoryWindow, commit_id: git2::Oid) -> HistoryRow {
    while gtk::glib::MainContext::default().iteration(false) {}

    let mut pending = vec![history_window
        .history_list_view
        .clone()
        .upcast::<gtk::Widget>()];
    while let Some(widget) = pending.pop() {
        if let Ok(row) = widget.clone().downcast::<HistoryRow>() {
            if row.commit_id() == Some(commit_id) {
                return row;
            }
        }

        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            pending.push(current);
        }
    }
    panic!("history row not found: {commit_id}");
}

fn wait_for_task(history_window: &HistoryWindow) {
    let context = gtk::glib::MainContext::default();
    while history_window.task_runner.is_running() {
        context.iteration(true);
    }
    while context.iteration(false) {}
}

fn graph_contains(history_window: &HistoryWindow, commit_id: git2::Oid) -> bool {
    let graph = history_window.graph.borrow().clone();
    (0..graph.len()).any(|index| graph.commit(index).unwrap().oid == commit_id)
}

fn open_context_menu(
    history_window: &HistoryWindow,
    row: &HistoryRow,
) -> (gtk::Widget, gtk::PopoverMenu) {
    let controllers = row.observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .filter_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
        .find(|gesture| gesture.button() == gdk::BUTTON_SECONDARY)
        .unwrap();

    gesture.emit_by_name::<()>("pressed", &[&1_i32, &0_f64, &0_f64]);
    while gtk::glib::MainContext::default().iteration(false) {}

    let popover = history_window.branch_context_menu.popover().clone();
    (popover.parent().unwrap(), popover)
}

fn menu_label(popover: &gtk::PopoverMenu, label: &str) -> gtk::Label {
    let mut pending = vec![popover.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = pending.pop() {
        if let Ok(menu_label) = widget.clone().downcast::<gtk::Label>() {
            if menu_label.text() == label {
                return menu_label;
            }
        }

        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            pending.push(current);
        }
    }
    panic!("menu label not found: {label}");
}

fn model_button(popover: &gtk::PopoverMenu, label: &str) -> gtk::Widget {
    let mut pending = vec![popover.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = pending.pop() {
        // The title of a submenu is a button back to the main menu, by the
        // same label as the item that opens the submenu
        if widget.type_().name() == "GtkModelButton"
            && widget.property::<Option<String>>("text").as_deref() == Some(label)
            && widget.property::<Option<String>>("menu-name").as_deref() != Some("main")
        {
            return widget;
        }

        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            pending.push(current);
        }
    }
    panic!("menu button not found: {label}");
}

fn root_menu(popover: &gtk::PopoverMenu) -> gio::MenuModel {
    popover.menu_model().unwrap()
}

fn submenu(menu: &gio::MenuModel) -> gio::MenuModel {
    menu.item_link(0, SUBMENU_LINK_NAME).unwrap()
}

fn action_for_label(menu: &gio::MenuModel, label: &str) -> String {
    let submenu = submenu(menu);
    let model_label = label.replace('_', "__");
    let index = (0..submenu.n_items())
        .find(|index| {
            submenu
                .item_attribute_value(*index, LABEL_ATTRIBUTE_NAME, None)
                .and_then(|value| value.get::<String>())
                .as_deref()
                == Some(model_label.as_str())
        })
        .unwrap();
    submenu
        .item_attribute_value(index, ACTION_ATTRIBUTE_NAME, None)
        .and_then(|value| value.get::<String>())
        .unwrap()
}

fn open_history_window(app: &gtk::Application, test_repo: &HistoryWindowTestRepo) -> Rc<HistoryWindow> {
    let history_window = HistoryWindow::new(
        app,
        Weak::<WindowManager>::new(),
        Rc::clone(&test_repo.repository_manager),
    );
    history_window.refresh();
    history_window.window.present();
    while gtk::glib::MainContext::default().iteration(false) {}
    history_window
}

/// The labels of the visible tree rows, indented by two spaces per level.
fn branch_tree_labels(history_window: &HistoryWindow) -> Vec<String> {
    let model = &history_window.branch_tree_model;
    (0..model.n_items())
        .filter_map(|position| model.row(position))
        .map(|row| {
            let node = branch_tree_node(&row).unwrap();
            format!("{}{}", "  ".repeat(row.depth() as usize), node.label)
        })
        .collect()
}

fn branch_tree_position(history_window: &HistoryWindow, label: &str) -> u32 {
    let labels = branch_tree_labels(history_window);
    labels
        .iter()
        .position(|row| row.trim_start() == label)
        .unwrap_or_else(|| panic!("branch tree row not found: {label} in {labels:?}")) as u32
}

fn select_branch_tree_row(history_window: &HistoryWindow, label: &str) {
    let position = branch_tree_position(history_window, label);
    history_window.branch_tree_selection.set_selected(position);
}

fn selected_branch_tree_label(history_window: &HistoryWindow) -> String {
    let row = history_window
        .branch_tree_selection
        .selected_item()
        .and_downcast::<gtk::TreeListRow>()
        .unwrap();
    branch_tree_node(&row).unwrap().label.clone()
}

// GTK may only be used from the thread that initialized it, so the scenarios
// that open a window run one after another in this single test.
#[test]
fn history_window_scenarios() {
    // The settings are saved under the user's config directory
    let config_dir = TempDir::with_prefix("history-window-config").unwrap();
    std::env::set_var("XDG_CONFIG_HOME", config_dir.path());
    gtk::init().unwrap();
    let app = gtk::Application::builder()
        .application_id("org.sunnyone.MetalGit.HistoryWindowTest")
        .build();
    app.register(None::<&gio::Cancellable>).unwrap();

    should_switch_from_the_right_clicked_history_row_and_refresh_the_window(&app);
    branch_tree_should_list_the_references_in_folders(&app);
    branch_tree_selection_should_choose_what_the_history_shows(&app);
    branch_tree_should_show_nothing_when_the_reference_is_gone(&app);
    branch_tree_double_click_should_check_out_a_remote_branch(&app);
    sidebar_should_be_hidden_and_shown_by_the_toggle_action(&app);
    branch_tree_filter_should_keep_the_history_and_the_collapsed_folders(&app);
    branch_filter_should_be_reached_from_the_keyboard(&app);
    choosing_a_commit_should_set_the_history_state(&app);
    commit_diff_panel_should_list_the_files_of_the_diff_shown(&app);
    commit_diff_panel_should_be_kept_by_the_widget_tree(&app);
    commit_diff_panel_should_take_the_diff_only_while_it_is_shown(&app);
    file_tree_panel_should_show_the_files_of_the_chosen_commit(&app);
    file_tree_panel_should_read_the_files_only_while_it_is_shown(&app);
    file_tree_panel_should_show_the_content_of_the_chosen_file(&app);
    file_tree_panel_should_color_the_content_by_its_language(&app);
    history_window_should_have_a_files_tab(&app);
    diff_viewer_should_show_only_the_diff_asked_for_last(&app);
    dropping_the_diff_viewer_should_stop_the_diff_on_its_way(&app);
    diff_viewer_should_look_loading_only_meanwhile(&app);
    diff_viewer_should_color_the_files_drawn_plain_as_if_drawn_colored(&app);
}

fn should_switch_from_the_right_clicked_history_row_and_refresh_the_window(app: &gtk::Application) {
    app_settings::save_history_scope(&app_settings::history_scope_path(), &HistoryScope::AllBranches).unwrap();
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);
    let initial_title = history_window.window.title();

    let root_row = row_for_commit(&history_window, test_repo.root);
    let (_root_content, root_popover) = open_context_menu(&history_window, &root_row);
    let empty_menu = root_menu(&root_popover);
    assert_eq!(
        Some("Switch branch".to_owned()),
        empty_menu
            .item_attribute_value(0, LABEL_ATTRIBUTE_NAME, None)
            .and_then(|value| value.get::<String>())
    );
    assert!(root_popover.is_visible());
    assert_eq!(0, submenu(&empty_menu).n_items());
    assert!(!model_button(&root_popover, "Switch branch").is_sensitive());
    // The items stay the same: Cherry-pick follows the commit on its own
    assert!(model_button(&root_popover, "Cherry-pick").is_sensitive());

    let tip_row = row_for_commit(&history_window, test_repo.tip);
    let (tip_content, tip_popover) = open_context_menu(&history_window, &tip_row);
    let tip_menu = root_menu(&tip_popover);
    menu_label(&tip_popover, "origin/group_feature");
    // HEAD is on the tip, so there is nothing to cherry-pick
    assert!(!model_button(&tip_popover, "Cherry-pick").is_sensitive());
    let collision_action = action_for_label(&tip_menu, "origin/master");
    tip_content
        .activate_action(&collision_action, None)
        .unwrap();
    wait_for_task(&history_window);
    assert_eq!(initial_title, history_window.window.title());
    assert!(tip_row.parent().is_some());

    history_window.on_status(LongRunningStatus::Started {
        message: "Testing...".to_owned(),
        cancellable: false,
    });
    assert!(!history_window.commit_button.button().is_sensitive());
    history_window.on_status(LongRunningStatus::Cancelled {
        message: "Cancelled".to_owned(),
    });
    assert!(history_window.commit_button.button().is_sensitive());

    let previous_row = row_for_commit(&history_window, test_repo.middle);

    // Another task is running, so the menu must not offer a switch.
    assert!(history_window.task_runner.start(
        |token| {
            while !token.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Ok::<(), ()>(())
        },
        |_| {},
    ));
    let (_content, busy_popover) = open_context_menu(&history_window, &previous_row);
    assert!(!model_button(&busy_popover, "Switch branch").is_sensitive());
    assert!(!model_button(&busy_popover, "Cherry-pick").is_sensitive());
    busy_popover.popdown();
    history_window.task_runner.cancel();
    wait_for_task(&history_window);

    let (_content, popover) = open_context_menu(&history_window, &previous_row);
    // A real click: the popover closes before GTK activates the action.
    model_button(&popover, "feature_test").emit_by_name::<()>("clicked", &[]);
    wait_for_task(&history_window);

    assert_eq!(
        Some("[feature_test]".to_owned()),
        history_window
            .window
            .title()
            .map(|title| title.split_once(' ').unwrap().0.to_owned())
    );
    // All branches stay visible, so the previous branch can be reached again.
    assert_eq!(HistoryScope::AllBranches, *history_window.history_scope.borrow());
    assert_eq!("All Branches", selected_branch_tree_label(&history_window));
    assert!(graph_contains(&history_window, test_repo.tip));

    select_branch_tree_row(&history_window, "Current Branch");
    assert!(!graph_contains(&history_window, test_repo.tip));
    assert_eq!(
        HistoryScope::CurrentBranch,
        app_settings::load_history_scope(&app_settings::history_scope_path())
    );

    let current_row = row_for_commit(&history_window, test_repo.middle);
    let (content, popover) = open_context_menu(&history_window, &current_row);
    let menu = root_menu(&popover);
    let current_action = action_for_label(&menu, "feature_test");
    content.activate_action(&current_action, None).unwrap();
    wait_for_task(&history_window);
    assert_eq!(
        "feature_test",
        test_repo
            .repository_manager
            .open()
            .unwrap()
            .head()
            .unwrap()
            .shorthand()
            .unwrap()
    );
    assert!(!menu_label(&popover, "feature_test").is_sensitive());
}

#[test]
fn should_mark_only_the_current_branch_label() {
    let ref_names = vec!["master".to_owned(), "origin/master".to_owned()];

    let markup = create_subject_markup(&ref_names, Some("master"), "subject <1>");

    assert_eq!(
        "<span foreground=\"#ffffff\" background=\"#a00000\"><b>[master]</b></span>\
         <span foreground=\"#a00000\"><b>[origin/master]</b></span> subject &lt;1&gt;",
        markup
    );
}

fn branch_tree_should_list_the_references_in_folders(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    {
        let repo = test_repo.repository_manager.open().unwrap();
        let middle = repo.find_commit(test_repo.middle).unwrap();
        repo.branch("user/me/fix", &middle, false).unwrap();
        repo.reference_symbolic("refs/remotes/origin/HEAD", "refs/remotes/origin/master", false, "test")
            .unwrap();
    }
    let history_window = open_history_window(app, &test_repo);

    assert_eq!(
        vec![
            "All Branches",
            "Current Branch",
            "Local",
            "  feature_test",
            "  master",
            "  user/me/",
            "    fix",
            "Remote",
            "  origin/",
            "    group_feature",
            "    master",
        ],
        branch_tree_labels(&history_window)
    );
}

fn branch_tree_selection_should_choose_what_the_history_shows(app: &gtk::Application) {
    app_settings::save_history_scope(&app_settings::history_scope_path(), &HistoryScope::AllBranches).unwrap();
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);

    select_branch_tree_row(&history_window, "feature_test");
    assert!(!graph_contains(&history_window, test_repo.tip));
    assert_eq!(test_repo.middle, history_window.graph.borrow().commit(0).unwrap().oid);
    // Only all branches and the current branch are kept for the next launch
    assert_eq!(
        HistoryScope::AllBranches,
        app_settings::load_history_scope(&app_settings::history_scope_path())
    );

    // A refresh keeps the selected row and what it shows
    history_window.refresh();
    assert_eq!("feature_test", selected_branch_tree_label(&history_window));
    assert!(!graph_contains(&history_window, test_repo.tip));

    select_branch_tree_row(&history_window, "origin/");
    assert!(graph_contains(&history_window, test_repo.tip));

    history_window.show_all_branches();
    assert_eq!("All Branches", selected_branch_tree_label(&history_window));
    assert_eq!(HistoryScope::AllBranches, *history_window.history_scope.borrow());
}

fn branch_tree_should_show_nothing_when_the_reference_is_gone(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);
    select_branch_tree_row(&history_window, "feature_test");

    test_repo
        .repository_manager
        .open()
        .unwrap()
        .find_branch("feature_test", git2::BranchType::Local)
        .unwrap()
        .delete()
        .unwrap();
    history_window.refresh();

    assert_eq!(
        HistoryScope::Ref("refs/heads/feature_test".to_owned()),
        *history_window.history_scope.borrow()
    );
    assert!(history_window.branch_tree_selection.selected_item().is_none());
    assert_eq!(0, history_window.graph.borrow().len());
}

fn branch_tree_double_click_should_check_out_a_remote_branch(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);

    let position = branch_tree_position(&history_window, "group_feature");
    history_window
        .branch_tree_view
        .emit_by_name::<()>("activate", &[&position]);
    wait_for_task(&history_window);

    let repo = test_repo.repository_manager.open().unwrap();
    assert_eq!("group_feature", repo.head().unwrap().shorthand().unwrap());
    // The local branch made for it shows up in the refreshed tree
    assert!(branch_tree_labels(&history_window).contains(&"  group_feature".to_owned()));
}

fn sidebar_should_be_hidden_and_shown_by_the_toggle_action(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);
    let path = app_settings::sidebar_visible_path();
    assert!(history_window.sidebar.is_visible());

    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
    assert!(!history_window.sidebar.is_visible());
    assert!(!app_settings::load_sidebar_visible(&path));

    // The history keeps what the hidden tree chose
    history_window.branch_tree_selection.set_selected(branch_tree_position(&history_window, "feature_test"));
    assert!(!graph_contains(&history_window, test_repo.tip));

    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
    assert!(history_window.sidebar.is_visible());
    assert!(app_settings::load_sidebar_visible(&path));
    let accels = app.accels_for_action("win.toggle-sidebar");
    assert_eq!(vec!["F9"], accels.iter().map(|accel| accel.as_str()).collect::<Vec<_>>());

    // The next window starts hidden when it was hidden last
    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
    let next_window = open_history_window(app, &test_repo);
    assert!(!next_window.sidebar.is_visible());
    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
}

fn branch_tree_filter_should_keep_the_history_and_the_collapsed_folders(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);
    select_branch_tree_row(&history_window, "feature_test");
    let history_length = history_window.graph.borrow().len();
    let origin = branch_tree_position(&history_window, "origin/");
    history_window.branch_tree_model.row(origin).unwrap().set_expanded(false);

    history_window.branch_filter_entry.set_text("GROUP");

    // Only the matching rows show, with their folders open
    assert_eq!(vec!["Remote", "  origin/", "    group_feature"], branch_tree_labels(&history_window));
    // The history stays on the branch whose row is filtered out
    assert_eq!(
        HistoryScope::Ref("refs/heads/feature_test".to_owned()),
        *history_window.history_scope.borrow()
    );
    assert!(history_window.branch_tree_selection.selected_item().is_none());
    assert_eq!(history_length, history_window.graph.borrow().len());

    // A refresh filters the references read again
    history_window.refresh();
    assert_eq!(vec!["Remote", "  origin/", "    group_feature"], branch_tree_labels(&history_window));

    history_window.branch_filter_entry.set_text("nothing-like-this");
    assert!(branch_tree_labels(&history_window).is_empty());
    assert!(history_window.branch_tree_empty_label.is_visible());
    assert!(!history_window.branch_tree_scrolled.is_visible());

    history_window.branch_filter_entry.set_text("");

    // The folder collapsed before the filter is collapsed again
    let labels = branch_tree_labels(&history_window);
    assert!(labels.contains(&"  origin/".to_owned()));
    assert!(!labels.contains(&"    group_feature".to_owned()));
    assert!(!history_window.branch_tree_empty_label.is_visible());
    assert_eq!("feature_test", selected_branch_tree_label(&history_window));
}

fn focus_is_in(history_window: &HistoryWindow, widget: &impl IsA<gtk::Widget>) -> bool {
    GtkWindowExt::focus(&history_window.window).is_some_and(|focus| focus.is_ancestor(widget) || &focus == widget.upcast_ref())
}

fn branch_filter_should_be_reached_from_the_keyboard(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);
    let entry = history_window.branch_filter_entry.clone();
    assert!(history_window.sidebar.is_visible());
    history_window.history_list_view.grab_focus();

    // Showing the sidebar with F9 focuses the filter, and hiding it gives the
    // focus back to the history
    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
    assert!(focus_is_in(&history_window, &history_window.history_list_view));
    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
    assert!(focus_is_in(&history_window, &entry));
    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
    assert!(focus_is_in(&history_window, &history_window.history_list_view));

    // Ctrl+B shows the sidebar too, and selects the text to replace it
    entry.set_text("group");
    WidgetExt::activate_action(&history_window.window, "win.find-branch", None).unwrap();
    assert!(history_window.sidebar.is_visible());
    assert!(focus_is_in(&history_window, &entry));
    assert_eq!(Some((0, 5)), entry.selection_bounds());
    let accels = app.accels_for_action("win.find-branch");
    assert_eq!(vec!["<Control>b"], accels.iter().map(|accel| accel.as_str()).collect::<Vec<_>>());

    // Enter shows the history of the first branch left
    entry.emit_activate();
    assert_eq!(
        HistoryScope::Ref("refs/remotes/origin/group_feature".to_owned()),
        *history_window.history_scope.borrow()
    );
    assert_eq!("group_feature", selected_branch_tree_label(&history_window));

    entry.set_text("");
    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
    WidgetExt::activate_action(&history_window.window, "win.toggle-sidebar", None).unwrap();
}

fn select_commit(history_window: &HistoryWindow, commit_id: git2::Oid) {
    let graph = history_window.graph.borrow().clone();
    let index = (0..graph.len())
        .find(|&index| graph.commit(index).unwrap().oid == commit_id)
        .unwrap();
    history_window.history_selection.set_selected(index as u32);
    while gtk::glib::MainContext::default().iteration(false) {}
}

fn choosing_a_commit_should_set_the_history_state(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);
    // The window chooses the first row of the history when it opens
    assert_eq!(Some(test_repo.tip), history_window.history_state.selected_commit());

    select_commit(&history_window, test_repo.middle);
    assert_eq!(Some(test_repo.middle), history_window.history_state.selected_commit());

    history_window.window.close();
}

/// Runs the main loop until the diff asked for last has come and is shown.
fn wait_for_diff(viewer: &crate::diff_view::DiffViewer) {
    let context = gtk::glib::MainContext::default();
    while viewer.is_loading() {
        context.iteration(true);
    }
    while context.iteration(false) {}
}

fn commit_files(repo: &Repository, files: &[(&str, &str)]) -> git2::Oid {
    let mut builder = repo.treebuilder(None).unwrap();
    for (name, content) in files {
        let blob = repo.blob(content.as_bytes()).unwrap();
        builder.insert(name, blob, 0o100644).unwrap();
    }
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = Signature::now("test", "test@example.com").unwrap();
    let parent = repo.head().ok().and_then(|head| head.peel_to_commit().ok());
    let parents: Vec<&Commit<'_>> = parent.iter().collect();
    repo.commit(Some("HEAD"), &signature, &signature, "commit", &tree, &parents)
        .unwrap()
}

fn commit_diff_panel_should_list_the_files_of_the_diff_shown(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("commit-diff-panel").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    commit_files(&repo, &[("a.rs", "fn a() {}\n"), ("b.rs", "fn b() {}\n")]);
    let changed = commit_files(&repo, &[("a.rs", "fn a2() {}\n"), ("c.rs", "fn c() {}\n")]);
    let spaced = commit_files(&repo, &[("a.rs", "fn  a2() {}\n"), ("c.rs", "fn c() {}\n")]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let history_state = HistoryState::new();
    let panel = CommitDiffPanel::new(repository_manager, history_state.clone());
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&panel));
    window.present();
    while gtk::glib::MainContext::default().iteration(false) {}
    assert!(panel.listed_paths().is_empty());

    // A deleted file is listed by its path, as on its head line in the diff
    history_state.select_commit(Some(changed));
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["a.rs", "b.rs", "c.rs"], panel.listed_paths());

    // The list follows the diff when it is taken again for other settings
    history_state.select_commit(Some(spaced));
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["a.rs"], panel.listed_paths());
    panel.test_diff_viewer().set_hide_whitespace(true);
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["a.rs"], panel.listed_paths());
    panel.test_diff_viewer().set_hide_whitespace(false);
    wait_for_diff(panel.test_diff_viewer());

    window.close();
}

fn commit_diff_panel_should_be_kept_by_the_widget_tree(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("commit-diff-panel-owner").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    commit_files(&repo, &[("a.rs", "fn a() {}\n")]);
    let changed = commit_files(&repo, &[("a.rs", "fn b() {}\n")]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let history_state = HistoryState::new();
    let window = gtk::Window::builder().application(app).build();
    let weak = {
        let panel = CommitDiffPanel::new(repository_manager, history_state.clone());
        window.set_child(Some(&panel));
        panel.downgrade()
    };
    window.present();
    while gtk::glib::MainContext::default().iteration(false) {}

    // Nothing but the window holds the panel, which still follows the history
    history_state.select_commit(Some(changed));
    wait_for_diff(weak.upgrade().unwrap().test_diff_viewer());
    assert_eq!(vec!["a.rs"], weak.upgrade().unwrap().listed_paths());

    window.close();
}

fn commit_diff_panel_should_take_the_diff_only_while_it_is_shown(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("commit-diff-panel-lazy").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    let root = commit_files(&repo, &[("a.rs", "fn a() {}\n")]);
    let first = commit_files(&repo, &[("a.rs", "fn b() {}\n")]);
    let second = commit_files(&repo, &[("a.rs", "fn b() {}\n"), ("b.rs", "fn c() {}\n")]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let history_state = HistoryState::new();
    let panel = CommitDiffPanel::new(repository_manager, history_state.clone());
    // As in the history window: the "Commit" tab first, then the "Diff" tab
    let notebook = gtk::Notebook::new();
    notebook.append_page(&gtk::Label::new(Some("commit")), None::<&gtk::Widget>);
    notebook.append_page(&panel, None::<&gtk::Widget>);
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&notebook));
    window.present();
    let pump = || while gtk::glib::MainContext::default().iteration(false) {};
    pump();

    // On the "Commit" tab, choosing a commit takes no diff
    history_state.select_commit(Some(first));
    assert_eq!(None, panel.requested_commit());
    assert!(panel.listed_paths().is_empty());

    // Showing the "Diff" tab takes the diff of the commit chosen by then
    notebook.set_current_page(Some(1));
    pump();
    assert_eq!(Some(first), panel.requested_commit());
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["a.rs"], panel.listed_paths());

    // While it is shown, choosing another commit shows it at once
    history_state.select_commit(Some(second));
    assert_eq!(Some(second), panel.requested_commit());
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["b.rs"], panel.listed_paths());

    // Hidden again, the diff stays as it is until the tab is shown again
    notebook.set_current_page(Some(0));
    pump();
    history_state.select_commit(Some(first));
    assert_eq!(Some(second), panel.requested_commit());
    notebook.set_current_page(Some(1));
    pump();
    assert_eq!(Some(first), panel.requested_commit());

    // Hidden before the diff comes: it is left to come, and replaced once the
    // tab is shown again if another commit was chosen meanwhile
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["a.rs"], panel.listed_paths());
    history_state.select_commit(Some(second));
    assert!(panel.test_diff_viewer().is_loading());
    notebook.set_current_page(Some(0));
    history_state.select_commit(Some(first));
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["b.rs"], panel.listed_paths());
    notebook.set_current_page(Some(1));
    pump();
    assert_eq!(Some(first), panel.requested_commit());
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(vec!["a.rs"], panel.listed_paths());

    // Chosen back while hidden, the same commit is not taken again
    history_state.select_commit(Some(second));
    notebook.set_current_page(Some(0));
    history_state.select_commit(Some(first));
    history_state.select_commit(Some(second));
    pump();
    notebook.set_current_page(Some(1));
    pump();
    wait_for_diff(panel.test_diff_viewer());
    assert_eq!(Some(second), panel.requested_commit());
    assert_eq!(vec!["b.rs"], panel.listed_paths());

    // "Hide whitespace" saved by another window while the panel was hidden is
    // followed once it is shown again, and the diff shown is taken again
    wait_for_diff(panel.test_diff_viewer());
    notebook.set_current_page(Some(0));
    pump();
    app_settings::save_hide_whitespace(&app_settings::whitespace_path(), true).unwrap();
    // The panel is mapped, and takes the diff again, as the tab is switched.
    // Asked before the main loop runs, as the small diff may come during it
    notebook.set_current_page(Some(1));
    assert!(panel.test_diff_viewer().hides_whitespace());
    assert!(panel.test_diff_viewer().is_loading());
    wait_for_diff(panel.test_diff_viewer());
    panel.test_diff_viewer().set_hide_whitespace(false);
    wait_for_diff(panel.test_diff_viewer());

    // A commit with no parent has no diff, which the panel says in place of one
    wait_for_diff(panel.test_diff_viewer());
    history_state.select_commit(Some(root));
    wait_for_diff(panel.test_diff_viewer());
    assert!(panel.listed_paths().is_empty());
    let summary = panel.test_diff_viewer().summary();
    assert!(summary.starts_with("No diff to show"), "{}", summary);

    window.close();
}

/// Commits the files at `paths`, which may be in folders, as the whole tree.
fn commit_paths(repo: &Repository, paths: &[&str]) -> git2::Oid {
    let empty = repo.find_tree(repo.treebuilder(None).unwrap().write().unwrap()).unwrap();
    let mut update = git2::build::TreeUpdateBuilder::new();
    for path in paths {
        let blob = repo.blob(path.as_bytes()).unwrap();
        update.upsert(*path, blob, git2::FileMode::Blob);
    }
    let tree = repo.find_tree(update.create_updated(repo, &empty).unwrap()).unwrap();
    let signature = Signature::now("test", "test@example.com").unwrap();
    let parent = repo.head().ok().and_then(|head| head.peel_to_commit().ok());
    let parents: Vec<&Commit<'_>> = parent.iter().collect();
    repo.commit(Some("HEAD"), &signature, &signature, "commit", &tree, &parents)
        .unwrap()
}

fn file_tree_panel_should_show_the_files_of_the_chosen_commit(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("commit-file-tree").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    let first = commit_paths(&repo, &["README", "src/main.rs", "src/ui/view.rs"]);
    let second = commit_paths(&repo, &["README", "docs/guide.md", "src/main.rs", "src/ui/list.rs", "src/ui/view.rs"]);
    let third = commit_paths(&repo, &["README", "lib/main.rs"]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let history_state = HistoryState::new();
    let panel = CommitFileTreePanel::new(repository_manager, history_state.clone());
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&panel));
    window.present();
    let pump = || while gtk::glib::MainContext::default().iteration(false) {};
    pump();
    assert!(panel.row_labels().is_empty());

    // The top of the tree, the folders first, each closed
    history_state.select_commit(Some(first));
    assert_eq!(vec!["src/", "README"], panel.row_labels());

    // A folder opened shows its entries below it
    panel.set_folder_expanded("src", true);
    panel.set_folder_expanded("src/ui", true);
    assert_eq!(vec!["src/", "  ui/", "    view.rs", "  main.rs", "README"], panel.row_labels());

    // Another commit keeps the folders open and the row selected
    panel.select_path("src/main.rs");
    history_state.select_commit(Some(second));
    assert_eq!(
        vec!["docs/", "src/", "  ui/", "    list.rs", "    view.rs", "  main.rs", "README"],
        panel.row_labels()
    );
    assert_eq!(Some("src/main.rs".to_string()), panel.selected_path());

    // ...as far as they are still in it
    history_state.select_commit(Some(third));
    assert_eq!(vec!["lib/", "README"], panel.row_labels());
    assert_eq!(None, panel.selected_path());

    // A history with no commit shows no files
    history_state.select_commit(None);
    assert!(panel.row_labels().is_empty());

    window.close();
}

fn file_tree_panel_should_read_the_files_only_while_it_is_shown(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("commit-file-tree-lazy").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    let first = commit_paths(&repo, &["a.rs"]);
    let second = commit_paths(&repo, &["a.rs", "b.rs"]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let history_state = HistoryState::new();
    let panel = CommitFileTreePanel::new(repository_manager, history_state.clone());
    let notebook = gtk::Notebook::new();
    notebook.append_page(&gtk::Label::new(Some("commit")), None::<&gtk::Widget>);
    notebook.append_page(&panel, None::<&gtk::Widget>);
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&notebook));
    window.present();
    let pump = || while gtk::glib::MainContext::default().iteration(false) {};
    pump();

    // On another tab, choosing a commit reads nothing
    history_state.select_commit(Some(first));
    assert_eq!(None, panel.shown_commit());
    assert!(panel.row_labels().is_empty());

    // Showing the tab reads the files of the commit chosen by then
    history_state.select_commit(Some(second));
    notebook.set_current_page(Some(1));
    pump();
    assert_eq!(Some(second), panel.shown_commit());
    assert_eq!(vec!["a.rs", "b.rs"], panel.row_labels());

    // While it is shown, choosing another commit shows it at once
    history_state.select_commit(Some(first));
    assert_eq!(vec!["a.rs"], panel.row_labels());

    window.close();
}

fn file_tree_panel_should_show_the_content_of_the_chosen_file(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("commit-file-tree-content").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    let first = commit_paths(&repo, &["README", "src/main.rs"]);
    let second = commit_files(&repo, &[("README", "changed\n"), ("b.rs", "fn b() {}\n")]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let history_state = HistoryState::new();
    let panel = CommitFileTreePanel::new(repository_manager, history_state.clone());
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&panel));
    window.present();
    while gtk::glib::MainContext::default().iteration(false) {}
    history_state.select_commit(Some(first));
    assert_eq!("", panel.content_text());

    // A file chosen in the tree is shown beside it
    panel.set_folder_expanded("src", true);
    panel.select_path("src/main.rs");
    assert_eq!("src/main.rs", panel.content_text());
    panel.select_path("README");
    assert_eq!("README", panel.content_text());

    // A folder has no content
    panel.select_path("src");
    assert_eq!("", panel.content_text());

    // The file stays chosen in another commit, which shows its content there
    panel.select_path("README");
    history_state.select_commit(Some(second));
    assert_eq!(Some("README".to_string()), panel.selected_path());
    assert_eq!("changed\n", panel.content_text());

    // A file that is not in the other commit leaves nothing shown
    history_state.select_commit(Some(first));
    panel.set_folder_expanded("src", true);
    panel.select_path("src/main.rs");
    history_state.select_commit(Some(second));
    assert_eq!(None, panel.selected_path());
    assert_eq!("", panel.content_text());

    window.close();
}

/// Runs the main loop until the tokens of the file shown are found and colored.
fn wait_for_highlight(panel: &CommitFileTreePanel) {
    let context = gtk::glib::MainContext::default();
    while panel.is_highlighting() {
        context.iteration(true);
    }
    while context.iteration(false) {}
}

fn file_tree_panel_should_color_the_content_by_its_language(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("commit-file-tree-highlight").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    let commit = commit_files(
        &repo,
        &[
            ("main.rs", "// entry\nfn main() {}\n"),
            ("notes.txt", "fn is not code here\n"),
            ("link", "main.rs"),
        ],
    );
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let history_state = HistoryState::new();
    let panel = CommitFileTreePanel::new(repository_manager, history_state.clone());
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&panel));
    window.present();
    while gtk::glib::MainContext::default().iteration(false) {}
    history_state.select_commit(Some(commit));

    // The text is shown at once, and colored once its tokens are found
    panel.select_path("main.rs");
    assert_eq!("// entry\nfn main() {}\n", panel.content_text());
    wait_for_highlight(&panel);
    let tokens = panel.content_tokens();
    assert!(tokens.contains(&("// entry".to_string(), "token-comment".to_string())), "{:?}", tokens);
    assert!(tokens.contains(&("fn".to_string(), "token-keyword".to_string())), "{:?}", tokens);

    // A file of no known language stays plain
    panel.select_path("notes.txt");
    wait_for_highlight(&panel);
    assert!(panel.content_tokens().is_empty());

    // The tokens of a file are not used once another file is shown
    panel.select_path("main.rs");
    assert!(panel.is_highlighting());
    panel.select_path("notes.txt");
    // Long enough for the thread of main.rs to end, had it not been stopped
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        while gtk::glib::MainContext::default().iteration(false) {}
    }
    assert_eq!("fn is not code here\n", panel.content_text());
    assert!(panel.content_tokens().is_empty());

    window.close();
}

fn history_window_should_have_a_files_tab(app: &gtk::Application) {
    let test_repo = HistoryWindowTestRepo::new();
    let history_window = open_history_window(app, &test_repo);
    let notebook = history_window
        .commit_textview
        .ancestor(gtk::Notebook::static_type())
        .and_downcast::<gtk::Notebook>()
        .unwrap();
    let tabs = (0..notebook.n_pages())
        .map(|page| {
            notebook
                .tab_label_text(&notebook.nth_page(Some(page)).unwrap())
                .unwrap()
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(vec!["Commit", "Diff", "Files"], tabs);

    // The tab shows the files of the commit chosen, the tip when it opens
    notebook.set_current_page(Some(2));
    while gtk::glib::MainContext::default().iteration(false) {}
    let panel = notebook.nth_page(Some(2)).and_downcast::<CommitFileTreePanel>().unwrap();
    assert_eq!(Some(test_repo.tip), panel.shown_commit());

    history_window.window.close();
}

fn diff_viewer_should_show_only_the_diff_asked_for_last(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("diff-viewer").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    commit_files(&repo, &[("a.rs", "fn a() {}\n")]);
    let one_file = commit_files(&repo, &[("a.rs", "fn b() {}\n")]);
    let two_files = commit_files(&repo, &[("a.rs", "fn c() {}\n"), ("b.rs", "fn d() {}\n")]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let viewer = crate::diff_view::DiffViewer::new(repository_manager.differ());
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&viewer.widget()));
    window.present();
    let shown = Rc::new(RefCell::new(Vec::new()));
    {
        let shown = shown.clone();
        viewer.connect_shown(move |files| shown.borrow_mut().push(files.len()));
    }

    viewer.show(&crate::diff::DiffTarget::Commit(one_file));
    viewer.show(&crate::diff::DiffTarget::Commit(two_files));
    // Nothing is shown before the diff comes
    assert!(viewer.is_loading());
    assert!(shown.borrow().is_empty());

    wait_for_diff(&viewer);

    // The first diff, asked for before the second came, is dropped
    assert_eq!(vec![2], *shown.borrow());
    assert!(viewer.summary().starts_with("2 files"), "{}", viewer.summary());

    window.close();
}

fn dropping_the_diff_viewer_should_stop_the_diff_on_its_way(_app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("diff-viewer-drop").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    commit_files(&repo, &[("a.rs", "fn a() {}\n")]);
    let changed = commit_files(&repo, &[("a.rs", "fn b() {}\n")]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let viewer = crate::diff_view::DiffViewer::new(repository_manager.differ());
    viewer.show(&crate::diff::DiffTarget::Commit(changed));
    assert!(viewer.is_loading());
    let weak = Rc::downgrade(&viewer);

    // The task waiting for the diff keeps the viewer only weakly, so that
    // dropping it drops its `PendingDiff`, which stops the diff
    drop(viewer);
    assert!(weak.upgrade().is_none());
    // The task, woken, ends without touching the viewer
    while gtk::glib::MainContext::default().iteration(false) {}
}

fn diff_viewer_should_look_loading_only_meanwhile(_app: &gtk::Application) {
    use futures::{future, FutureExt};
    let viewer = crate::diff_view::DiffViewer::new(RepositoryManager::new().differ());

    let dimmed = viewer.test_with_loading(async { viewer.is_dimmed() }).now_or_never();
    assert_eq!(Some(true), dimmed);
    assert!(!viewer.is_dimmed());

    // Dropped halfway, as when another diff is asked for
    let mut waiting = Box::pin(viewer.test_with_loading(future::pending::<()>()));
    assert!(waiting.as_mut().now_or_never().is_none());
    assert!(viewer.is_dimmed());
    drop(waiting);
    assert!(!viewer.is_dimmed());
}

fn diff_viewer_should_color_the_files_drawn_plain_as_if_drawn_colored(app: &gtk::Application) {
    let temp_dir = TempDir::with_prefix("diff-viewer-color").unwrap();
    let repo = Repository::init(temp_dir.path()).unwrap();
    let old: String = (0..40)
        .map(|i| format!("/* note\n {} */ fn f{}() {{ let s = \"日本{}\"; }}\n", i, i, i))
        .collect();
    let new = old
        .replace("fn f5()", "fn g5()")
        .replace("\"日本30\"", "\"変更30\"");
    commit_files(&repo, &[("a.rs", &old), ("b.txt", "plain\n")]);
    let oid = commit_files(&repo, &[("a.rs", &new), ("b.txt", "still plain\n")]);
    let repository_manager = RepositoryManager::new();
    repository_manager.set_work_dir_path(temp_dir.path().to_str().unwrap());

    let viewer = crate::diff_view::DiffViewer::new(repository_manager.differ());
    let window = gtk::Window::builder().application(app).build();
    window.set_child(Some(&viewer.widget()));
    window.present();

    for layout in [app_settings::DiffLayout::Unified, app_settings::DiffLayout::Split] {
        viewer.set_layout(layout);
        viewer.show(&crate::diff::DiffTarget::Commit(oid));
        wait_for_diff(&viewer);
        let colored_later = viewer.tagged_text();
        assert!(colored_later.contains("token-"), "{:?} has no tokens", layout);

        viewer.redraw();
        assert_eq!(viewer.tagged_text(), colored_later, "{:?}", layout);
    }

    window.close();
}
