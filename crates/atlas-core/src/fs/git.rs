//! Git HEAD of the repository containing a folder, read straight from `.git`
//! without spawning `git`. File statuses need the index, so those come from
//! `git status`. Stage, commit, switch and the other writes run `git` too,
//! and hand back git's own message when they fail.

use atlas_model::git::{
    GitBranch, GitChange, GitChangeKind, GitCommit, GitFileStatus, GitHead, GitHeadKind,
    GitLineChanges, GitPathInfo, GitStatusMap, GitUpstream, GitWorktree,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Held by every write that takes `index.lock`, so two of ours never collide.
static INDEX_WRITES: Mutex<()> = Mutex::new(());

fn index_writes() -> MutexGuard<'static, ()> {
    INDEX_WRITES.lock().unwrap_or_else(PoisonError::into_inner)
}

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
    map.set_sides(
        parse_changes(repo_root, &out)
            .into_iter()
            .map(|change| (change.path, change.staged)),
    );
    map.upstream = parse_upstream(&out);
    Some(map)
}

/// Last commit and uncommitted line changes of a file or folder inside
/// `repo_root`. `None` when git is missing or the path is outside the repo.
pub fn path_info(repo_root: &Path, path: &Path) -> Option<GitPathInfo> {
    let spec = pathspec(repo_root, path)?;
    // `--literal-pathspecs`: names like `[1].txt` are not globs. Fails before
    // the first commit: there is no history yet.
    let log = run_git(
        repo_root,
        &[
            "--literal-pathspecs",
            "log",
            "-1",
            "--format=%h%x00%an%x00%ct%x00%s",
            "--",
            &spec,
        ],
    );
    let base = diff_base(repo_root)?;
    let numstat = run_git(
        repo_root,
        &[
            "--literal-pathspecs",
            "diff",
            &base,
            "--numstat",
            "-z",
            "--",
            &spec,
        ],
    )?;
    Some(GitPathInfo {
        last_commit: log.as_deref().and_then(parse_last_commit),
        changes: parse_numstat(&numstat),
    })
}

