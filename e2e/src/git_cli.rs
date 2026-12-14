use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs the git command line on a test repository.
///
/// The tests check what the app did with git itself, not with the git2 the
/// app is built on, so the two cannot share a mistake.
#[derive(Clone)]
pub struct GitCli {
    dir: PathBuf,
    home: PathBuf,
}

impl GitCli {
    pub fn new(dir: &Path, home: &Path) -> GitCli {
        GitCli {
            dir: dir.to_path_buf(),
            home: home.to_path_buf(),
        }
    }

    /// The directory git runs in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Runs git with the given arguments and returns its standard output.
    /// Panics when git fails, since that means the test itself is wrong.
    pub fn git(&self, args: &[&str]) -> String {
        let output = self.command(args).output().expect("failed to run git");
        if !output.status.success() {
            panic!(
                "git {:?} failed in {}: {}",
                args,
                self.dir.display(),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Runs git and tells only whether it succeeded.
    pub fn succeeds(&self, args: &[&str]) -> bool {
        self.command(args)
            .output()
            .expect("failed to run git")
            .status
            .success()
    }

    /// The subjects of the newest `limit` commits reachable from `rev`, newest first.
    pub fn log_subjects(&self, rev: &str, limit: usize) -> Vec<String> {
        let limit = format!("-{}", limit);
        lines(&self.git(&["log", &limit, "--format=%s", rev]))
    }

    /// `git status --porcelain`, one entry per line.
    pub fn status_porcelain(&self) -> Vec<String> {
        lines(&self.git(&["status", "--porcelain"]))
    }

    /// The paths staged in the index, compared to HEAD.
    pub fn staged_paths(&self) -> Vec<String> {
        lines(&self.git(&["diff", "--cached", "--name-only"]))
    }

    pub fn current_branch(&self) -> Option<String> {
        let branch = self.git(&["branch", "--show-current"]).trim().to_string();
        if branch.is_empty() {
            None
        } else {
            Some(branch)
        }
    }

    pub fn rev_parse(&self, rev: &str) -> Option<String> {
        let output = self
            .command(&["rev-parse", "--verify", "--quiet", rev])
            .output()
            .expect("failed to run git");
        if output.status.success() {
            Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            None
        }
    }

    pub fn commit_count(&self, rev: &str) -> usize {
        self.git(&["rev-list", "--count", rev]).trim().parse().unwrap()
    }

    /// The upstream of a local branch, like `origin/master`.
    pub fn upstream(&self, branch: &str) -> Option<String> {
        let spec = format!("{branch}@{{upstream}}");
        if !self.succeeds(&["rev-parse", "--abbrev-ref", &spec]) {
            return None;
        }
        Some(self.git(&["rev-parse", "--abbrev-ref", &spec]).trim().to_string())
    }

    /// The commit a branch points at in the remote itself, asked over the
    /// wire rather than read from the remote-tracking branch.
    pub fn rev_parse_in_remote(&self, remote: &str, branch: &str) -> Option<String> {
        let refname = format!("refs/heads/{branch}");
        let output = self.git(&["ls-remote", remote, &refname]);
        output.split_whitespace().next().map(str::to_string)
    }

    /// The contents of a file in the work tree, or None when it does not exist.
    pub fn file(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join(path)).ok()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .args(args)
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("LC_ALL", "C");
        command
    }
}

fn lines(output: &str) -> Vec<String> {
    output
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.to_string())
        .collect()
}
