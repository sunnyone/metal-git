use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::git_cli::GitCli;

/// A repository for one test, made with the git command line.
///
/// ```text
/// <temp>/
/// ├── work/   the repository the app opens
/// └── home/   HOME, so neither git nor the app reads the user's global settings
/// ```
pub struct Fixture {
    _temp: TempDir,
    work: PathBuf,
    home: PathBuf,
}

impl Fixture {
    /// An empty repository on master, with a user name and email of its own.
    pub fn new() -> Fixture {
        let temp = tempfile::Builder::new()
            .prefix("metal-git-e2e-")
            .tempdir()
            .expect("failed to create a temporary directory");
        let work = temp.path().join("work");
        let home = temp.path().join("home");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&home).unwrap();

        let fixture = Fixture {
            _temp: temp,
            work,
            home,
        };
        let git = fixture.git();
        git.git(&["init", "-q", "-b", "master"]);
        // The app commits with repo.signature(), which reads these
        git.git(&["config", "user.name", "E2E"]);
        git.git(&["config", "user.email", "e2e@example.com"]);
        fixture
    }

    pub fn work(&self) -> &Path {
        &self.work
    }

    /// The temporary directory that holds everything of this fixture.
    pub(crate) fn root(&self) -> &Path {
        self._temp.path()
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn git(&self) -> GitCli {
        GitCli::new(&self.work, &self.home)
    }

    pub fn write_file(&self, path: &str, contents: &str) {
        let path = self.work.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    /// Writes a file and commits it with the git command line.
    pub fn commit_file(&self, path: &str, contents: &str, message: &str) {
        self.write_file(path, contents);
        let git = self.git();
        git.git(&["add", path]);
        git.git(&["commit", "-q", "-m", message]);
    }
}

impl Default for Fixture {
    fn default() -> Self {
        Fixture::new()
    }
}