/// What the Git window shows of the worktree at `repo_root`: HEAD, upstream,
/// staged and unstaged changes (deleted files included) and the last commit's
/// message. `None` when git is missing or fails.
pub fn worktree(repo_root: &Path) -> Option<GitWorktree> {
    let out = run_git(
        repo_root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    // Fails before the first commit: nothing to amend yet.
    let last_message = run_git(repo_root, &["log", "-1", "--format=%B"])
        .map(|out| String::from_utf8_lossy(&out).trim_end().to_string())
        .filter(|message| !message.is_empty());
    Some(GitWorktree {
        head: current_head(repo_root),
        upstream: parse_upstream(&out),
        changes: parse_changes(repo_root, &out),
        last_message,
    })
}

/// Unified diff of one tracked file against the index (`staged = false`) or
/// of the index against HEAD. `renamed_from` is the original path of a staged
/// rename, so git shows the rename instead of a whole new file.
pub fn diff(
    repo_root: &Path,
    path: &Path,
    renamed_from: Option<&Path>,
    staged: bool,
) -> Option<String> {
    let spec = pathspec(repo_root, path)?;
    let orig_spec = renamed_from.and_then(|orig| pathspec(repo_root, orig));
    let mut args = vec![
        "--literal-pathspecs",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "-M",
    ];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.extend(orig_spec.as_deref());
    args.push(spec.as_str());
    let out = run_git(repo_root, &args)?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Whether the repository has a first commit yet.
fn has_head(repo_root: &Path) -> bool {
    run_git(repo_root, &["rev-parse", "--verify", "-q", "HEAD"]).is_some()
}

/// What uncommitted changes count against: `HEAD`, or the empty tree before
/// the first commit.
fn diff_base(repo_root: &Path) -> Option<String> {
    if has_head(repo_root) {
        return Some("HEAD".to_string());
    }
    // Stdin is empty: this is the empty tree's id in the repo's hash format.
    let out = run_git(repo_root, &["hash-object", "-t", "tree", "--stdin"])?;
    Some(String::from_utf8_lossy(&out).trim().to_string())
}

/// Bytes of an untracked file read for its diff; the Git window only shows
/// the first lines anyway.
const UNTRACKED_DIFF_MAX_BYTES: u64 = 512 * 1024;

/// An untracked file as a diff, every line added. Empty for binary files;
/// only the first `UNTRACKED_DIFF_MAX_BYTES` are read.
#[allow(clippy::disallowed_methods)] // reason: callers run it on the blocking pool
pub fn untracked_diff(path: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(UNTRACKED_DIFF_MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.contains(&0) {
        return Some(String::new());
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(text.lines().map(|line| format!("+{line}\n")).collect())
}

/// `git status --porcelain=v2 -z` into one row per changed side: `XY` is the
/// index (`X`) and worktree (`Y`) state, `.` when that side is unchanged.
fn parse_changes(root: &Path, out: &[u8]) -> Vec<GitChange> {
    let kind_of = |c: char| match c {
        'M' => Some(GitChangeKind::Modified),
        'A' => Some(GitChangeKind::Added),
        'D' => Some(GitChangeKind::Deleted),
        'R' => Some(GitChangeKind::Renamed),
        'C' => Some(GitChangeKind::Copied),
        'T' => Some(GitChangeKind::TypeChanged),
        _ => None,
    };
    let abs = |path: &str| {
        let mut abs = root.to_path_buf();
        abs.extend(path.split('/').filter(|part| !part.is_empty()));
        abs
    };
    let single = |path: PathBuf, kind| GitChange {
        path,
        kind,
        staged: false,
        orig_path: None,
    };
    let mut changes = Vec::new();
    let mut tokens = out.split(|b| *b == 0).map(String::from_utf8_lossy);
    while let Some(record) = tokens.next() {
        let (xy, path, orig_path) = match record.as_bytes().first() {
            Some(b'1') => {
                let mut fields = record.splitn(9, ' ');
                let xy = fields.nth(1).unwrap_or_default().to_string();
                let Some(path) = fields.nth(6) else { continue };
                (xy, abs(path), None)
            }
            Some(b'2') => {
                let mut fields = record.splitn(10, ' ');
                let xy = fields.nth(1).unwrap_or_default().to_string();
                let path = fields.nth(7).map(abs);
                // Renames and copies carry the original path as an extra token.
                let orig_path = tokens.next().map(|orig| abs(&orig));
                let Some(path) = path else { continue };
                (xy, path, orig_path)
            }
            Some(b'u') => {
                if let Some(path) = record.splitn(11, ' ').nth(10) {
                    changes.push(single(abs(path), GitChangeKind::Conflict));
                }
                continue;
            }
            Some(b'?') => {
                let path = record.get(2..).unwrap_or_default();
                changes.push(single(abs(path), GitChangeKind::Untracked));
                continue;
            }
            _ => continue,
        };
        let mut sides = xy.chars();
        for (side, staged) in [(sides.next(), true), (sides.next(), false)] {
            if let Some(kind) = side.and_then(kind_of) {
                let moved = matches!(kind, GitChangeKind::Renamed | GitChangeKind::Copied);
                changes.push(GitChange {
                    path: path.clone(),
                    kind,
                    staged,
                    orig_path: orig_path.clone().filter(|_| moved),
                });
            }
        }
    }
    changes
}

/// Local branches, then remote ones, from `git for-each-ref`. `None` when git
/// is missing or fails.
pub fn branches(repo_root: &Path) -> Option<Vec<GitBranch>> {
    let out = run_git(
        repo_root,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    Some(parse_branches(&out))
}

fn parse_branches(out: &[u8]) -> Vec<GitBranch> {
    String::from_utf8_lossy(out)
        .lines()
        .filter_map(|line| {
            if let Some(name) = line.strip_prefix("refs/heads/") {
                return Some(GitBranch {
                    name: name.to_string(),
                    remote: false,
                });
            }
            let name = line.strip_prefix("refs/remotes/")?;
            // `origin/HEAD` is an alias, not a branch.
            (!name.ends_with("/HEAD")).then(|| GitBranch {
                name: name.to_string(),
                remote: true,
            })
        })
        .collect()
}

/// Adds the unstaged changes under `paths` to the index, deletions and
/// untracked files included. Paths with nothing to stage are left out, so an
/// ignored or clean one is no error. Returns how many files moved.
pub fn stage(repo_root: &Path, paths: &[PathBuf]) -> Result<usize, String> {
    let changes = changes_for_write(repo_root)?;
    let pending: Vec<&GitChange> = changes
        .iter()
        .filter(|change| !change.staged && paths.iter().any(|p| change.path.starts_with(p)))
        .collect();
    let targets: Vec<PathBuf> = paths
        .iter()
        .filter(|p| pending.iter().any(|change| change.path.starts_with(p)))
        .cloned()
        .collect();
    run_git_paths(repo_root, &["add"], &targets)?;
    Ok(pending.len())
}

/// Takes the staged changes under `paths` out of the index again, keeping the
/// worktree as it is. A rename comes out whole, its original path included.
/// Paths with nothing staged are left out. Returns how many files moved.
pub fn unstage(repo_root: &Path, paths: &[PathBuf]) -> Result<usize, String> {
    let changes = changes_for_write(repo_root)?;
    let inside = |path: &Path| paths.iter().any(|p| path.starts_with(p));
    let staged: Vec<&GitChange> = changes
        .iter()
        .filter(|change| {
            change.staged
                && (inside(change.path.as_path())
                    || change.orig_path.as_deref().is_some_and(inside))
        })
        .collect();
    let mut targets: Vec<PathBuf> = paths
        .iter()
        .filter(|p| staged.iter().any(|change| change.path.starts_with(p)))
        .cloned()
        .collect();
    // Restoring only the new name would leave the old one staged as deleted.
    for change in staged.iter().filter(|c| c.kind == GitChangeKind::Renamed) {
        targets.push(change.path.clone());
        targets.extend(change.orig_path.clone());
    }
    targets.sort();
    targets.dedup();
    unstage_paths(repo_root, &targets)?;
    Ok(staged.len())
}

/// `git restore --staged` for exactly `paths`.
fn unstage_paths(repo_root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    if !has_head(repo_root) {
        // No commit yet: `restore --staged` has no HEAD to restore from.
        return run_git_paths(repo_root, &["rm", "--cached", "-r", "-q"], paths);
    }
    run_git_paths(repo_root, &["restore", "--staged"], paths)
}

/// Staged and unstaged changes, read right before a write. Unlike `worktree`
/// it hands back git's message when it fails.
fn changes_for_write(repo_root: &Path) -> Result<Vec<GitChange>, String> {
    let out = run_git_action(
        repo_root,
        &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
    )?;
    Ok(parse_changes(repo_root, &out))
}

/// Throws away the uncommitted changes of tracked `paths`: the worktree only,
/// or index and worktree when `staged`.
pub fn discard_tracked(repo_root: &Path, paths: &[PathBuf], staged: bool) -> Result<(), String> {
    if staged {
        run_git_paths(repo_root, &["restore", "--staged", "--worktree"], paths)
    } else {
        run_git_paths(repo_root, &["restore"], paths)
    }
}

/// Commits the index and returns the new commit's short hash.
pub fn commit(repo_root: &Path, message: &str, amend: bool) -> Result<String, String> {
    let mut args = vec!["commit", "-m", message];
    if amend {
        args.push("--amend");
    }
    run_git_action(repo_root, &args)?;
    let out = run_git_action(repo_root, &["rev-parse", "--short", "HEAD"])?;
    Ok(String::from_utf8_lossy(&out).trim().to_string())
}

/// Creates branch `name` at HEAD and switches to it. Git refuses names it
/// doesn't accept and ones that already exist.
pub fn create_branch(repo_root: &Path, name: &str) -> Result<String, String> {
    run_git_action(repo_root, &["switch", "-c", name])?;
    Ok(name.to_string())
}

/// Switches to a local branch, or to the local branch tracking a remote one
/// (`origin/x`), creating it when it doesn't exist yet. Returns the local
/// branch's name.
pub fn switch_branch(repo_root: &Path, name: &str, remote: bool) -> Result<String, String> {
    let local = if remote {
        name.split_once('/').map_or(name, |(_, branch)| branch)
    } else {
        name
    };
    let local_ref = format!("refs/heads/{local}");
    if !remote || run_git(repo_root, &["rev-parse", "--verify", "-q", &local_ref]).is_some() {
        run_git_action(repo_root, &["switch", local])?;
    } else {
        run_git_action(repo_root, &["switch", "--track", name])?;
    }
    Ok(local.to_string())
}

/// Throws away the uncommitted changes under `paths` (files or folders).
/// Tracked files go back to HEAD; files git doesn't track yet, staged
/// additions included, are left on disk and returned for the caller to trash.
/// Ignored files are never touched.
#[allow(clippy::disallowed_methods)] // reason: callers run it on the blocking pool
pub fn discard(repo_root: &Path, paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let changes = changes_for_write(repo_root)?;
    let under = |change: &&GitChange| paths.iter().any(|p| change.path.starts_with(p));
    let mut trash: Vec<PathBuf> = Vec::new();
    // A folder with nothing tracked or ignored in it goes to the trash whole;
    // otherwise its untracked files go one by one and `node_modules` stays.
    for path in paths {
        let untracked_inside = changes
            .iter()
            .any(|c| c.kind == GitChangeKind::Untracked && c.path.starts_with(path));
        let only_untracked = pathspec(repo_root, path).is_some_and(|spec| {
            let ls_files = |extra: &[&'static str]| {
                let mut args = vec!["--literal-pathspecs", "ls-files", "-z"];
                args.extend_from_slice(extra);
                args.extend(["--", spec.as_str()]);
                run_git(repo_root, &args).is_some_and(|out| out.is_empty())
            };
            ls_files(&[])
                && ls_files(&["--others", "--ignored", "--exclude-standard", "--directory"])
        });
        if untracked_inside && path.is_dir() && only_untracked {
            trash.push(path.clone());
        }
    }
    let mut additions = Vec::new();
    let mut both = Vec::new();
    let mut worktree = Vec::new();
    for change in changes.iter().filter(under) {
        if trash.iter().any(|t| change.path.starts_with(t)) {
            continue;
        }
        match (change.kind, change.staged) {
            (GitChangeKind::Untracked, _) => trash.push(change.path.clone()),
            // Not in HEAD: restoring would delete them for good.
            (GitChangeKind::Added | GitChangeKind::Renamed | GitChangeKind::Copied, _) => {
                additions.push(change.path.clone());
                trash.push(change.path.clone());
                // A rename also deleted its original: bring that back.
                if change.kind == GitChangeKind::Renamed {
                    both.extend(change.orig_path.clone());
                }
            }
            (GitChangeKind::Conflict, _) | (_, true) => both.push(change.path.clone()),
            (_, false) => worktree.push(change.path.clone()),
        }
    }
    worktree.retain(|p| !both.contains(p) && !additions.contains(p));
    both.retain(|p| !additions.contains(p));
    trash.sort();
    trash.dedup();
    if !additions.is_empty() {
        unstage_paths(repo_root, &additions)?;
    }
    if !both.is_empty() {
        discard_tracked(repo_root, &both, true)?;
    }
    if !worktree.is_empty() {
        discard_tracked(repo_root, &worktree, false)?;
    }
    Ok(trash)
}

/// Appends `paths` to the `.gitignore` at the repo root, creating it if
/// needed. Folders get a trailing `/`; lines already there are skipped.
/// Returns how many lines were added.
#[allow(clippy::disallowed_methods)] // reason: callers run it on the blocking pool
pub fn ignore(repo_root: &Path, paths: &[PathBuf]) -> Result<usize, String> {
    use std::io::Write as _;
    let file = repo_root.join(".gitignore");
    let existing = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.to_string()),
    };
    // `/build/` and `build/` both already cover the folder.
    let normalize = |line: &str| line.trim().trim_start_matches('/').to_string();
    let mut present: std::collections::HashSet<String> = existing.lines().map(normalize).collect();
    let newline = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut added = String::new();
    let mut count = 0;
    for path in paths {
        let Some(spec) = pathspec(repo_root, path).filter(|spec| spec != ".") else {
            continue;
        };
        let line = ignore_line(&spec, path.is_dir());
        if present.insert(normalize(&line)) {
            added.push_str(&line);
            added.push_str(newline);
            count += 1;
        }
    }
    if count == 0 {
        return Ok(0);
    }
    if !existing.is_empty() && !existing.ends_with('\n') {
        added.insert_str(0, newline);
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .and_then(|mut f| f.write_all(added.as_bytes()))
        .map_err(|err| err.to_string())?;
    Ok(count)
}

/// `.gitignore` line matching exactly one repo-relative path: anchored with a
/// leading `/`, glob characters escaped.
fn ignore_line(spec: &str, is_dir: bool) -> String {
    let mut line = String::from("/");
    for c in spec.chars() {
        if matches!(c, '*' | '?' | '[' | '\\') {
            line.push('\\');
        }
        line.push(c);
    }
    if is_dir {
        line.push('/');
    } else {
        // Git drops trailing spaces unless they are escaped.
        let trimmed = line.trim_end_matches(' ').len();
        let spaces = line.len() - trimmed;
        line.truncate(trimmed);
        line.push_str(&"\\ ".repeat(spaces));
    }
    line
}

/// `git fetch` from the default remote. `progress` gets the phase and
/// `(done, total)`; setting `cancel` stops it.
pub fn fetch(
    repo_root: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(&str, u64, u64),
) -> Result<(), String> {
    run_git_progress(repo_root, &["fetch", "--progress"], cancel, progress)
}

/// `git pull`, fast-forward only: never starts a merge. Runs as a fetch,
/// which `cancel` stops, then a fast-forward to the upstream, which it
/// doesn't: a killed checkout would leave `index.lock` behind. Only the
/// fast-forward holds up our other writes.
pub fn pull(
    repo_root: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(&str, u64, u64),
) -> Result<(), String> {
    fetch(repo_root, cancel, progress)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(String::new());
    }
    run_git_action(repo_root, &["merge", "--ff-only", "@{upstream}"])?;
    Ok(())
}

/// `git push` of the current branch. A branch without an upstream yet goes to
/// `origin` under its own name and tracks it from then on. `progress` and
/// `cancel` work as for `fetch`.
pub fn push(
    repo_root: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(&str, u64, u64),
) -> Result<(), String> {
    let has_upstream = run_git(
        repo_root,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
    .is_some();
    if has_upstream {
        run_git_progress(repo_root, &["push", "--progress"], cancel, progress)
    } else {
        run_git_progress(
            repo_root,
            &["push", "--progress", "--set-upstream", "origin", "HEAD"],
            cancel,
            progress,
        )
    }
}

/// `git clone <url> <dest>`. When it fails or is cancelled, a `dest` that
/// didn't exist before is removed again.
#[allow(clippy::disallowed_methods)] // reason: callers run it on the blocking pool
pub fn clone(
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(&str, u64, u64),
) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("{}: no parent folder to clone into", dest.display()))?;
    std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let existed = dest.exists();
    let dest_arg = dest.to_string_lossy();
    // `--`: a URL starting with `-` is not an option.
    let result = run_git_progress(
        parent,
        &["clone", "--progress", "--", url, &dest_arg],
        cancel,
        progress,
    );
    if result.is_err() && !existed {
        // A killed transport can still hold files for a moment.
        for _ in 0..3 {
            if !dest.exists() || std::fs::remove_dir_all(dest).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    result
}

/// Folder name `git clone` would pick for `url`: `repo` for
/// `https://host/owner/repo.git` or `git@host:owner/repo.git`.
pub fn clone_dir_name(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches(['/', '\\']);
    let url = url.strip_suffix(".git").unwrap_or(url);
    let name = url
        .rsplit(['/', '\\', ':'])
        .next()
        .filter(|name| !name.is_empty())?;
    Some(name.to_string())
}

/// URL of the `origin` remote.
pub fn remote_url(repo_root: &Path) -> Result<String, String> {
    let out = run_git_action(repo_root, &["remote", "get-url", "origin"])?;
    Ok(String::from_utf8_lossy(&out).trim().to_string())
}

/// Repo-relative, `/`-separated pathspec of `path`; `.` for the root itself.
fn pathspec(repo_root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(repo_root).ok()?;
    if relative.as_os_str().is_empty() {
        return Some(".".to_string());
    }
    Some(
        relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// `git --literal-pathspecs <args> -- <paths>`. Paths outside the repo are
/// skipped.
fn run_git_paths(repo_root: &Path, args: &[&str], paths: &[PathBuf]) -> Result<(), String> {
    let specs: Vec<String> = paths
        .iter()
        .filter_map(|path| pathspec(repo_root, path))
        .collect();
    // Windows caps a command line at 32K chars: long selections go in batches.
    for chunk in specs.chunks(64) {
        let mut full = vec!["--literal-pathspecs"];
        full.extend_from_slice(args);
        full.push("--");
        full.extend(chunk.iter().map(String::as_str));
        run_git_action(repo_root, &full)?;
    }
    Ok(())
}

/// `git -C <repo_root>` with no console window and no stdin.
fn git_command(repo_root: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command
        .arg("-C")
        .arg(repo_root)
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(target_os = "macos")]
    {
        // Apps started from Finder get a bare PATH without Homebrew's folders.
        let mut dirs = vec![
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ];
        dirs.extend(
            std::env::var_os("PATH")
                .iter()
                .flat_map(std::env::split_paths),
        );
        if let Ok(path) = std::env::join_paths(dirs) {
            command.env("PATH", path);
        }
    }
    command
}

/// Stdout of `git -C <repo_root> <args>`. `None` when git is missing or fails.
fn run_git(repo_root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = git_command(repo_root);
    command
        .args(args)
        // Never fight the user's own git for `index.lock`.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stderr(std::process::Stdio::null());
    let output = command.output().ok()?;
    output.status.success().then_some(output.stdout)
}

/// Stdout of a git command that changes the repo, or git's own message when
/// it fails. Writes take `index.lock`, so `GIT_OPTIONAL_LOCKS` stays unset.
fn run_git_action(repo_root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = git_command(repo_root);
    command
        .args(args)
        // Fail instead of waiting for a username on a console nobody sees.
        .env("GIT_TERMINAL_PROMPT", "0");
    let output = {
        let _guard = index_writes();
        command.output().map_err(|err| err.to_string())?
    };
    if output.status.success() {
        return Ok(output.stdout);
    }
    let message = error_message(&output.stderr, &output.stdout);
    if message.is_empty() {
        return Err(format!("git {}: {}", args.join(" "), output.status));
    }
    Err(message)
}

/// `git -C <dir> <args>` for the network commands: stderr is read as it
/// comes, `Receiving objects:  45% (450/1000)` going to `progress` as
/// `("Receiving objects", 450, 1000)`. Setting `cancel` kills git; the error
/// is then empty.
fn run_git_progress(
    dir: &Path,
    args: &[&str],
    cancel: &AtomicBool,
    mut progress: impl FnMut(&str, u64, u64),
) -> Result<(), String> {
    use std::io::Read as _;
    let mut command = git_command(dir);
    command
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().map_err(|err| err.to_string())?;
    let stderr = child.stderr.take().ok_or_else(|| args.join(" "))?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        // Git redraws progress with `\r`: both end a line.
        let mut line = Vec::new();
        for byte in std::io::BufReader::new(stderr).bytes() {
            let Ok(byte) = byte else { break };
            if byte == b'\r' || byte == b'\n' {
                if !line.is_empty() {
                    let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                    line.clear();
                }
            } else {
                line.push(byte);
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
    });
    let mut lines = Vec::new();
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(String::new());
        }
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(line) => match parse_progress(&line) {
                Some((phase, done, total)) => progress(phase, done, total),
                None => lines.push(line),
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            // Stderr closed: git is exiting.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break child.wait().map_err(|err| err.to_string())?;
            }
        }
    };
    if status.success() {
        return Ok(());
    }
    let message = progress_error(&lines);
    if message.is_empty() {
        return Err(format!("git {}: {status}", args.join(" ")));
    }
    Err(message)
}

/// `Receiving objects:  45% (450/1000), 1.20 MiB | 2.00 MiB/s` into
/// `("Receiving objects", 450, 1000)`. The server's own `remote:` counters are
/// left out so the bar doesn't jump between phases twice.
fn parse_progress(line: &str) -> Option<(&str, u64, u64)> {
    if line.starts_with("remote:") || !line.contains('%') {
        return None;
    }
    let (phase, rest) = line.split_once(':')?;
    let counts = rest.split_once('(')?.1.split_once(')')?.0;
    let (done, total) = counts.split_once('/')?;
    Some((
        phase.trim(),
        done.trim().parse().ok()?,
        total.trim().parse().ok()?,
    ))
}

/// The error lines of a failed network command: `fatal:`, `error:`, refs a
/// push had rejected (` ! [rejected] …`) and what the server said, without
/// the counters and `From …` lines around them.
fn progress_error(lines: &[String]) -> String {
    let chatter = |line: &&str| line.ends_with(", done.") || line.starts_with("remote: Total");
    let lines: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| !chatter(l))
        .collect();
    let important: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| {
            line.starts_with("fatal:")
                || line.starts_with("error:")
                || line.starts_with("remote:")
                || line.trim_start().starts_with("! [")
        })
        .collect();
    let shown = if important.is_empty() {
        lines
    } else {
        important
    };
    error_message(shown.join("\n").as_bytes(), b"")
}

