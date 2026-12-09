//! Git HEAD of the repository containing a folder, read straight from `.git`
//! without spawning `git`.

use atlas_model::git::{GitHead, GitHeadKind};
use std::path::{Path, PathBuf};

/// HEAD of the nearest repository at or above `dir`.
#[allow(clippy::disallowed_methods)] // reason: callers run it on the blocking pool
pub fn current_head(dir: &Path) -> Option<GitHead> {
    for ancestor in dir.ancestors() {
        let dot_git = ancestor.join(".git");
        let Ok(meta) = std::fs::metadata(&dot_git) else {
            continue;
        };
        let git_dir = if meta.is_dir() {
            dot_git
        } else {
            // Worktree or submodule: `.git` is a `gitdir: <path>` file.
            let text = std::fs::read_to_string(&dot_git).ok()?;
            let target = text
                .lines()
                .find_map(|line| line.strip_prefix("gitdir:"))?
                .trim();
            let target = PathBuf::from(target);
            if target.is_absolute() {
                target
            } else {
                ancestor.join(target)
            }
        };
        let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
        return Some(GitHead {
            repo_root: ancestor.to_path_buf(),
            head: parse_head(&head)?,
        });
    }
    None
}

fn parse_head(text: &str) -> Option<GitHeadKind> {
    let text = text.trim();
    if let Some(reference) = text.strip_prefix("ref:") {
        let reference = reference.trim();
        let name = reference
            .strip_prefix("refs/heads/")
            .or_else(|| reference.strip_prefix("refs/"))
            .unwrap_or(reference);
        return (!name.is_empty()).then(|| GitHeadKind::Branch(name.to_string()));
    }
    let is_sha = text.len() >= 7 && text.chars().all(|c| c.is_ascii_hexdigit());
    is_sha.then(|| GitHeadKind::Detached(text.chars().take(7).collect()))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn repo_with_head(root: &Path, head: &str) {
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), head).unwrap();
    }

    #[test]
    fn branch_at_repo_root() {
        let dir = tempfile::tempdir().unwrap();
        repo_with_head(dir.path(), "ref: refs/heads/main\n");
        let head = current_head(dir.path()).unwrap();
        assert_eq!(head.head, GitHeadKind::Branch("main".into()));
        assert_eq!(head.repo_root, dir.path());
    }

    #[test]
    fn branch_from_subfolder_with_slash_name() {
        let dir = tempfile::tempdir().unwrap();
        repo_with_head(dir.path(), "ref: refs/heads/feature/git-chip\n");
        let sub = dir.path().join("a/b");
        std::fs::create_dir_all(&sub).unwrap();
        let head = current_head(&sub).unwrap();
        assert_eq!(head.label(), "feature/git-chip");
        assert_eq!(head.repo_root, dir.path());
    }

    #[test]
    fn detached_head() {
        let dir = tempfile::tempdir().unwrap();
        repo_with_head(dir.path(), "e88b62e0123456789abcdef0123456789abcdef0\n");
        let head = current_head(dir.path()).unwrap();
        assert_eq!(head.head, GitHeadKind::Detached("e88b62e".into()));
    }

    #[test]
    fn worktree_gitdir_file() {
        let dir = tempfile::tempdir().unwrap();
        let meta = dir.path().join("main/.git/worktrees/wt");
        std::fs::create_dir_all(&meta).unwrap();
        std::fs::write(meta.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();
        let head = current_head(&wt).unwrap();
        assert_eq!(head.head, GitHeadKind::Branch("topic".into()));
        assert_eq!(head.repo_root, wt);
    }

    #[test]
    fn parse_rejects_garbage() {
        assert_eq!(parse_head("hello"), None);
        assert_eq!(parse_head("ref: "), None);
    }
}
