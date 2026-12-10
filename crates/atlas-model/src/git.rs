use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitHeadKind {
    Branch(String),
    Detached(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHead {
    pub repo_root: PathBuf,
    pub head: GitHeadKind,
}

impl GitHead {
    pub fn label(&self) -> String {
        match &self.head {
            GitHeadKind::Branch(name) => name.clone(),
            GitHeadKind::Detached(sha) => format!("{sha} (detached)"),
        }
    }
}

/// Declaration order is the folder roll-up priority: the last one wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GitFileStatus {
    Ignored,
    Untracked,
    Copied,
    Renamed,
    Added,
    TypeChanged,
    Modified,
    Conflict,
}

/// How one file changed on one side of the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflict,
}

/// One row of the Git window: a file with changes in the index (`staged`) or
/// in the worktree. A partly staged file has one of each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitChange {
    pub path: PathBuf,
    pub kind: GitChangeKind,
    pub staged: bool,
    /// Path before the rename or copy, for `Renamed` and `Copied`.
    pub orig_path: Option<PathBuf>,
}

/// A git command that changed the repo (or read its remote), as it finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitWrite {
    /// How many paths were asked for.
    Staged(usize),
    Unstaged(usize),
    /// Lines added to `.gitignore`.
    Ignored(usize),
    /// Untracked files left for the trash.
    Discarded {
        trash: Vec<PathBuf>,
    },
    /// Short hash of the new commit.
    Committed {
        hash: String,
        amend: bool,
    },
    SwitchedBranch(String),
    Fetched,
    Pulled,
    RemoteUrl(String),
    /// The new working tree is the result's `repo_root`.
    Cloned,
}

/// A local or remote-tracking branch, from `git for-each-ref`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitBranch {
    /// `main` for a local branch, `origin/main` for a remote one.
    pub name: String,
    pub remote: bool,
}

/// Commits the current branch is ahead of / behind its upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitUpstream {
    pub name: String,
    pub ahead: u32,
    pub behind: u32,
}

impl GitUpstream {
    /// `↑2 ↓1`, or `None` when in sync.
    pub fn label(&self) -> Option<String> {
        let parts: Vec<String> = [('↑', self.ahead), ('↓', self.behind)]
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .map(|(arrow, count)| format!("{arrow}{count}"))
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

/// The last commit touching a path, from `git log -1`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitCommit {
    pub hash: String,
    pub author: String,
    /// Committer time in Unix seconds.
    pub time: i64,
    pub subject: String,
}

/// Uncommitted line changes against HEAD, summed over a folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct GitLineChanges {
    pub added: u32,
    pub removed: u32,
    /// Git has no line counts for binary files.
    pub binary: bool,
}

impl GitLineChanges {
    /// `+12 −3`, or `None` when only binary files changed.
    pub fn label(&self) -> Option<String> {
        (self.added > 0 || self.removed > 0 || !self.binary)
            .then(|| format!("+{} −{}", self.added, self.removed))
    }
}

/// What the inspector shows for one selected file or folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct GitPathInfo {
    /// `None` for paths with no history yet.
    pub last_commit: Option<GitCommit>,
    /// `None` when nothing changed since HEAD.
    pub changes: Option<GitLineChanges>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitStatusMap {
    pub repo_root: PathBuf,
    /// `None` when the branch has no upstream (or HEAD is detached).
    pub upstream: Option<GitUpstream>,
    files: HashMap<PathBuf, GitFileStatus>,
    folders: HashMap<PathBuf, GitFileStatus>,
}

impl GitStatusMap {
    /// `entries` are `(absolute path, status)`.
    pub fn from_entries(
        repo_root: PathBuf,
        entries: impl IntoIterator<Item = (PathBuf, GitFileStatus)>,
    ) -> Self {
        let mut map = Self {
            repo_root,
            ..Self::default()
        };
        for (path, status) in entries {
            // Ignored never rolls up, or every repo with `target/` turns gray.
            if status != GitFileStatus::Ignored {
                for ancestor in path.ancestors().skip(1) {
                    if ancestor == map.repo_root || !ancestor.starts_with(&map.repo_root) {
                        break;
                    }
                    let slot = map.folders.entry(ancestor.to_path_buf()).or_insert(status);
                    *slot = (*slot).max(status);
                }
            }
            map.files.insert(path, status);
        }
        map
    }

    /// Contents of folders git reports whole (untracked, ignored) inherit
    /// the folder's status.
    pub fn get(&self, path: &Path) -> Option<GitFileStatus> {
        self.folders
            .get(path)
            .or_else(|| {
                path.ancestors()
                    .take_while(|a| *a != self.repo_root && a.starts_with(&self.repo_root))
                    .find_map(|a| self.files.get(a))
            })
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_roll_up_strongest_status() {
        let root = PathBuf::from("/repo");
        let map = GitStatusMap::from_entries(
            root.clone(),
            [
                (root.join("src/a.rs"), GitFileStatus::Untracked),
                (root.join("src/b.rs"), GitFileStatus::Modified),
                (root.join("src/deep/c.rs"), GitFileStatus::Added),
            ],
        );
        assert_eq!(map.get(&root.join("src")), Some(GitFileStatus::Modified));
        assert_eq!(map.get(&root.join("src/deep")), Some(GitFileStatus::Added));
        assert_eq!(map.get(&root), None);
        assert_eq!(map.get(&root.join("src/clean.rs")), None);
    }

    #[test]
    fn ignored_does_not_roll_up_but_is_inherited() {
        let root = PathBuf::from("/repo");
        let map = GitStatusMap::from_entries(
            root.clone(),
            [(root.join("crates/x/target"), GitFileStatus::Ignored)],
        );
        assert_eq!(map.get(&root.join("crates")), None);
        assert_eq!(
            map.get(&root.join("crates/x/target")),
            Some(GitFileStatus::Ignored)
        );
        assert_eq!(
            map.get(&root.join("crates/x/target/debug/a.exe")),
            Some(GitFileStatus::Ignored)
        );
    }

    #[test]
    fn upstream_label_skips_zero_counts() {
        let upstream = |ahead, behind| GitUpstream {
            name: "origin/main".into(),
            ahead,
            behind,
        };
        assert_eq!(upstream(2, 1).label(), Some("↑2 ↓1".into()));
        assert_eq!(upstream(2, 0).label(), Some("↑2".into()));
        assert_eq!(upstream(0, 3).label(), Some("↓3".into()));
        assert_eq!(upstream(0, 0).label(), None);
    }

    #[test]
    fn line_changes_label_hides_binary_only() {
        let changes = |added, removed, binary| GitLineChanges {
            added,
            removed,
            binary,
        };
        assert_eq!(changes(12, 3, false).label(), Some("+12 −3".into()));
        assert_eq!(changes(0, 0, false).label(), Some("+0 −0".into()));
        assert_eq!(changes(4, 0, true).label(), Some("+4 −0".into()));
        assert_eq!(changes(0, 0, true).label(), None);
    }
}
