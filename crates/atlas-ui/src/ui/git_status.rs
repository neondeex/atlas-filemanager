//! Name colors for git file statuses. Fixed hues per status, with a darker
//! set on light themes so they stay readable; unchanged files keep the
//! theme's text color.

use atlas_model::git::{GitFileStatus, GitStatusMap};
use gpui::{rgb, rgb_to_hsla, Hsla};
use std::path::Path;

fn status_color(status: GitFileStatus, dark: bool) -> Hsla {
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
