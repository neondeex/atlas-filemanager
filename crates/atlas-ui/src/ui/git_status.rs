//! Name colors and labels for git file statuses. Fixed hues per status, with
//! a darker set on light themes so they stay readable; unchanged files keep
//! the theme's text color.

use atlas_model::git::{GitChangeKind, GitFileStatus, GitHead, GitHeadKind, GitStatusMap};
use gpui::{rgb, rgb_to_hsla, Hsla};
use std::path::Path;

/// Branch name, or the short hash marked as detached.
pub(crate) fn head_label(head: &GitHead) -> String {
    match &head.head {
        GitHeadKind::Branch(name) => name.clone(),
        GitHeadKind::Detached(sha) => rust_i18n::t!("git_detached", sha = sha).into_owned(),
    }
}

pub(crate) fn status_color(status: GitFileStatus, dark: bool) -> Hsla {
    rgb_to_hsla(rgb(if dark {
        match status {
            GitFileStatus::Modified => 0xE2B340,
            GitFileStatus::Added => 0x4CAF75,
            GitFileStatus::Untracked => 0x80CFA9,
            GitFileStatus::Renamed => 0x64B5F6,
            GitFileStatus::Copied => 0x4DB6AC,
            GitFileStatus::Conflict => 0xEF5350,
            GitFileStatus::TypeChanged => 0xB39DDB,
            GitFileStatus::Ignored => 0x757575,
        }
    } else {
        match status {
            GitFileStatus::Modified => 0x9A6700,
            GitFileStatus::Added => 0x1A7F37,
            GitFileStatus::Untracked => 0x2E7D5B,
            GitFileStatus::Renamed => 0x0969DA,
            GitFileStatus::Copied => 0x00796B,
            GitFileStatus::Conflict => 0xCF222E,
            GitFileStatus::TypeChanged => 0x7E57C2,
            GitFileStatus::Ignored => 0x8C8C8C,
        }
    }))
}

/// `fallback` when the path is clean or outside the repo.
pub(crate) fn name_color(
    status: Option<&GitStatusMap>,
    path: &Path,
    fallback: Hsla,
    dark: bool,
) -> Hsla {
    status
        .and_then(|map| map.get(path))
        .map_or(fallback, |status| status_color(status, dark))
}

/// One-letter status code, as editors show it beside a file name: `U` for
/// untracked and `!` for a conflict, unlike `git status --short`.
pub(crate) fn status_letter(status: GitFileStatus) -> &'static str {
    match status {
        GitFileStatus::Modified => "M",
        GitFileStatus::Added => "A",
        GitFileStatus::Untracked => "U",
        GitFileStatus::Renamed => "R",
        GitFileStatus::Copied => "C",
        GitFileStatus::Conflict => "!",
        GitFileStatus::TypeChanged => "T",
        GitFileStatus::Ignored => "I",
    }
}

/// Color of deleted files and removed diff lines. Deleted files have no
/// name color of their own; they share the conflict red.
pub(crate) fn deleted_color(dark: bool) -> Hsla {
    status_color(GitFileStatus::Conflict, dark)
}

/// Letter and color of a row in the Git window.
pub(crate) fn change_badge(kind: GitChangeKind, dark: bool) -> (&'static str, Hsla) {
    let status = match kind {
        GitChangeKind::Modified => GitFileStatus::Modified,
        GitChangeKind::Added => GitFileStatus::Added,
        GitChangeKind::Deleted => return ("D", deleted_color(dark)),
        GitChangeKind::Renamed => GitFileStatus::Renamed,
        GitChangeKind::Copied => GitFileStatus::Copied,
        GitChangeKind::TypeChanged => GitFileStatus::TypeChanged,
        GitChangeKind::Untracked => GitFileStatus::Untracked,
        GitChangeKind::Conflict => GitFileStatus::Conflict,
    };
    (status_letter(status), status_color(status, dark))
}

/// Localized status name for the inspector's Details.
pub(crate) fn status_label(status: GitFileStatus) -> String {
    match status {
        GitFileStatus::Modified => rust_i18n::t!("git_status_modified"),
        GitFileStatus::Added => rust_i18n::t!("git_status_added"),
        GitFileStatus::Untracked => rust_i18n::t!("git_status_untracked"),
        GitFileStatus::Renamed => rust_i18n::t!("git_status_renamed"),
        GitFileStatus::Copied => rust_i18n::t!("git_status_copied"),
        GitFileStatus::Conflict => rust_i18n::t!("git_status_conflict"),
        GitFileStatus::TypeChanged => rust_i18n::t!("git_status_type_changed"),
        GitFileStatus::Ignored => rust_i18n::t!("git_status_ignored"),
    }
    .into_owned()
}
