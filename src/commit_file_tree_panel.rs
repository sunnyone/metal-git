use gtk::gio;
use gtk::glib;
use gtk::glib::BoxedAnyObject;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::collections::HashSet;
use std::rc::Rc;

use crate::background_task::CancelToken;
use crate::commit_tree::{self, CommitTreeEntry, CommitTreeKind, FileContent};
use crate::diff::{self, LineTokens};
use crate::diff_view;
use crate::gtk_utils;
use crate::history_state::HistoryState;
use crate::repository_manager::RepositoryManager;

/// The width of the tree when the tab is first shown
const TREE_WIDTH: i32 = 260;

mod imp {
    use super::*;
    use crate::background_task::CancelOnDrop;
    use std::cell::{Cell, OnceCell, RefCell};

    #[derive(Default)]
    pub struct CommitFileTreePanel {
        /// The entries at the top of the tree
        pub store: OnceCell<gio::ListStore>,
        pub model: OnceCell<gtk::TreeListModel>,
        pub selection: OnceCell<gtk::SingleSelection>,
        pub list_view: OnceCell<gtk::ListView>,
        pub history_state: OnceCell<Rc<HistoryState>>,
        pub repository_manager: OnceCell<Rc<RepositoryManager>>,
        /// The commit whose files are shown, if any
        pub shown_commit: Cell<Option<git2::Oid>>,
        /// The content of the file selected in the tree
        pub content_view: gtk::TextView,
        /// The entry whose content is shown, if any, by its blob and its path,
        /// which tells its language
        pub shown_content: RefCell<Option<(git2::Oid, String)>>,
        /// Stops finding the tokens of the file shown when it is replaced
        pub highlighting: RefCell<Option<CancelOnDrop>>,
        /// Counts the files whose tokens were asked for, so that tokens found
        /// for a file shown before are left unused
        pub highlight_generation: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CommitFileTreePanel {
        const NAME: &'static str = "MetalGitCommitFileTreePanel";
        type Type = super::CommitFileTreePanel;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for CommitFileTreePanel {}

    impl WidgetImpl for CommitFileTreePanel {
        /// Shown, as when the "Files" tab is chosen: the commit chosen while
        /// the panel was hidden is shown now.
        fn map(&self) {
            self.parent_map();
            self.obj().show_selected();
        }
    }
    impl BoxImpl for CommitFileTreePanel {}
}

glib::wrapper! {
    /// The files of the commit chosen in the history, as a tree of its folders,
    /// which it follows while it is visible. The widget tree owns it.
    pub struct CommitFileTreePanel(ObjectSubclass<imp::CommitFileTreePanel>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl CommitFileTreePanel {
    pub fn new(
        repository_manager: Rc<RepositoryManager>,
        history_state: Rc<HistoryState>,
    ) -> CommitFileTreePanel {
        let panel: CommitFileTreePanel = glib::Object::new();
        let imp = panel.imp();

        let _ = imp.repository_manager.set(Rc::clone(&repository_manager));
        let store = gio::ListStore::new::<BoxedAnyObject>();
        // A folder is read only when it is opened, so that a large tree costs
        // no more than what is looked at
        let model = gtk::TreeListModel::new(store.clone(), false, false, move |item| {
            let entry = item.downcast_ref::<BoxedAnyObject>()?.borrow::<Rc<CommitTreeEntry>>().clone();
            if entry.kind != CommitTreeKind::Folder {
                return None;
            }
            let entries = repository_manager
                .open()
                .and_then(|repo| commit_tree::list_tree(&repo, entry.oid, &entry.path));
            match entries {
                Ok(entries) => Some(entry_store(entries).upcast()),
                Err(err) => {
                    eprintln!("metal-git: cannot read {}: {}", entry.path, err);
                    None
                }
            }
        });
        let selection = gtk::SingleSelection::new(Some(model.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let list_view = gtk::ListView::new(Some(selection.clone()), Some(row_factory()));
        let tree_scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(&list_view)
            .build();
        let content_view = &imp.content_view;
        content_view.set_editable(false);
        content_view.set_cursor_visible(false);
        content_view.set_monospace(true);
        content_view.set_left_margin(6);
        content_view.set_top_margin(4);
        diff_view::add_token_tags(&content_view.buffer().tag_table());
        gtk_utils::set_accessible_label(content_view, "File content");
        let content_scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(content_view)
            .build();
        // The tree on the left and the content of the file chosen in it on
        // the right, as the files and the diff on the "Diff" tab
        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .hexpand(true)
            .vexpand(true)
            .start_child(&tree_scrolled)
            .end_child(&content_scrolled)
            .resize_start_child(false)
            .shrink_start_child(false)
            .position(TREE_WIDTH)
            .build();
        panel.append(&paned);

        let _ = imp.store.set(store);
        let _ = imp.model.set(model.clone());
        let weak = panel.downgrade();
        selection.connect_selected_item_notify(move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.show_selected_content();
            }
        });
        let _ = imp.selection.set(selection);
        let _ = imp.list_view.set(list_view.clone());
        let _ = imp.history_state.set(history_state);

        // A double click, or Enter, opens or closes a folder
        list_view.connect_activate(move |_, position| {
            if let Some(row) = model.row(position) {
                if row.is_expandable() {
                    row.set_expanded(!row.is_expanded());
                }
            }
        });

        panel.follow_history();
        panel
    }

    fn history_state(&self) -> &Rc<HistoryState> {
        self.imp().history_state.get().unwrap()
    }

    fn store(&self) -> &gio::ListStore {
        self.imp().store.get().unwrap()
    }

    fn model(&self) -> &gtk::TreeListModel {
        self.imp().model.get().unwrap()
    }

    fn selection(&self) -> &gtk::SingleSelection {
        self.imp().selection.get().unwrap()
    }

    fn follow_history(&self) {
        let weak = self.downgrade();
        self.history_state().connect_selected_commit_changed(move || {
            if let Some(panel) = weak.upgrade() {
                panel.show_selected();
            }
        });
    }

    /// Shows the files of the chosen commit, unless they are shown already.
    /// Nothing is read while the panel is hidden, as on the other tabs; it is
    /// done once the panel is shown. A commit never changes, so its files
    /// are not read again.
    fn show_selected(&self) {
        if !self.is_mapped() {
            return;
        }
        let selected = self.history_state().selected_commit();
        if self.imp().shown_commit.get() == selected {
            return;
        }
        let entries = match selected {
            Some(oid) => self.read_top(oid),
            None => Ok(Vec::new()),
        };
        match entries {
            Ok(entries) => {
                self.imp().shown_commit.set(selected);
                self.show_entries(entries);
            }
            Err(err) => {
                // Read again when the commit is chosen next
                self.imp().shown_commit.set(None);
                self.show_entries(Vec::new());
                eprintln!("metal-git: cannot read the files of the commit: {}", err);
            }
        }
    }

    fn read_top(&self, commit: git2::Oid) -> Result<Vec<CommitTreeEntry>, git2::Error> {
        let repo = self.repository_manager().open()?;
        let tree = commit_tree::commit_tree_oid(&repo, commit)?;
        commit_tree::list_tree(&repo, tree, "")
    }

    fn repository_manager(&self) -> &Rc<RepositoryManager> {
        self.imp().repository_manager.get().unwrap()
    }

    /// Shows `entries` at the top. The folders that were open and still are
    /// in the commit open again, and the row that was selected is selected
    /// again, so that going through the history keeps the place in the tree.
    fn show_entries(&self, entries: Vec<CommitTreeEntry>) {
        let model = self.model();
        let expanded = (0..model.n_items())
            .filter_map(|position| model.row(position))
            .filter(|row| row.is_expanded())
            .filter_map(|row| tree_entry(&row).map(|entry| entry.path.clone()))
            .collect::<HashSet<_>>();
        let selected_path = self
            .selection()
            .selected_item()
            .and_downcast::<gtk::TreeListRow>()
            .and_then(|row| tree_entry(&row).map(|entry| entry.path.clone()));

        let items = entries
            .into_iter()
            .map(|entry| BoxedAnyObject::new(Rc::new(entry)))
            .collect::<Vec<_>>();
        let store = self.store();
        store.splice(0, store.n_items(), &items);

        // The rows of an opened folder come right after it, so they are visited next
        let mut selected = gtk::INVALID_LIST_POSITION;
        let mut position = 0;
        while let Some(row) = model.row(position) {
            if let Some(entry) = tree_entry(&row) {
                if row.is_expandable() && expanded.contains(&entry.path) {
                    row.set_expanded(true);
                }
                if selected_path.as_ref() == Some(&entry.path) {
                    selected = position;
                }
            }
            position += 1;
        }
        self.selection().set_selected(selected);
    }

    /// Shows the content of the entry selected in the tree, or nothing for a
    /// folder or when no row is selected. A file is read again only when
    /// another one is chosen. Its text is shown plain at once, then colored
    /// once its tokens are found on another thread.
    fn show_selected_content(&self) {
        let entry = self
            .selection()
            .selected_item()
            .and_downcast::<gtk::TreeListRow>()
            .and_then(|row| tree_entry(&row))
            .filter(|entry| entry.kind != CommitTreeKind::Folder);
        let key = entry.as_ref().map(|entry| (entry.oid, entry.path.clone()));
        if key.is_some() && *self.imp().shown_content.borrow() == key {
            return;
        }
        self.imp().shown_content.replace(key);
        // Tokens still being found for the file shown before are not wanted
        self.imp().highlighting.replace(None);

        let mut highlight = None;
        let text = match entry {
            Some(entry) => {
                let content = self
                    .repository_manager()
                    .open()
                    .and_then(|repo| commit_tree::read_content(&repo, &entry));
                match content {
                    Ok(Some(FileContent::Text(text))) => {
                        // A link holds a path, which is not in the language of its name
                        if entry.kind == CommitTreeKind::File {
                            highlight = Some(entry.path.clone());
                        }
                        text
                    }
                    Ok(content) => content.map(|content| content.display_text()).unwrap_or_default(),
                    Err(err) => {
                        self.imp().shown_content.replace(None);
                        format!("Cannot read {}: {}", entry.path, err.message())
                    }
                }
            }
            None => String::new(),
        };
        let view = &self.imp().content_view;
        view.buffer().set_text(&text);
        // Each file is shown from its top
        view.buffer().place_cursor(&view.buffer().start_iter());
        if let Some(adjustment) = view.vadjustment() {
            adjustment.set_value(0.0);
        }
        if let Some(path) = highlight {
            self.highlight_content(path, text);
        }
    }

    /// Finds the tokens of `text`, the text shown, on another thread, and
    /// colors it with them unless another file is shown by then.
    fn highlight_content(&self, path: String, text: String) {
        let cancel = CancelToken::default();
        let token = cancel.clone();
        let thread = gio::spawn_blocking(move || diff::highlight_text(&path, &text, &token));
        let generation = self.imp().highlight_generation.get() + 1;
        self.imp().highlight_generation.set(generation);
        // Replacing it, as when another file is chosen, stops the thread
        self.imp().highlighting.replace(Some(cancel.cancel_on_drop()));
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let Ok(Some(lines)) = thread.await else { return };
            let Some(panel) = weak.upgrade() else { return };
            if panel.imp().highlight_generation.get() != generation
                || panel.imp().highlighting.borrow().is_none()
            {
                return;
            }
            panel.imp().highlighting.replace(None);
            panel.color_content(&lines);
        });
    }

    fn color_content(&self, lines: &[LineTokens]) {
        let buffer = self.imp().content_view.buffer();
        for (line, tokens) in lines.iter().enumerate() {
            for (range, token) in tokens {
                let (Some(start), Some(end)) = (
                    buffer.iter_at_line_index(line as i32, range.start as i32),
                    buffer.iter_at_line_index(line as i32, range.end as i32),
                ) else {
                    continue;
                };
                buffer.apply_tag_by_name(diff_view::token_tag_name(*token), &start, &end);
            }
        }
    }

    /// Whether the tokens of the file shown are still being found.
    #[cfg(test)]
    pub fn is_highlighting(&self) -> bool {
        self.imp().highlighting.borrow().is_some()
    }

    /// The parts of the content view colored as tokens, with their kinds.
    #[cfg(test)]
    pub fn content_tokens(&self) -> Vec<(String, String)> {
        let buffer = self.imp().content_view.buffer();
        let mut tokens = Vec::new();
        let mut iter = buffer.start_iter();
        loop {
            if let Some(tag) = iter.toggled_tags(true).first() {
                let mut end = iter;
                end.forward_to_tag_toggle(Some(tag));
                let name = tag.name().map(|name| name.to_string()).unwrap_or_default();
                tokens.push((buffer.text(&iter, &end, false).to_string(), name));
            }
            if !iter.forward_to_tag_toggle(None::<&gtk::TextTag>) {
                break;
            }
        }
        tokens
    }

    /// The text of the content view.
    #[cfg(test)]
    pub fn content_text(&self) -> String {
        let buffer = self.imp().content_view.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
    }

    /// The commit whose files are shown.
    #[cfg(test)]
    pub fn shown_commit(&self) -> Option<git2::Oid> {
        self.imp().shown_commit.get()
    }

    /// The visible rows, indented by two spaces per level.
    #[cfg(test)]
    pub fn row_labels(&self) -> Vec<String> {
        let model = self.model();
        (0..model.n_items())
            .filter_map(|position| model.row(position))
            .map(|row| {
                let entry = tree_entry(&row).unwrap();
                format!("{}{}", "  ".repeat(row.depth() as usize), entry.label())
            })
            .collect()
    }

    /// Opens or closes the folder at `path`, which must be visible.
    #[cfg(test)]
    pub fn set_folder_expanded(&self, path: &str, expanded: bool) {
        let model = self.model();
        let row = (0..model.n_items())
            .filter_map(|position| model.row(position))
            .find(|row| tree_entry(row).is_some_and(|entry| entry.path == path))
            .unwrap_or_else(|| panic!("no row for {path}"));
        row.set_expanded(expanded);
    }

    #[cfg(test)]
    pub fn select_path(&self, path: &str) {
        let model = self.model();
        let position = (0..model.n_items())
            .find(|&position| {
                model
                    .row(position)
                    .is_some_and(|row| tree_entry(&row).is_some_and(|entry| entry.path == path))
            })
            .unwrap_or_else(|| panic!("no row for {path}"));
        self.selection().set_selected(position);
    }

    #[cfg(test)]
    pub fn selected_path(&self) -> Option<String> {
        self.selection()
            .selected_item()
            .and_downcast::<gtk::TreeListRow>()
            .and_then(|row| tree_entry(&row).map(|entry| entry.path.clone()))
    }
}

fn entry_store(entries: Vec<CommitTreeEntry>) -> gio::ListStore {
    let store = gio::ListStore::new::<BoxedAnyObject>();
    for entry in entries {
        store.append(&BoxedAnyObject::new(Rc::new(entry)));
    }
    store
}

fn tree_entry(row: &gtk::TreeListRow) -> Option<Rc<CommitTreeEntry>> {
    row.item()
        .and_downcast::<BoxedAnyObject>()
        .map(|item| item.borrow::<Rc<CommitTreeEntry>>().clone())
}

/// A row: the expander of a folder, then the label of the entry.
fn row_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, list_item| {
        let list_item = list_item.downcast_ref::<gtk::ListItem>().unwrap();
        let label = gtk::Label::builder().xalign(0.0).build();
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let expander = gtk::TreeExpander::new();
        expander.set_child(Some(&label));
        list_item.set_child(Some(&expander));
    });
    factory.connect_bind(|_, list_item| {
        let list_item = list_item.downcast_ref::<gtk::ListItem>().unwrap();
        let Some(expander) = list_item.child().and_downcast::<gtk::TreeExpander>() else { return };
        let row = list_item.item().and_downcast::<gtk::TreeListRow>();
        expander.set_list_row(row.as_ref());
        let Some(entry) = row.as_ref().and_then(tree_entry) else { return };
        if let Some(label) = expander.child().and_downcast::<gtk::Label>() {
            label.set_label(&entry.label());
        }
        // Assistive technologies get the name, and what it is
        gtk_utils::set_accessible_label(&expander, &entry.name);
        let description = match entry.kind {
            CommitTreeKind::Folder => "Folder",
            CommitTreeKind::File => "File",
            CommitTreeKind::Symlink => "Symbolic link",
            CommitTreeKind::Submodule => "Submodule",
        };
        expander.update_property(&[gtk::accessible::Property::Description(description)]);
    });
    factory
}
