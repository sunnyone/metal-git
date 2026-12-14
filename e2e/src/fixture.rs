use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::git_cli::GitCli;

/// A repository for one test, made with the git command line.
///
/// ```text
/// <temp>/
/// ├── work/        the repository the app opens
/// ├── home/        HOME, so neither git nor the app reads the user's global settings
/// ├── origin.git/  a bare remote, once `add_remote` makes one
/// └── other/       another clone of the remote, once `other_clone` makes one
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

impl Fixture {
    /// Makes a bare repository next to the work tree, adds it as a remote of
    /// the work tree and returns its path. Nothing is pushed yet.
    pub fn add_remote(&self, name: &str) -> PathBuf {
        let remote = self.root().join(format!("{name}.git"));
        let git = GitCli::new(self.root(), &self.home);
        git.git(&["init", "-q", "--bare", "-b", "master", remote.to_str().unwrap()]);
        self.git()
            .git(&["remote", "add", name, remote.to_str().unwrap()]);
        remote
    }

    /// Clones a remote into `<temp>/other`, a second user of it, so a test
    /// can push commits the work tree has not seen. Returns its git.
    pub fn other_clone(&self, remote: &Path) -> GitCli {
        let other = self.root().join("other");
        GitCli::new(self.root(), &self.home).git(&[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            other.to_str().unwrap(),
        ]);
        let git = GitCli::new(&other, &self.home);
        git.git(&["config", "user.name", "Other"]);
        git.git(&["config", "user.email", "other@example.com"]);
        git
    }
}

impl Default for Fixture {
    fn default() -> Self {
        Fixture::new()
    }
}