/// What git said when it failed: stderr without the `hint:` lines, or stdout
/// when stderr is empty (`nothing to commit` goes there).
fn error_message(stderr: &[u8], stdout: &[u8]) -> String {
    let clean = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .lines()
            .filter(|line| !line.starts_with("hint:") && !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let message = clean(stderr);
    if message.is_empty() {
        clean(stdout)
    } else {
        message
    }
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
        assert_eq!(head.head, GitHeadKind::Branch("feature/git-chip".into()));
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
    fn parse_changes_splits_index_and_worktree() {
        let root = PathBuf::from("/repo");
        let out = b"# branch.oid abc\0# branch.head main\0\
1 MM N... 100644 100644 100644 a b src/both.rs\0\
1 .D N... 100644 100644 000000 a b gone.txt\0\
1 A. N... 000000 100644 100644 a b new.rs\0\
2 R. N... 100644 100644 100644 a b R100 renamed.rs\0old.rs\0\
? notes.txt\0! target/\0";
        let change = |path: &str, kind, staged| GitChange {
            path: root.join(path),
            kind,
            staged,
            orig_path: None,
        };
        assert_eq!(
            parse_changes(&root, out),
            vec![
                change("src/both.rs", GitChangeKind::Modified, true),
                change("src/both.rs", GitChangeKind::Modified, false),
                change("gone.txt", GitChangeKind::Deleted, false),
                change("new.rs", GitChangeKind::Added, true),
                GitChange {
                    orig_path: Some(root.join("old.rs")),
                    ..change("renamed.rs", GitChangeKind::Renamed, true)
                },
                change("notes.txt", GitChangeKind::Untracked, false),
            ]
        );
    }

    #[test]
    fn parse_branch_refs() {
        let out = b"refs/heads/main\nrefs/heads/feature/x\n\
refs/remotes/origin/HEAD\nrefs/remotes/origin/main\n";
        let branch = |name: &str, remote| GitBranch {
            name: name.into(),
            remote,
        };
        assert_eq!(
            parse_branches(out),
            vec![
                branch("main", false),
                branch("feature/x", false),
                branch("origin/main", true),
            ]
        );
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
    fn pathspec_is_relative_with_slashes() {
        let root = Path::new("/repo");
        assert_eq!(
            pathspec(root, &root.join("src").join("[1].rs")).as_deref(),
            Some("src/[1].rs")
        );
        assert_eq!(pathspec(root, root).as_deref(), Some("."));
        assert_eq!(pathspec(root, Path::new("/elsewhere/a.rs")), None);
    }

    #[test]
    fn error_message_drops_hints() {
        let stderr =
            b"error: Your local changes to the following files would be overwritten by checkout:\n\
\tsrc/main.rs\n\
Please commit your changes or stash them before you switch branches.\n\
Aborting\n";
        assert_eq!(
            error_message(stderr, b""),
            "error: Your local changes to the following files would be overwritten by checkout:\n\
\tsrc/main.rs\n\
Please commit your changes or stash them before you switch branches.\n\
Aborting"
        );
        let hinted = b"fatal: Not possible to fast-forward, aborting.\n\
hint: Diverging branches can't be fast-forwarded.\n";
        assert_eq!(
            error_message(hinted, b""),
            "fatal: Not possible to fast-forward, aborting."
        );
        let clean = b"On branch main\nnothing to commit, working tree clean\n";
        assert_eq!(
            error_message(b"", clean),
            "On branch main\nnothing to commit, working tree clean"
        );
        assert_eq!(error_message(b"", b""), "");
    }

    #[test]
    fn parse_progress_lines() {
        assert_eq!(
            parse_progress("Receiving objects:  45% (450/1000), 1.20 MiB | 2.00 MiB/s"),
            Some(("Receiving objects", 450, 1000))
        );
        assert_eq!(
            parse_progress("Resolving deltas: 100% (12/12), done."),
            Some(("Resolving deltas", 12, 12))
        );
        assert_eq!(
            parse_progress("remote: Counting objects: 100% (5/5), done."),
            None
        );
        assert_eq!(parse_progress("Cloning into 'repo'..."), None);
    }

    #[test]
    fn progress_error_keeps_fatal_lines() {
        let lines: Vec<String> = [
            "remote: Enumerating objects: 5, done.",
            "From github.com:owner/repo",
            "   a1b2c3d..e4f5a6b  main       -> origin/main",
            "fatal: Not possible to fast-forward, aborting.",
            "hint: Diverging branches can't be fast-forwarded.",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            progress_error(&lines),
            "fatal: Not possible to fast-forward, aborting."
        );
        let lines: Vec<String> = [
            "Cloning into 'repo'...",
            "remote: Repository not found.",
            "fatal: repository 'https://github.com/owner/repo.git/' not found",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            progress_error(&lines),
            "remote: Repository not found.\n\
fatal: repository 'https://github.com/owner/repo.git/' not found"
        );
        let lines: Vec<String> = [
            "To github.com:owner/repo.git",
            " ! [rejected]        main -> main (fetch first)",
            "error: failed to push some refs to 'github.com:owner/repo.git'",
            "hint: Updates were rejected because the remote contains work that you do not",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            progress_error(&lines),
            " ! [rejected]        main -> main (fetch first)\n\
error: failed to push some refs to 'github.com:owner/repo.git'"
        );
    }

    #[test]
    fn clone_dir_names() {
        assert_eq!(
            clone_dir_name("https://github.com/owner/repo.git").as_deref(),
            Some("repo")
        );
        assert_eq!(
            clone_dir_name("git@github.com:owner/repo.git").as_deref(),
            Some("repo")
        );
        assert_eq!(
            clone_dir_name(" https://host/x/project/ ").as_deref(),
            Some("project")
        );
        assert_eq!(clone_dir_name(r"C:\src\proj\").as_deref(), Some("proj"));
        assert_eq!(clone_dir_name(""), None);
    }

    #[test]
    fn ignore_lines_are_anchored_and_escaped() {
        assert_eq!(ignore_line("target", true), "/target/");
        assert_eq!(ignore_line("src/a[1]*.txt", false), r"/src/a\[1]\*.txt");
        assert_eq!(ignore_line("notes ", false), r"/notes\ ");
    }

    #[test]
    fn ignore_appends_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(root.join(".gitignore"), "build/").unwrap();
        let paths = [root.join("build"), root.join("a.log"), root.join("a.log")];
        assert_eq!(ignore(root, &paths).unwrap(), 1);
        assert_eq!(
            std::fs::read_to_string(root.join(".gitignore")).unwrap(),
            "build/\n/a.log\n"
        );
        assert_eq!(ignore(root, &paths).unwrap(), 0);
    }

    #[test]
    fn parse_rejects_garbage() {
        assert_eq!(parse_head("hello"), None);
        assert_eq!(parse_head("ref: "), None);
    }
}
