//! The Git window: unstaged and staged changes beside the diff of the selected
//! file, with the commit message below, like `git gui`. Opened from the branch
//! chip, the palette or the context menu; part of the `GitOverlay` family.
//!
//! Staging runs `git add` / `git restore --staged`: the rows move right away
//! and the rescan after git finishes has the last word.
#![allow(clippy::too_many_lines)] // reason: cohesive overlay kept whole

use super::git_actions::{button, field_label, repo_relative, ButtonKind, Colors, GitOverlay};
use crate::app::App;
use crate::input::action::Action;
use crate::ui::icons::{icon, AtlasIcon};
use atlas_model::app_state::BgResult;
use atlas_model::git::{GitChangeKind, GitFileStatus, GitWorktree};
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::{div, px, AnyElement, Context, KeyDownEvent, MouseButton, SharedString, Window};
use gpui_component::{h_flex, v_flex};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Diff lines rendered before the rest is summarized.
const DIFF_MAX_LINES: usize = 1500;
/// Width of the file lists column.
const LISTS_W: f32 = 340.;

pub(crate) struct GitChangesView {
    pub(super) repo_root: PathBuf,
    /// Branch or detached hash; read again with every scan.
    branch: String,
    /// `↑2 ↓1` against the upstream, when there is one.
    upstream: Option<String>,
    /// Message of the last commit: what Amend starts from.
    last_message: Option<String>,
    /// `None` while `git status` runs.
    rows: Option<Vec<ChangeRow>>,
    /// Selected row: path and side (`true` = staged).
    selected: Option<(PathBuf, bool)>,
    /// Diff of the selection: file, side git read it from, text (`None` while loading).
    diff: Option<(PathBuf, bool, Option<String>)>,
    amend: bool,
    /// `git commit` is running: the button waits for it.
    pub(super) committing: bool,
}

struct ChangeRow {
    path: PathBuf,
    kind: GitChangeKind,
    staged: bool,
    /// Side git reported the row on; the diff is read from there.
    git_staged: bool,
    /// Path before the rename or copy.
    orig_path: Option<PathBuf>,
}

impl GitChangesView {
    fn rows_on(&self, staged: bool) -> Vec<&ChangeRow> {
        self.rows
            .iter()
            .flatten()
            .filter(|row| row.staged == staged)
            .collect()
    }

    /// Selectable rows in display order: unstaged, then staged.
    fn ordered(&self) -> Vec<(PathBuf, bool)> {
        [false, true]
            .into_iter()
            .flat_map(|staged| {
                self.rows_on(staged)
                    .into_iter()
                    .map(move |row| (row.path.clone(), staged))
            })
            .collect()
    }

    /// Paths of the rows of `path` (all rows when `None`) that are not on the
    /// `to_staged` side yet.
    fn paths_to_move(&self, path: Option<&Path>, to_staged: bool) -> Vec<PathBuf> {
        self.rows
            .iter()
            .flatten()
            .filter(|row| row.staged != to_staged && path.is_none_or(|p| row.path == p))
            .map(|row| row.path.clone())
            .collect()
    }

    /// Move the rows of `path` (all rows when `None`) to the staged or
    /// unstaged side. A partly staged file merges into one row.
    fn move_rows(&mut self, path: Option<&Path>, to_staged: bool) {
        let Some(rows) = self.rows.as_mut() else {
            return;
        };
        for row in rows.iter_mut() {
            if path.is_none_or(|p| row.path == p) {
                row.staged = to_staged;
            }
        }
        let mut seen = HashSet::new();
        rows.retain(|row| seen.insert((row.path.clone(), row.staged)));
        if let Some((selected, side)) = self.selected.as_mut() {
            if path.is_none_or(|p| *selected == p) {
                *side = to_staged;
            }
        }
    }

    pub(super) fn commit_action(&self, message: String) -> Option<Action> {
        let staged = self.rows.iter().flatten().any(|row| row.staged);
        (!self.committing && !message.is_empty() && (self.amend || staged)).then(|| {
            Action::GitCommit {
                message,
                amend: self.amend,
            }
        })
    }
}

