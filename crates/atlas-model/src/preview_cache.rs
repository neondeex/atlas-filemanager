use crate::app_state::FsChange;
use crate::file_entry::FileKind;
use crate::layout_tree::TileId;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::SystemTime;

pub const MULTI_PREVIEW_LIMIT: usize = 12;
pub const DIR_PREVIEW_LIMIT: usize = 200;

#[derive(Debug, Clone)]
pub struct DirPreviewEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: Option<u64>,
    #[allow(dead_code)] // reason: directory preview UI keeps this variant available
    pub extension: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PreviewResult {
    Text {
        /// Syntax-highlighted spans as `([r, g, b, a], text)`; alpha `0` means
        /// "use the default foreground" (line breaks). UI converts to its color type.
        lines: Vec<([u8; 4], String)>,
        /// Raw file contents (for the "Copiar" button). Same bytes that were highlighted.
        text: String,
    },
    Markdown {
        /// Parsed block structure (headings, paragraphs, lists, code, quotes, rules).
        /// Produced in `atlas-core` via pulldown-cmark; the model stays renderer-neutral.
        blocks: Vec<MarkdownBlock>,
        /// Raw markdown source (for the "Copiar" button).
        source: String,
        #[allow(dead_code)] // reason: markdown asset resolution keeps this data available
        base_uri: String,
    },
    Image {
        rgba: Vec<u8>,
        width: usize,
        height: usize,
        original_width: usize,
        original_height: usize,
        exif: Vec<(String, String)>,
    },
    Pdf {
        rgba: Vec<u8>,
        width: usize,
        height: usize,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
        truncated: bool,
    },
    Document {
        title: String,
        blocks: Vec<String>,
        truncated: bool,
    },
    Presentation {
        slides: Vec<SlidePreview>,
        truncated: bool,
    },
    Audio {
        title: Option<String>,
        artist: Option<String>,
        album: Option<String>,
        duration_secs: u64,
        bitrate: Option<u32>,
        /// Embedded cover art, decoded to a small RGBA thumbnail (if present).
        cover: Option<ImageData>,
    },
    Dir {
        /// First `DIR_PREVIEW_LIMIT` entries, dirs sorted before files.
        entries: Vec<DirPreviewEntry>,
        /// Actual total (may exceed `entries.len()`).
        total_count: usize,
        total_size: u64,
    },
    Binary {
        size: u64,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub struct SlidePreview {
    pub title: String,
    pub body: Vec<String>,
}

/// One inline run inside a markdown block. Styling is neutral; the UI maps each to a
/// styled element.
#[derive(Debug, Clone)]
pub enum MdSpan {
    Text(String),
    Code(String),
    Strong(String),
    Emphasis(String),
    Link { text: String, url: String },
}

/// One block-level markdown element. `Code.lines` reuses the syntect span format from
/// `PreviewResult::Text` (`([r,g,b,a], token)` with `"\n"` separators).
#[derive(Debug, Clone)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        spans: Vec<MdSpan>,
    },
    Paragraph {
        spans: Vec<MdSpan>,
    },
    Code {
        lang: String,
        lines: Vec<([u8; 4], String)>,
    },
    ListItem {
        ordered: bool,
        depth: u8,
        spans: Vec<MdSpan>,
    },
    Quote {
        spans: Vec<MdSpan>,
    },
    Rule,
}

pub fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tiff" | "tif" | "svg"
    )
}

/// 3D model formats previewed by the built-in software renderer.
pub fn is_model_ext(ext: &str) -> bool {
    matches!(ext, "glb" | "gltf" | "fbx" | "obj" | "stl")
}

pub fn is_audio_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mp3" | "flac" | "m4a" | "ogg" | "opus" | "wav" | "aac" | "aiff" | "wv" | "ape"
    )
}

pub fn is_video_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mp4"
            | "mkv"
            | "mov"
            | "webm"
            | "avi"
            | "flv"
            | "wmv"
            | "m4v"
            | "mpeg"
            | "mpg"
            | "3gp"
            | "ts"
            | "mts"
            | "m2ts"
            | "vob"
            | "asf"
    )
}

