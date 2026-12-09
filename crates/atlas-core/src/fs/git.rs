//! Git HEAD of the repository containing a folder, read straight from `.git`
//! without spawning `git`. File statuses need the index, so those come from
//! `git status`.

use atlas_model::git::{
    GitCommit, GitFileStatus, GitHead, GitHeadKind, GitLineChanges, GitPathInfo, GitStatusMap,
    GitUpstream,
};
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

/// Statuses of the whole worktree at `repo_root`. `None` when git is missing
/// or fails.
pub fn status(repo_root: &Path) -> Option<GitStatusMap> {
    let out = run_git(
        repo_root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--ignored=matching",
            "--untracked-files=normal",
        ],
    )?;
    let mut map =
        GitStatusMap::from_entries(repo_root.to_path_buf(), parse_status(repo_root, &out));
    map.upstream = parse_upstream(&out);
    Some(map)
}

/// Last commit and uncommitted line changes of a file or folder inside
/// `repo_root`. `None` when git is missing or the path is outside the repo.
pub fn path_info(repo_root: &Path, path: &Path) -> Option<GitPathInfo> {
    let relative = path.strip_prefix(repo_root).ok()?;
    let pathspec = if relative.as_os_str().is_empty() {
        ".".to_string()
    } else {
        relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    };
    // `--literal-pathspecs`: names like `[1].txt` are not globs.
    let log = run_git(
        repo_root,
        &[
            "--literal-pathspecs",
            "log",
            "-1",
            "--format=%h%x00%an%x00%ct%x00%s",
            "--",
            &pathspec,
        ],
    )?;
    let numstat = run_git(
        repo_root,
        &[
            "--literal-pathspecs",
            "diff",
            "HEAD",
            "--numstat",
            "-z",
            "--",
            &pathspec,
        ],
    )?;
    Some(GitPathInfo {
        last_commit: parse_last_commit(&log),
        changes: parse_numstat(&numstat),
    })
}

/// Stdout of `git -C <repo_root> <args>`. `None` when git is missing or fails.
fn run_git(repo_root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = std::process::Command::new("git");
    command
        .arg("-C")
        .arg(repo_root)
        .args(args)
        // Never fight the user's own git for `index.lock`.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command.output().ok()?;
    output.status.success().then_some(output.stdout)
}

/// `git log -1 --format=%h%x00%an%x00%ct%x00%s`. Empty when the path has no
/// history yet.
fn parse_last_commit(out: &[u8]) -> Option<GitCommit> {
    let text = String::from_utf8_lossy(out);
    let mut fields = text.trim_end_matches(['\r', '\n']).split('\0');
    let hash = fields.next().filter(|h| !h.is_empty())?.to_string();
    let author = fields.next()?.to_string();
    let time = fields.next()?.parse().ok()?;
    let subject = fields.next().unwrap_or_default().to_string();
    Some(GitCommit {
        hash,
        author,
        time,
        subject,
    })
}

/// `git diff --numstat -z`, summed over every file so folders work. Binary
/// files report `-` for both counts.
fn parse_numstat(out: &[u8]) -> Option<GitLineChanges> {
    let mut changes = GitLineChanges::default();
    let mut any = false;
    let mut records = out.split(|b| *b == 0).map(String::from_utf8_lossy);
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // Renames leave the path empty and put old and new names in the next two.
        if path.is_empty() {
            records.next();
            records.next();
        }
        any = true;
        match (added.parse::<u32>(), removed.parse::<u32>()) {
            (Ok(added), Ok(removed)) => {
                changes.added = changes.added.saturating_add(added);
                changes.removed = changes.removed.saturating_add(removed);
            }
            _ => changes.binary = true,
        }
    }
    any.then_some(changes)
}

/// The `# branch.upstream` and `# branch.ab +<ahead> -<behind>` headers that
/// `--branch` adds. Both are missing when there is no upstream, and
/// `branch.ab` alone when the upstream is gone.
fn parse_upstream(out: &[u8]) -> Option<GitUpstream> {
    let mut name = None;
    let mut counts = None;
    for record in out.split(|b| *b == 0).map(String::from_utf8_lossy) {
        if let Some(upstream) = record.strip_prefix("# branch.upstream ") {
            name = Some(upstream.to_string());
        } else if let Some(ab) = record.strip_prefix("# branch.ab ") {
            let mut fields = ab.split(' ');
            let ahead = fields.next()?.strip_prefix('+')?.parse().ok()?;
            let behind = fields.next()?.strip_prefix('-')?.parse().ok()?;
            counts = Some((ahead, behind));
        } else if !record.starts_with('#') {
            // Headers come first.
            break;
        }
    }
    let (ahead, behind) = counts?;
    Some(GitUpstream {
        name: name?,
        ahead,
        behind,
    })
}