/// `+`/`-` lines tinted, hunk headers in the accent; the `diff`/`index`/
/// `---`/`+++` preamble is left out.
fn diff_lines(text: &str, c: Colors, dark: bool) -> Vec<AnyElement> {
    let added = crate::ui::git_status::status_color(GitFileStatus::Added, dark);
    let removed = crate::ui::git_status::deleted_color(dark);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            !(line.starts_with("diff --git")
                || line.starts_with("index ")
                || line.starts_with("--- ")
                || line.starts_with("+++ "))
        })
        .collect();
    let mut out: Vec<AnyElement> = lines
        .iter()
        .take(DIFF_MAX_LINES)
        .map(|line| {
            let shown = if line.is_empty() {
                " ".to_string()
            } else {
                line.replace('\t', "    ")
            };
            let row = div().px_2().whitespace_nowrap().child(shown);
            let row = if line.starts_with("@@") {
                row.text_color(c.accent).bg(c.accent.opacity(0.08))
            } else if line.starts_with('+') {
                row.bg(added.opacity(0.14))
            } else if line.starts_with('-') {
                row.bg(removed.opacity(0.14))
            } else if line.starts_with('\\') || !line.starts_with(' ') {
                // "\ No newline at end of file", "new file mode", "Binary files…"
                row.text_color(c.muted)
            } else {
                row
            };
            row.into_any_element()
        })
        .collect();
    if lines.len() > DIFF_MAX_LINES {
        out.push(
            div()
                .px_2()
                .pt_1()
                .text_color(c.muted)
                .child(
                    rust_i18n::t!("git_diff_more", count = lines.len() - DIFF_MAX_LINES)
                        .to_string(),
                )
                .into_any_element(),
        );
    }
    out
}

fn centered_note(text: String, c: Colors) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(c.muted)
        .child(text)
        .into_any_element()
}

/// Small text button for the window's header and list headers.
fn header_button(
    id: &'static str,
    glyph: Option<AtlasIcon>,
    label: String,
    c: Colors,
) -> gpui::Stateful<gpui::Div> {
    h_flex()
        .id(id)
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .hover(move |h| h.bg(c.border.opacity(0.6)))
        .children(glyph.map(|g| icon(g, 12.0, c.muted)))
        .child(label)
}

impl App {
    pub(super) fn open_git_changes(&mut self) {
        let Some(head) = self.focused_git_head() else {
            return;
        };
        // What the pane knows already, until the window's own scan arrives.
        let upstream = self
            .focused_git_status(&head.repo_root)
            .and_then(|status| status.upstream.as_ref().and_then(|u| u.label()));
        self.open_git_overlay(GitOverlay::Changes(Box::new(GitChangesView {
            branch: crate::ui::git_status::head_label(&head),
            repo_root: head.repo_root,
            upstream,
            last_message: None,
            rows: None,
            selected: None,
            diff: None,
            amend: false,
            committing: false,
        })));
        self.rescan_git_changes();
    }