/// Framework-neutral decoded image: tightly-packed RGBA8 plus dimensions. The UI
/// layer uploads this to a GPU texture and caches the handle on its own side, so
/// `state` never holds a renderer texture handle.
#[derive(Clone, Debug)]
pub struct ImageData {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MultiPreviewKey {
    pub fingerprint: u64,
    pub selected_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PreviewRequest {
    Single(PathBuf),
    /// Preview for a file entry inside an archive.
    ArchiveSingle {
        archive: PathBuf,
        inner: PathBuf,
    },
    Multiple {
        key: MultiPreviewKey,
        paths: Vec<PathBuf>,
    },
}

pub struct MultiPreviewState {
    pub key: MultiPreviewKey,
    pub paths: Vec<PathBuf>,
    /// Decoded thumbnails, in arrival order. The UI uploads these to textures.
    pub images: Vec<(PathBuf, ImageData)>,
}

#[derive(Default)]
pub struct PreviewState {
    pub paths: HashMap<TileId, PathBuf>,
    pub results: HashMap<TileId, PreviewResult>,
    /// Path each entry in `results` was produced for. It lags behind `paths`
    /// while the next preview loads, so the previous one stays on screen.
    pub result_paths: HashMap<TileId, PathBuf>,
    pub multi: HashMap<TileId, MultiPreviewState>,
    pub metadata: HashMap<TileId, (PathBuf, Vec<(String, String)>)>,
    /// Counts delivered results, so a reload that only changes the content of a
    /// result still reads as a change.
    pub revision: u64,
    /// Tabs whose file changed on disk after its preview was requested.
    changed: HashSet<TileId>,
    /// Tabs waiting for a requested preview.
    loading: HashSet<TileId>,
    /// Size and modified time last reported for each tab's file.
    stamps: HashMap<TileId, (Option<u64>, Option<SystemTime>)>,
}

impl PreviewState {
    /// Record that `path` is being loaded for `tab`.
    pub fn begin_load(&mut self, tab: TileId, path: PathBuf) {
        self.changed.remove(&tab);
        self.loading.insert(tab);
        if self.paths.get(&tab) != Some(&path) {
            self.stamps.remove(&tab);
            self.paths.insert(tab, path);
        }
    }

    /// Store the preview of `path`, which must still be the requested one.
    pub fn finish_load(&mut self, tab: TileId, path: PathBuf, result: PreviewResult) {
        self.loading.remove(&tab);
        self.revision = self.revision.wrapping_add(1);
        self.results.insert(tab, result);
        self.result_paths.insert(tab, path);
    }

    /// Record the size and modified time of the file just loaded for `tab`, so
    /// the first watcher event that reports that same state — the preview read
    /// itself, or a change that leaves size and time alone such as a
    /// permissions-only change — is not treated as a reason to reload.
    pub fn set_load_stamp(&mut self, tab: TileId, size: Option<u64>, modified: Option<SystemTime>) {
        self.stamps.insert(tab, (size, modified));
    }

    /// Note which previewed files were written to or replaced on disk.
    pub fn note_fs_changes(&mut self, changes: &[FsChange]) {
        for (tab, path) in &self.paths {
            for change in changes {
                match change {
                    FsChange::Upsert(entry) | FsChange::Rename { entry, .. } => {
                        if entry.kind() == FileKind::Dir || entry.path() != *path {
                            continue;
                        }
                        // Reading the file for its preview can raise an event as
                        // well, so an unchanged size and time is ignored. A
                        // rename onto the path is a different file even then, so
                        // it always reloads.
                        let stamp = (entry.size(), entry.modified);
                        let replaced = matches!(change, FsChange::Rename { .. });
                        if self.stamps.insert(*tab, stamp) != Some(stamp) || replaced {
                            self.changed.insert(*tab);
                        }
                    }
                    // The previewed file was removed. Forget its size and time
                    // so a file created again at the same path counts as new,
                    // even when they happen to match (a delete/create pair can
                    // arrive as Remove then Upsert in one watcher batch).
                    FsChange::Remove(removed) if removed == path => {
                        self.stamps.remove(tab);
                    }
                    FsChange::Remove(_) => {}
                }
            }
        }
    }

    /// The file of `tab` changed on disk and no load is under way that would
    /// already show the change.
    pub fn needs_reload(&self, tab: TileId) -> bool {
        self.changed.contains(&tab) && !self.loading.contains(&tab)
    }

    pub fn clear(&mut self, tab: TileId) {
        self.paths.remove(&tab);
        self.results.remove(&tab);
        self.result_paths.remove(&tab);
        self.multi.remove(&tab);
        self.metadata.remove(&tab);
        self.changed.remove(&tab);
        self.loading.remove(&tab);
        self.stamps.remove(&tab);
    }