/// `git status --porcelain=v2 -z` into `(absolute path, status)`. Deleted
/// files are skipped: there is nothing on disk to color.
fn parse_status(root: &Path, out: &[u8]) -> Vec<(PathBuf, GitFileStatus)> {
    let mut entries = Vec::new();
    let mut tokens = out.split(|b| *b == 0).map(String::from_utf8_lossy);
    while let Some(record) = tokens.next() {
        let (status, path) = match record.as_bytes().first() {
            Some(b'1') => {
                let mut fields = record.splitn(9, ' ');
                let xy = fields.nth(1).unwrap_or_default();
                let Some(path) = fields.nth(6) else { continue };
                let Some(status) = ordinary_status(xy) else {
                    continue;
                };
                (status, path.to_string())
            }
            Some(b'2') => {
                let mut fields = record.splitn(10, ' ');
                let xy = fields.nth(1).unwrap_or_default();
                let path = fields.nth(7).map(str::to_string);
                // Renames carry the original path as an extra token.
                tokens.next();
                let Some(path) = path else { continue };
                if xy.contains('D') {
                    continue;
                }
                let status = if xy.starts_with('C') {
                    GitFileStatus::Copied
                } else {
                    GitFileStatus::Renamed
                };
                (status, path)
            }
            Some(b'u') => {
                let Some(path) = record.splitn(11, ' ').nth(10) else {
                    continue;
                };
                (GitFileStatus::Conflict, path.to_string())
            }
            Some(b'?') => (
                GitFileStatus::Untracked,
                record.get(2..).unwrap_or_default().to_string(),
            ),
            Some(b'!') => (
                GitFileStatus::Ignored,
                record.get(2..).unwrap_or_default().to_string(),
            ),
            _ => continue,
        };
        let mut abs = root.to_path_buf();
        abs.extend(path.split('/').filter(|part| !part.is_empty()));
        entries.push((abs, status));
    }
    entries
}

fn ordinary_status(xy: &str) -> Option<GitFileStatus> {
    if xy.contains('D') {
        return None;
    }
    if xy.contains('T') {
        Some(GitFileStatus::TypeChanged)
    } else if xy.contains('A') {
        Some(GitFileStatus::Added)
    } else if xy.contains('M') {
        Some(GitFileStatus::Modified)
    } else {
        None
    }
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
    fn parse_status_records() {
        let root = Path::new("/repo");
        let out = b"1 .M N... 100644 100644 100644 abc abc src/main.rs\0\
1 A. N... 000000 100644 100644 000 abc new file.rs\0\
1 .A N... 000000 000000 100644 000 000 intent.rs\0\
1 .D N... 100644 100644 000000 abc abc gone.rs\0\
1 T. N... 100644 120000 120000 abc def link\0\
2 R. N... 100644 100644 100644 abc abc R100 renamed.rs\0old.rs\0\
2 C. N... 100644 100644 100644 abc abc C90 copy.rs\0orig.rs\0\
u UU N... 100644 100644 100644 100644 a b c conflict.rs\0\
? notes.txt\0\
? newdir/\0\
! target/\0";
        let parsed = parse_status(root, out);
        let expect = [
            (root.join("src").join("main.rs"), GitFileStatus::Modified),
            (root.join("new file.rs"), GitFileStatus::Added),
            (root.join("intent.rs"), GitFileStatus::Added),
            (root.join("link"), GitFileStatus::TypeChanged),
            (root.join("renamed.rs"), GitFileStatus::Renamed),
            (root.join("copy.rs"), GitFileStatus::Copied),
            (root.join("conflict.rs"), GitFileStatus::Conflict),
            (root.join("notes.txt"), GitFileStatus::Untracked),
            (root.join("newdir"), GitFileStatus::Untracked),
            (root.join("target"), GitFileStatus::Ignored),
        ];
        assert_eq!(parsed, expect);
    }

    #[test]
    fn parse_upstream_headers() {
        let out = b"# branch.oid abc\0# branch.head feature/x\0\
# branch.upstream origin/feature/x\0# branch.ab +2 -1\0? notes.txt\0";
        assert_eq!(
            parse_upstream(out),
            Some(GitUpstream {
                name: "origin/feature/x".into(),
                ahead: 2,
                behind: 1,
            })
        );
        let no_upstream = b"# branch.oid abc\0# branch.head main\0? notes.txt\0";
        assert_eq!(parse_upstream(no_upstream), None);
    }

    #[test]
    fn parse_last_commit_record() {
        let out = b"a1b2c3d\0Jane Doe\01764580500\0fix: handle empty dirs\n";
        assert_eq!(
            parse_last_commit(out),
            Some(GitCommit {
                hash: "a1b2c3d".into(),
                author: "Jane Doe".into(),
                time: 1_764_580_500,
                subject: "fix: handle empty dirs".into(),
            })
        );
        assert_eq!(parse_last_commit(b""), None);
    }

    #[test]
    fn parse_numstat_sums_files() {
        let out = b"10\t2\tsrc/a.rs\0\
2\t1\tsrc/b.rs\0\
1\t0\t\0old.rs\0new.rs\0";
        assert_eq!(
            parse_numstat(out),
            Some(GitLineChanges {
                added: 13,
                removed: 3,
                binary: false,
            })
        );
        assert_eq!(
            parse_numstat(b"-\t-\tlogo.png\0"),
            Some(GitLineChanges {
                added: 0,
                removed: 0,
                binary: true,
            })
        );
        assert_eq!(parse_numstat(b""), None);
    }

    #[test]
    fn parse_rejects_garbage() {
        assert_eq!(parse_head("hello"), None);
        assert_eq!(parse_head("ref: "), None);
    }
}
