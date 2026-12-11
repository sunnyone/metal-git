use std::rc::Rc;
use git2::{Repository, Error};
use std::cell::RefCell;

use crate::app_settings;
use crate::diff::Differ;

pub struct RepositoryManager {
    work_dir_path: RefCell<String>,
}

impl RepositoryManager {
    pub fn new() -> Rc<RepositoryManager> {
        Rc::new(RepositoryManager { work_dir_path: RefCell::new("".to_string()) })
    }

    /// The repository found from `work_dir_path`, if there is one. It is
    /// remembered as opened recently.
    pub fn open_local(work_dir_path: &str) -> Result<Rc<RepositoryManager>, Error> {
        let repository_manager = RepositoryManager::new();
        repository_manager.set_work_dir_path(work_dir_path);
        repository_manager.remember_recent()?;
        Ok(repository_manager)
    }

    /// Remembers the work tree of the repository as opened recently.
    pub fn remember_recent(&self) -> Result<(), Error> {
        let repo = self.open()?;
        if let Some(work_dir) = repo.workdir() {
            let path = app_settings::recent_repositories_path();
            if let Err(err) = app_settings::save_recent_repository(&path, work_dir) {
                eprintln!("metal-git: cannot save {}: {}", path.display(), err);
            }
        }
        Ok(())
    }

    pub fn set_work_dir_path(&self, work_dir_path: &str) {
        *self.work_dir_path.borrow_mut() = work_dir_path.to_string();
    }

    pub fn work_dir_path(&self) -> String {
        self.work_dir_path.borrow().clone()
    }

    /// Takes the diffs of this repository.
    pub fn differ(self: &Rc<Self>) -> Differ {
        Differ::new(self.clone())
    }

    pub fn open(&self) -> Result<Repository, Error> {
        // TODO: check the path is set
        git2::Repository::discover(self.work_dir_path.borrow().as_str())
    }
}