    pub fn clear_all(&mut self) {
        self.paths.clear();
        self.results.clear();
        self.multi.clear();
        self.metadata.clear();
        self.changed.clear();
        self.loading.clear();
        self.stamps.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_entry::{FileEntry, FileEntryData};
    use std::time::{Duration, UNIX_EPOCH};

    const TAB: TileId = TileId(1);

    fn entry(path: &str, kind: FileKind, size: u64, second: u64) -> FileEntry {
        FileEntry::from(FileEntryData {
            name: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
            kind,
            size: Some(size),
            modified: Some(UNIX_EPOCH + Duration::from_secs(second)),
            _is_hidden: false,
            _is_symlink: false,
            archive_root: None,
            recycle_info: None,
        })
    }

    fn written(path: &str, size: u64, second: u64) -> [FsChange; 1] {
        [FsChange::Upsert(entry(path, FileKind::File, size, second))]
    }

    fn text(text: &str) -> PreviewResult {
        PreviewResult::Text {
            lines: Vec::new(),
            text: text.into(),
        }
    }

    fn showing(path: &str) -> PreviewState {
        let mut preview = PreviewState::default();
        preview.begin_load(TAB, path.into());
        preview.finish_load(TAB, path.into(), text("old"));
        preview
    }

    #[test]
    fn only_a_change_to_the_previewed_file_asks_for_a_reload() {
        let mut preview = showing("/d/a.txt");
        assert!(!preview.needs_reload(TAB));
        preview.note_fs_changes(&written("/d/b.txt", 5, 1));
        assert!(!preview.needs_reload(TAB));
        preview.note_fs_changes(&written("/d/a.txt", 5, 1));
        assert!(preview.needs_reload(TAB));
        preview.clear(TAB);
        assert!(!preview.needs_reload(TAB));
    }

    #[test]
    fn a_file_replaced_by_a_rename_asks_for_a_reload() {
        let mut preview = showing("/d/a.txt");
        preview.note_fs_changes(&[FsChange::Rename {
            from: "/d/a.txt.tmp".into(),
            entry: entry("/d/a.txt", FileKind::File, 5, 1),
        }]);
        assert!(preview.needs_reload(TAB));
    }

    #[test]
    fn a_change_during_a_reload_waits_for_it_and_then_asks_again() {
        let mut preview = showing("/d/a.log");
        let shown = preview.revision;
        preview.note_fs_changes(&written("/d/a.log", 5, 1));
        preview.begin_load(TAB, "/d/a.log".into());
        assert!(!preview.needs_reload(TAB));
        preview.note_fs_changes(&written("/d/a.log", 9, 2));
        assert!(!preview.needs_reload(TAB));
        preview.finish_load(TAB, "/d/a.log".into(), text("new"));
        assert!(preview.needs_reload(TAB));
        assert_ne!(preview.revision, shown);
    }

    #[test]
    fn an_event_that_reports_the_same_file_state_does_not_reload_again() {
        // Reading a file for its preview can itself raise an event.
        let mut preview = showing("/d/a.txt");
        preview.note_fs_changes(&written("/d/a.txt", 5, 1));
        preview.begin_load(TAB, "/d/a.txt".into());
        preview.finish_load(TAB, "/d/a.txt".into(), text("new"));
        preview.note_fs_changes(&written("/d/a.txt", 5, 1));
        assert!(!preview.needs_reload(TAB));
    }

    #[test]
    fn a_rename_onto_the_file_reloads_even_with_the_same_size_and_time() {
        // A different file moved onto the path is new content, even when its
        // size and modified time happen to match what is shown.
        let mut preview = showing("/d/a.txt");
        preview.note_fs_changes(&written("/d/a.txt", 5, 1));
        preview.begin_load(TAB, "/d/a.txt".into());
        preview.finish_load(TAB, "/d/a.txt".into(), text("new"));
        assert!(!preview.needs_reload(TAB));
        preview.note_fs_changes(&[FsChange::Rename {
            from: "/d/b.txt".into(),
            entry: entry("/d/a.txt", FileKind::File, 5, 1),
        }]);
        assert!(preview.needs_reload(TAB));
    }

    #[test]
    fn a_recorded_load_stamp_suppresses_an_identical_first_event() {
        // After a load, the first event that reports the file's loaded state —
        // the preview read itself, or a permissions-only change that leaves size
        // and time alone — should not ask for a reload; a real change still does.
        let mut preview = showing("/d/a.txt");
        preview.set_load_stamp(TAB, Some(5), Some(UNIX_EPOCH + Duration::from_secs(1)));
        preview.note_fs_changes(&written("/d/a.txt", 5, 1));
        assert!(!preview.needs_reload(TAB));
        preview.note_fs_changes(&written("/d/a.txt", 9, 2));
        assert!(preview.needs_reload(TAB));
    }

    #[test]
    fn a_folder_keeps_its_preview_while_files_inside_change() {
        let mut preview = showing("/d/sub");
        preview.note_fs_changes(&[FsChange::Upsert(entry("/d/sub", FileKind::Dir, 0, 1))]);
        assert!(!preview.needs_reload(TAB));
    }

    #[test]
    fn a_file_created_again_after_removal_reloads_even_with_the_same_size_and_time() {
        // A delete followed by a create at the same path is new content, even
        // when the new file's size and modified time happen to match what is
        // shown. The watcher can report this as Remove then Upsert in one batch.
        let mut preview = showing("/d/a.txt");
        preview.note_fs_changes(&written("/d/a.txt", 5, 1));
        preview.begin_load(TAB, "/d/a.txt".into());
        preview.finish_load(TAB, "/d/a.txt".into(), text("new"));
        assert!(!preview.needs_reload(TAB));
        preview.note_fs_changes(&[
            FsChange::Remove("/d/a.txt".into()),
            FsChange::Upsert(entry("/d/a.txt", FileKind::File, 5, 1)),
        ]);
        assert!(preview.needs_reload(TAB));
    }
}