    /// Read the changes again from scratch.
    fn rescan_git_changes(&mut self) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() else {
            return;
        };
        view.rows = None;
        view.diff = None;
        let repo_root = view.repo_root.clone();
        self.refresh_git_changes(&repo_root);
    }

    /// Read the changes again after a write to `repo_root`, a save inside it
    /// or the app coming back to the front; the rows on screen stay until the
    /// new ones arrive.
    pub(crate) fn refresh_git_changes(&mut self, repo_root: &Path) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_ref() else {
            return;
        };
        if view.repo_root != repo_root {
            return;
        }
        let repo_root = repo_root.to_path_buf();
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let worktree = atlas_core::fs::git::worktree(&repo_root);
            let _ = tx.send(BgResult::GitChanges {
                repo_root,
                worktree,
            });
        });
    }

    /// `refresh_git_changes` for whatever repository the open window shows.
    pub(crate) fn refresh_open_git_changes(&mut self) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_ref() else {
            return;
        };
        let repo_root = view.repo_root.clone();
        self.refresh_git_changes(&repo_root);
    }

    /// Changes arrived; dropped when the window closed or moved on.
    pub(crate) fn git_changes_loaded(&mut self, root: &Path, worktree: Option<GitWorktree>) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() else {
            return;
        };
        if view.repo_root != root {
            return;
        }
        // Git failed: an empty window, the header as it was.
        let worktree = worktree.unwrap_or_default();
        if let Some(head) = &worktree.head {
            view.branch = crate::ui::git_status::head_label(head);
            view.upstream = worktree.upstream.as_ref().and_then(|u| u.label());
        }
        view.last_message = worktree.last_message;
        view.rows = Some(
            worktree
                .changes
                .into_iter()
                .map(|change| ChangeRow {
                    path: change.path,
                    kind: change.kind,
                    staged: change.staged,
                    git_staged: change.staged,
                    orig_path: change.orig_path,
                })
                .collect(),
        );
        // Keep the selection across a rescan; start on the first row otherwise.
        let ordered = view.ordered();
        let kept = view.selected.take().filter(|s| ordered.contains(s));
        view.selected = kept.or_else(|| ordered.into_iter().next());
        // The file may have changed under the same selection.
        self.request_git_diff(true);
    }

    pub(crate) fn git_diff_loaded(
        &mut self,
        root: &Path,
        path: &Path,
        staged: bool,
        diff: Option<String>,
    ) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() else {
            return;
        };
        if view.repo_root != root {
            return;
        }
        if let Some((shown, side, text)) = view.diff.as_mut() {
            if shown.as_path() == path && *side == staged {
                *text = Some(diff.unwrap_or_default());
            }
        }
    }

    /// Load the diff of the selected row unless it is already shown. `reload`
    /// reads it again anyway, keeping the old text up meanwhile.
    fn request_git_diff(&mut self, reload: bool) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() else {
            return;
        };
        let Some((path, side)) = view.selected.clone() else {
            view.diff = None;
            return;
        };
        let Some((git_staged, untracked, renamed_from)) = view
            .rows
            .iter()
            .flatten()
            .find(|row| row.path == path && row.staged == side)
            .map(|row| {
                let renamed_from = row
                    .orig_path
                    .clone()
                    .filter(|_| row.kind == GitChangeKind::Renamed);
                (
                    row.git_staged,
                    row.kind == GitChangeKind::Untracked,
                    renamed_from,
                )
            })
        else {
            view.diff = None;
            return;
        };
        let same = view
            .diff
            .as_ref()
            .is_some_and(|(shown, s, _)| *shown == path && *s == git_staged);
        if same && !reload {
            return;
        }
        let old_text = if same {
            view.diff.take().and_then(|(_, _, text)| text)
        } else {
            None
        };
        view.diff = Some((path.clone(), git_staged, old_text));
        let repo_root = view.repo_root.clone();
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let diff = if untracked {
                atlas_core::fs::git::untracked_diff(&path)
            } else {
                atlas_core::fs::git::diff(&repo_root, &path, renamed_from.as_deref(), git_staged)
            };
            let _ = tx.send(BgResult::GitDiff {
                repo_root,
                path,
                staged: git_staged,
                diff,
            });
        });
    }

    fn git_changes_select(&mut self, path: PathBuf, staged: bool) {
        if let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() {
            view.selected = Some((path, staged));
        }
        self.request_git_diff(false);
    }

    /// Amend starts from the last commit's message when nothing is typed yet;
    /// switching it off again clears that message if it is still untouched.
    fn git_toggle_amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() else {
            return;
        };
        view.amend = !view.amend;
        let (amend, last) = (view.amend, view.last_message.clone());
        let (Some(last), Some(input)) = (last, self.git_overlay_input.clone()) else {
            return;
        };
        let typed = input.read(cx).value().to_string();
        let replace = if amend {
            typed.trim().is_empty().then_some(last)
        } else {
            (typed == last).then(String::new)
        };
        if let Some(text) = replace {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// Stage or unstage `path` (every row when `None`) in git.
    fn git_changes_move(&mut self, path: Option<PathBuf>, to_staged: bool) {
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() else {
            return;
        };
        let paths = view.paths_to_move(path.as_deref(), to_staged);
        if paths.is_empty() {
            return;
        }
        let repo_root = view.repo_root.clone();
        view.move_rows(path.as_deref(), to_staged);
        self.git_stage(repo_root, paths, to_staged);
        self.request_git_diff(false);
    }

    /// Up/Down walk both lists until the commit message has a second line,
    /// then they move through the message; Ctrl+T stages or unstages the
    /// selected row.
    pub(super) fn handle_git_changes_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let message_has_lines = self.git_input_value(cx).contains('\n');
        let Some(GitOverlay::Changes(view)) = self.git_overlay.as_ref() else {
            return;
        };
        let modifiers = &ev.keystroke.modifiers;
        match ev.keystroke.key.as_str() {
            key @ ("up" | "down") if !message_has_lines => {
                let ordered = view.ordered();
                if ordered.is_empty() {
                    return;
                }
                let current = view
                    .selected
                    .as_ref()
                    .and_then(|s| ordered.iter().position(|o| o == s));
                let next = match (current, key) {
                    (None, _) => 0,
                    (Some(i), "up") => i.saturating_sub(1),
                    (Some(i), _) => (i + 1).min(ordered.len() - 1),
                };
                let (path, staged) = ordered[next].clone();
                self.git_changes_select(path, staged);
                cx.stop_propagation();
            }
            "t" if modifiers.control || modifiers.platform => {
                if let Some((path, staged)) = view.selected.clone() {
                    self.git_changes_move(Some(path), !staged);
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    pub(super) fn git_changes_body(
        &mut self,
        c: Colors,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let input = self.git_overlay_input(window, cx);
        let message = input.read(cx).value().to_string();
        let Some(GitOverlay::Changes(view)) = &self.git_overlay else {
            return Vec::new();
        };
        let app = cx.entity();

        // ── Header: title, branch (opens the picker), repo actions ──
        let branch_view = app.clone();
        let rescan_view = app.clone();
        let fetch_view = app.clone();
        let pull_view = app.clone();
        let push_view = app.clone();
        let close_view = app.clone();
        let header = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(rust_i18n::t!("ctx_git").to_string()),
            )
            .child(
                h_flex()
                    .id("git-window-branch")
                    .gap_1()
                    .items_center()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(c.border)
                    .text_sm()
                    .cursor_pointer()
                    .hover(move |h| h.bg(c.border.opacity(0.6)))
                    .child(icon(AtlasIcon::GitBranch, 12.0, c.muted))
                    .child(view.branch.clone())
                    .children(
                        view.upstream
                            .clone()
                            .map(|label| div().text_color(c.muted).child(label)),
                    )
                    .child(icon(AtlasIcon::CaretDown, 10.0, c.muted))
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                        branch_view.update(cx, |this, cx| {
                            this.process_actions(vec![Action::OpenGitBranches]);
                            cx.notify();
                        });
                    }),
            )
            .child(div().flex_1())
            .child(
                header_button(
                    "git-window-rescan",
                    Some(AtlasIcon::ArrowClockwise),
                    rust_i18n::t!("git_changes_rescan").to_string(),
                    c,
                )
                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                    rescan_view.update(cx, |this, cx| {
                        this.rescan_git_changes();
                        cx.notify();
                    });
                }),
            )
            .child(
                header_button(
                    "git-window-fetch",
                    Some(AtlasIcon::ArrowDown),
                    rust_i18n::t!("git_fetch").to_string(),
                    c,
                )
                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                    fetch_view.update(cx, |this, cx| {
                        this.process_actions(vec![Action::GitFetch]);
                        cx.notify();
                    });
                }),
            )
            .child(
                header_button(
                    "git-window-pull",
                    Some(AtlasIcon::TrayArrowDown),
                    rust_i18n::t!("git_pull").to_string(),
                    c,
                )
                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                    pull_view.update(cx, |this, cx| {
                        this.process_actions(vec![Action::GitPull]);
                        cx.notify();
                    });
                }),
            )
            .child(
                header_button(
                    "git-window-push",
                    Some(AtlasIcon::ArrowUp),
                    rust_i18n::t!("git_push").to_string(),
                    c,
                )
                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                    push_view.update(cx, |this, cx| {
                        this.process_actions(vec![Action::GitPush]);
                        cx.notify();
                    });
                }),
            )
            .child(
                div()
                    .id("git-window-close")
                    .p_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |h| h.bg(c.border.opacity(0.6)))
                    .child(icon(AtlasIcon::X, 14.0, c.muted))
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                        close_view.update(cx, |this, cx| {
                            this.process_actions(vec![Action::CloseGitOverlay]);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element();

        // ── Lists: unstaged above staged ──
        let section = |staged: bool| -> AnyElement {
            let rows = view.rows_on(staged);
            let count = rows.len();
            let title = if staged {
                rust_i18n::t!("git_changes_staged", count = count)
            } else {
                rust_i18n::t!("git_changes_unstaged", count = count)
            }
            .to_string();
            let all_view = app.clone();
            let all_label = if staged {
                rust_i18n::t!("git_unstage_all")
            } else {
                rust_i18n::t!("git_stage_all")
            }
            .to_string();
            let list: Vec<AnyElement> = rows
                .iter()
                .enumerate()
                .map(|(idx, row)| {
                    let (letter, color) = crate::ui::git_status::change_badge(row.kind, dark);
                    let is_selected = view
                        .selected
                        .as_ref()
                        .is_some_and(|(p, s)| *p == row.path && *s == staged);
                    let name = row
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    // A rename or copy shows where it came from instead.
                    let folder = match &row.orig_path {
                        Some(orig) => format!("← {}", repo_relative(&view.repo_root, orig)),
                        None => row
                            .path
                            .parent()
                            .map(|p| repo_relative(&view.repo_root, p))
                            .unwrap_or_default(),
                    };
                    let row_view = app.clone();
                    let move_view = app.clone();
                    let row_path = row.path.clone();
                    let move_path = row.path.clone();
                    h_flex()
                        .id(SharedString::from(format!("git-row-{staged}-{idx}")))
                        .gap_2()
                        .items_center()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .text_sm()
                        .cursor_pointer()
                        .when(is_selected, |r| r.bg(c.accent.opacity(0.18)))
                        .when(!is_selected, |r| {
                            r.hover(move |h| h.bg(c.border.opacity(0.4)))
                        })
                        .child(
                            div()
                                .w(px(12.))
                                .flex_none()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(color)
                                .child(letter),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(div().flex_none().child(name))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .text_xs()
                                        .text_color(c.muted)
                                        .child(folder),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("git-move-{staged}-{idx}")))
                                .flex_none()
                                .size(px(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .hover(move |h| h.bg(c.border))
                                .child(icon(
                                    if staged {
                                        AtlasIcon::Minus
                                    } else {
                                        AtlasIcon::Plus
                                    },
                                    12.0,
                                    c.muted,
                                ))
                                .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                                    cx.stop_propagation();
                                    let path = move_path.clone();
                                    move_view.update(cx, |this, cx| {
                                        this.git_changes_move(Some(path), !staged);
                                        cx.notify();
                                    });
                                }),
                        )
                        // Click selects, double-click moves to the other list.
                        .on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
                            let path = row_path.clone();
                            let twice = ev.click_count >= 2;
                            row_view.update(cx, |this, cx| {
                                if twice {
                                    this.git_changes_move(Some(path), !staged);
                                } else {
                                    this.git_changes_select(path, staged);
                                }
                                cx.notify();
                            });
                        })
                        .into_any_element()
                })
                .collect();
            let body = if view.rows.is_none() {
                div()
                    .p_1()
                    .text_sm()
                    .text_color(c.muted)
                    .child(rust_i18n::t!("git_changes_loading").to_string())
                    .into_any_element()
            } else if list.is_empty() {
                div()
                    .p_1()
                    .text_sm()
                    .text_color(c.muted)
                    .child(rust_i18n::t!("git_no_changes").to_string())
                    .into_any_element()
            } else {
                v_flex().children(list).into_any_element()
            };
            v_flex()
                .flex_1()
                .min_h_0()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(field_label(title, c))
                        .when(count > 0, |h| {
                            h.child(
                                header_button(
                                    if staged {
                                        "git-unstage-all"
                                    } else {
                                        "git-stage-all"
                                    },
                                    None,
                                    all_label,
                                    c,
                                )
                                .text_xs()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    move |_ev, _w, cx| {
                                        all_view.update(cx, |this, cx| {
                                            this.git_changes_move(None, !staged);
                                            cx.notify();
                                        });
                                    },
                                ),
                            )
                        }),
                )
                .child(
                    div()
                        .id(if staged {
                            "git-staged-list"
                        } else {
                            "git-unstaged-list"
                        })
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .rounded_md()
                        .border_1()
                        .border_color(c.border)
                        .p_1()
                        .child(body),
                )
                .into_any_element()
        };
        let lists = v_flex()
            .h_full()
            .w(px(LISTS_W))
            .flex_none()
            .min_h_0()
            .gap_3()
            .child(section(false))
            .child(section(true));

        // ── Diff of the selected row ──
        let (diff_title, diff_side, diff_body) = match (&view.selected, &view.diff) {
            (Some((path, staged)), Some((_, _, text))) => (
                repo_relative(&view.repo_root, path),
                Some(*staged),
                match text {
                    None => centered_note(rust_i18n::t!("git_diff_loading").to_string(), c),
                    Some(text) if text.trim().is_empty() => {
                        centered_note(rust_i18n::t!("git_diff_empty").to_string(), c)
                    }
                    Some(text) => v_flex()
                        .py_1()
                        .children(diff_lines(text, c, dark))
                        .into_any_element(),
                },
            ),
            _ => (
                String::new(),
                None,
                centered_note(rust_i18n::t!("git_diff_select").to_string(), c),
            ),
        };
        let diff = v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .rounded_md()
            .border_1()
            .border_color(c.border)
            .overflow_hidden()
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(c.border)
                    .text_sm()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(diff_title),
                    )
                    .children(diff_side.map(|staged| {
                        div().text_xs().text_color(c.muted).child(if staged {
                            rust_i18n::t!("git_side_staged").to_string()
                        } else {
                            rust_i18n::t!("git_side_unstaged").to_string()
                        })
                    })),
            )
            .child(
                div()
                    .id("git-diff")
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .font_family("Geist Mono")
                    .text_xs()
                    .child(diff_body),
            );

        // ── Commit message and buttons ──
        let staged_count = view.rows_on(true).len();
        let amend = view.amend;
        let can_commit = view.commit_action(message.trim().to_string()).is_some();
        let amend_view = app.clone();
        let commit_view = app.clone();
        let amend_toggle = h_flex()
            .id("git-commit-amend")
            .gap_2()
            .items_center()
            .text_sm()
            .cursor_pointer()
            .child(
                div()
                    .size(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .border_1()
                    .border_color(if amend { c.accent } else { c.border })
                    .when(amend, |b| b.bg(c.accent))
                    .when(amend, |b| {
                        b.child(icon(AtlasIcon::Check, 10.0, c.accent_fg))
                    }),
            )
            .child(rust_i18n::t!("git_commit_amend").to_string())
            .on_mouse_down(MouseButton::Left, move |_ev, window, cx| {
                amend_view.update(cx, |this, cx| {
                    this.git_toggle_amend(window, cx);
                    cx.notify();
                });
            });
        let commit_label = if staged_count > 0 {
            format!("{} ({staged_count})", rust_i18n::t!("git_commit_button"))
        } else {
            rust_i18n::t!("git_commit_button").to_string()
        };
        let commit = button(
            "git-commit-confirm",
            commit_label,
            ButtonKind::Primary {
                enabled: can_commit,
            },
            c,
        )
        .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
            commit_view.update(cx, |this, cx| {
                this.submit_git_overlay(cx);
                cx.notify();
            });
        })
        .into_any_element();
        let footer_left = h_flex()
            .gap_4()
            .items_center()
            .child(amend_toggle)
            .into_any_element();

        vec![
            header,
            h_flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .items_stretch()
                .child(lists)
                .child(diff)
                .into_any_element(),
            crate::ui::text_input::bordered(&input).into_any_element(),
            Self::git_footer(
                Some(footer_left),
                vec![Self::git_cancel_button(c, cx), commit],
            ),
        ]
    }
}
