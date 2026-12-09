//! Name colors for git file statuses. Fixed hues so they read the same on
//! every theme; unchanged files keep the theme's text color.

use atlas_model::git::{GitFileStatus, GitStatusMap};
use gpui::{rgb, rgb_to_hsla, Hsla};
use std::path::Path;

fn status_color(status: GitFileStatus) -> Hsla {
    rgb_to_hsla(rgb(match status {
        GitFileStatus::Modified => 0xE2B340,
        GitFileStatus::Added => 0x4CAF75,
        GitFileStatus::Untracked => 0x80CFA9,
        GitFileStatus::Renamed => 0x64B5F6,
        GitFileStatus::Copied => 0x4DB6AC,
        GitFileStatus::Conflict => 0xEF5350,
        GitFileStatus::TypeChanged => 0xB39DDB,
        GitFileStatus::Ignored => 0x757575,
    }))
}

/// `fallback` when the path is clean or outside the repo.
pub(crate) fn name_color(status: Option<&GitStatusMap>, path: &Path, fallback: Hsla) -> Hsla {
    status
        .and_then(|map| map.get(path))
        .map_or(fallback, status_color)
}
