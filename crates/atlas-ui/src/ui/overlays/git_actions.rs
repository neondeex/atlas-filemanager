//! Git overlays: the Git window (in `git_changes`), discard confirmation,
//! branch picker and clone.
//! App-own overlays (scrim + panel + native input), like `create_tag`. Keyboard
//! focus is granted by the overlay-focus arbiter's `Git` claim.
//!
//! Writes (stage, commit, switch, fetch, …) run git on the blocking pool and
//! come back as `BgResult::GitActionDone`; fetch, pull, push and clone get a
//! row in the transfers bar.
#![allow(clippy::too_many_lines)] // reason: cohesive overlay kept whole

use crate::app::App;
use crate::input::action::Action;
use crate::ui::icons::{icon, AtlasIcon};
use atlas_model::app_state::BgResult;
use atlas_model::git::{GitBranch, GitFileStatus, GitHead, GitStatusMap, GitWrite};
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::{
    div, px, AnyElement, Context, Entity, FocusHandle, Focusable, Hsla, KeyDownEvent, MouseButton,
    SharedString, Window,
};
use gpui_component::input::InputState;
use gpui_component::{h_flex, v_flex, ActiveTheme};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Height of a file list before it scrolls.
const LIST_MAX_H: f32 = 180.;

pub(crate) enum GitOverlay {
    Changes(Box<super::git_changes::GitChangesView>),
    Discard {
        repo_root: PathBuf,
        paths: Vec<PathBuf>,
    },
    Branches {
        repo_root: PathBuf,
        current: Option<String>,
        /// `None` while `git for-each-ref` runs.
        branches: Option<Vec<GitBranch>>,
        /// Keyboard cursor into the filtered list, the new-branch row last.
        selected: usize,
        /// The Git window the picker was opened from, with its commit message
        /// field: closing the picker goes back to it.
        parent: Option<(
            Box<super::git_changes::GitChangesView>,
            Option<Entity<InputState>>,
        )>,
    },
    Clone,
}

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) popover: Hsla,
    pub(super) fg: Hsla,
    pub(super) muted: Hsla,
    pub(super) border: Hsla,
    pub(super) accent: Hsla,
    pub(super) accent_fg: Hsla,
    pub(super) danger: Hsla,
}

#[derive(Clone, Copy)]
pub(super) enum ButtonKind {
    Plain,
    Primary { enabled: bool },
    Danger,
}

pub(super) fn button(
    id: &'static str,
    label: String,
    kind: ButtonKind,
    c: Colors,
) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .cursor_pointer()
        .child(label);
    match kind {
        ButtonKind::Plain => base.border_color(c.border).hover(move |h| h.bg(c.border)),
        ButtonKind::Primary { enabled: true } => base
            .border_color(c.accent)
            .bg(c.accent)
            .text_color(c.accent_fg),
        ButtonKind::Primary { enabled: false } => base.border_color(c.border).text_color(c.muted),
        ButtonKind::Danger => base
            .border_color(c.danger)
            .bg(c.danger.opacity(0.85))
            .text_color(gpui::white())
            .hover(move |h| h.bg(c.danger)),
    }
}

/// `src/app.rs` for a path inside `repo_root`, the full path otherwise.
pub(super) fn repo_relative(repo_root: &Path, path: &Path) -> String {
    path.strip_prefix(repo_root)
        .map_or_else(|_| path.display().to_string(), |p| p.display().to_string())
}

fn file_row(
    repo_root: &Path,
    path: &Path,
    status: Option<GitFileStatus>,
    c: Colors,
    dark: bool,
) -> AnyElement {
    h_flex()
        .gap_2()
        .items_center()
        .text_sm()
        .child(
            div()
                .w(px(14.))
                .flex_none()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(
                    status.map_or(c.muted, |s| crate::ui::git_status::status_color(s, dark)),
                )
                .child(status.map_or("", crate::ui::git_status::status_letter)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(repo_relative(repo_root, path)),
        )
        .into_any_element()
}

fn file_list(id: &'static str, rows: Vec<AnyElement>, c: Colors) -> AnyElement {
    div()
        .id(id)
        .max_h(px(LIST_MAX_H))
        .overflow_y_scroll()
        .rounded_md()
        .border_1()
        .border_color(c.border)
        .px_2()
        .py_1()
        .child(v_flex().gap_0p5().children(rows))
        .into_any_element()
}

pub(super) fn field_label(text: String, c: Colors) -> AnyElement {
    div()
        .text_xs()
        .text_color(c.muted)
        .child(text)
        .into_any_element()
}

impl App {
    /// HEAD of the focused pane's repository, while the git tool is on.
    pub(crate) fn focused_git_head(&self) -> Option<GitHead> {
        if !self.state.settings.git_tools {
            return None;
        }
        self.state
            .tab_states
            .get(&self.state.focused_tile)
            .and_then(|ts| ts.git_head.clone())
    }

    /// The focused pane's status map, only when it belongs to `repo_root`.
    pub(crate) fn focused_git_status(&self, repo_root: &Path) -> Option<Arc<GitStatusMap>> {
        self.state
            .tab_states
            .get(&self.state.focused_tile)
            .and_then(|ts| ts.git_status.clone())
            .filter(|status| status.repo_root == repo_root)
    }

    /// Run a git `Action`. Writes go to the blocking pool; the result comes
    /// back through `git_action_done`.
    pub(crate) fn handle_git_action(&mut self, action: Action) {
        match action {
            Action::GitStage(paths) => {
                if let Some(head) = self.focused_git_head() {
                    self.git_stage(head.repo_root, paths, true);
                }
            }
            Action::GitUnstage(paths) => {
                if let Some(head) = self.focused_git_head() {
                    self.git_stage(head.repo_root, paths, false);
                }
            }
            Action::GitIgnore(paths) => {
                if let Some(head) = self.focused_git_head() {
                    self.spawn_git_write(head.repo_root, false, move |root| {
                        atlas_core::fs::git::ignore(root, &paths).map(GitWrite::Ignored)
                    });
                }
            }
            Action::OpenGitDiscard(paths) => {
                if let Some(head) = self.focused_git_head() {
                    if !paths.is_empty() {
                        self.open_git_overlay(GitOverlay::Discard {
                            repo_root: head.repo_root,
                            paths,
                        });
                    }
                }
            }
            Action::GitDiscard(paths) => {
                let repo_root = match &self.git_overlay {
                    Some(GitOverlay::Discard { repo_root, .. }) => Some(repo_root.clone()),
                    _ => self.focused_git_head().map(|head| head.repo_root),
                };
                self.close_git_overlay();
                if let Some(repo_root) = repo_root.filter(|_| self.state.settings.git_tools) {
                    self.spawn_git_write(repo_root, false, move |root| {
                        atlas_core::fs::git::discard(root, &paths)
                            .map(|trash| GitWrite::Discarded { trash })
                    });
                }
            }
            Action::OpenGitChanges => self.open_git_changes(),
            Action::GitCommit { message, amend } => {
                // The window stays open until git says the commit went through.
                let Some(GitOverlay::Changes(view)) = self.git_overlay.as_mut() else {
                    return;
                };
                view.committing = true;
                let repo_root = view.repo_root.clone();
                self.spawn_git_write(repo_root, true, move |root| {
                    atlas_core::fs::git::commit(root, &message, amend)
                        .map(|hash| GitWrite::Committed { hash, amend })
                });
            }
            Action::OpenGitBranches => {
                if let Some(head) = self.focused_git_head() {
                    let current = match &head.head {
                        atlas_model::git::GitHeadKind::Branch(name) => Some(name.clone()),
                        atlas_model::git::GitHeadKind::Detached(_) => None,
                    };
                    // From the Git window: closing the picker goes back to it.
                    let parent = match self.git_overlay.take() {
                        Some(GitOverlay::Changes(view)) => {
                            Some((view, self.git_overlay_input.take()))
                        }
                        other => {
                            self.git_overlay = other;
                            None
                        }
                    };
                    let repo_root = head.repo_root.clone();
                    self.open_git_overlay(GitOverlay::Branches {
                        repo_root: head.repo_root,
                        current,
                        branches: None,
                        selected: 0,
                        parent,
                    });
                    let tx = self.tx.clone();
                    self.rt.spawn_blocking(move || {
                        let branches = atlas_core::fs::git::branches(&repo_root);
                        let _ = tx.send(BgResult::GitBranches {
                            repo_root,
                            branches,
                        });
                    });
                }
            }
            Action::GitSwitchBranch(branch) => {
                let repo_root = self.git_branches_repo();
                self.close_git_overlay_to_parent();
                if let Some(repo_root) = repo_root {
                    self.spawn_git_write(repo_root, false, move |root| {
                        atlas_core::fs::git::switch_branch(root, &branch.name, branch.remote)
                            .map(GitWrite::SwitchedBranch)
                    });
                }
            }
            Action::GitCreateBranch(name) => {
                let repo_root = self.git_branches_repo();
                self.close_git_overlay_to_parent();
                if let Some(repo_root) = repo_root {
                    self.spawn_git_write(repo_root, false, move |root| {
                        atlas_core::fs::git::create_branch(root, &name).map(GitWrite::CreatedBranch)
                    });
                }
            }
            Action::GitFetch => {
                if let Some(head) = self.focused_git_head() {
                    let label = rust_i18n::t!("git_fetch").to_string();
                    self.spawn_git_transfer(head.repo_root, label, |root, cancel, progress| {
                        atlas_core::fs::git::fetch(root, cancel, progress)
                            .map(|()| GitWrite::Fetched)
                    });
                }
            }
            Action::GitPull => {
                if let Some(head) = self.focused_git_head() {
                    let label = rust_i18n::t!("git_pull").to_string();
                    self.spawn_git_transfer(head.repo_root, label, |root, cancel, progress| {
                        atlas_core::fs::git::pull(root, cancel, progress).map(|()| GitWrite::Pulled)
                    });
                }
            }
            Action::GitPush => {
                if let Some(head) = self.focused_git_head() {
                    let label = rust_i18n::t!("git_push").to_string();
                    self.spawn_git_transfer(head.repo_root, label, |root, cancel, progress| {
                        atlas_core::fs::git::push(root, cancel, progress).map(|()| GitWrite::Pushed)
                    });
                }
            }
            Action::OpenGitClone => {
                if self.state.settings.git_tools {
                    self.open_git_overlay(GitOverlay::Clone);
                }
            }
            Action::GitClone { url, dest } => {
                self.close_git_overlay();
                if !self.state.settings.git_tools {
                    return;
                }
                // The destination is the parent folder, like the current one
                // the dialog starts with; the clone gets the repository's name.
                let dest = if dest.is_absolute() {
                    dest
                } else {
                    let Some(dir) = self
                        .state
                        .active_tab_data()
                        .and_then(|t| t.location.fs_dir().map(Path::to_path_buf))
                    else {
                        return;
                    };
                    dir.join(dest)
                };
                let target = atlas_core::fs::git::clone_dir_name(&url)
                    .map_or_else(|| dest.clone(), |name| dest.join(name));
                let label = rust_i18n::t!("git_clone_button").to_string();
                self.spawn_git_transfer(target, label, move |target, cancel, progress| {
                    atlas_core::fs::git::clone(&url, target, cancel, progress)
                        .map(|()| GitWrite::Cloned)
                });
            }
            Action::GitOpenRepoRoot => {
                if let Some(head) = self.focused_git_head() {
                    self.navigate(self.state.focused_tile, head.repo_root);
                }
            }
            Action::GitCopyRemoteUrl => {
                if let Some(head) = self.focused_git_head() {
                    self.spawn_git_write(head.repo_root, false, |root| {
                        atlas_core::fs::git::remote_url(root).map(GitWrite::RemoteUrl)
                    });
                }
            }
            Action::CloseGitOverlay => self.close_git_overlay_to_parent(),
            _ => {}
        }
    }

    /// Repository of the open branch picker, else of the focused pane; `None`
    /// once the git tool is off.
    fn git_branches_repo(&self) -> Option<PathBuf> {
        let repo_root = match &self.git_overlay {
            Some(GitOverlay::Branches { repo_root, .. }) => Some(repo_root.clone()),
            _ => self.focused_git_head().map(|head| head.repo_root),
        };
        repo_root.filter(|_| self.state.settings.git_tools)
    }

    /// `git add` or `git restore --staged` for `paths`.
    pub(super) fn git_stage(&mut self, repo_root: PathBuf, paths: Vec<PathBuf>, stage: bool) {
        if paths.is_empty() {
            return;
        }
        self.spawn_git_write(repo_root, false, move |root| {
            if stage {
                atlas_core::fs::git::stage(root, &paths).map(GitWrite::Staged)
            } else {
                atlas_core::fs::git::unstage(root, &paths).map(GitWrite::Unstaged)
            }
        });
    }

    /// Run a quick git write on the blocking pool. `commit` marks `git commit`
    /// itself, whose result ends the Commit button's wait.
    fn spawn_git_write<F>(&mut self, repo_root: PathBuf, commit: bool, run: F)
    where
        F: FnOnce(&Path) -> Result<GitWrite, String> + Send + 'static,
    {
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let result = run(&repo_root);
            let _ = tx.send(BgResult::GitActionDone {
                repo_root,
                op: None,
                commit,
                result,
            });
        });
    }

    /// Run a git network command with a row in the transfers bar: git's
    /// progress moves the bar, its cancel button stops git.
    fn spawn_git_transfer<F>(&mut self, repo_root: PathBuf, label: String, run: F)
    where
        F: FnOnce(&Path, &AtomicBool, &mut dyn FnMut(&str, u64, u64)) -> Result<GitWrite, String>
            + Send
            + 'static,
    {
        let name = repo_root.file_name().map_or_else(
            || repo_root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let title = format!("{label} · {name}");
        let (op, cancel) = self.state.ops.start_op_labeled(0, label);
        if let Some(state) = self.state.ops.active_ops.get_mut(&op) {
            state.current_file = PathBuf::from(&title);
        }
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let progress_tx = tx.clone();
            let mut progress = |phase: &str, done: u64, total: u64| {
                let _ = progress_tx.send(BgResult::OpProgress {
                    id: op,
                    done,
                    total,
                    bytes_done: 0,
                    bytes_total: 0,
                    current_file: PathBuf::from(format!("{title} · {phase}")),
                });
            };
            let result = run(&repo_root, &cancel, &mut progress);
            let _ = tx.send(BgResult::GitActionDone {
                repo_root,
                op: Some(op),
                commit: false,
                result,
            });
        });
    }

    /// A git write finished. Results that land after the git tool was
    /// switched off are dropped; otherwise the panes and the Git window of
    /// that repository are read again.
    pub(crate) fn git_action_done(
        &mut self,
        repo_root: PathBuf,
        op: Option<u64>,
        commit: bool,
        result: Result<GitWrite, String>,
    ) {
        if let Some(op) = op {
            self.state.ops.active_ops.remove(&op);
        }
        // Only the commit's own result ends the wait: a stage finishing
        // meanwhile must not re-enable the button.
        if commit {
            if let Some(view) = self.git_changes_view_mut() {
                if view.repo_root == repo_root {
                    view.committing = false;
                }
            }
        }
        if !self.state.settings.git_tools {
            return;
        }
        let window_open = matches!(
            &self.git_overlay,
            Some(GitOverlay::Changes(view)) if view.repo_root == repo_root
        );
        match result {
            // Empty when the user cancelled.
            Err(message) => {
                if !message.is_empty() {
                    self.toast_error(message);
                }
            }
            // The Git window shows staging itself.
            Ok(GitWrite::Staged(_) | GitWrite::Unstaged(_)) if window_open => {}
            Ok(GitWrite::Staged(0)) => {
                self.toast_info(rust_i18n::t!("git_stage_none").into_owned());
                return;
            }
            Ok(GitWrite::Staged(count)) => {
                self.toast_info(rust_i18n::t!("git_staged_done", count = count).into_owned());
            }
            Ok(GitWrite::Unstaged(0)) => {
                self.toast_info(rust_i18n::t!("git_unstage_none").into_owned());
                return;
            }
            Ok(GitWrite::Unstaged(count)) => {
                self.toast_info(rust_i18n::t!("git_unstaged_done", count = count).into_owned());
            }
            // Nothing changed: nothing to read again.
            Ok(GitWrite::Ignored(0)) => {
                self.toast_info(rust_i18n::t!("git_ignored_none").into_owned());
                return;
            }
            Ok(GitWrite::Ignored(count)) => {
                self.toast_info(rust_i18n::t!("git_ignored_done", count = count).into_owned());
            }
            Ok(GitWrite::Discarded { trash }) => {
                if !trash.is_empty() {
                    self.delete_files(trash, true);
                }
            }
            Ok(GitWrite::Committed { hash, amend }) => {
                if window_open {
                    self.close_git_overlay();
                }
                let message = if amend {
                    rust_i18n::t!("git_amend_done", hash = hash)
                } else {
                    rust_i18n::t!("git_commit_done", hash = hash)
                };
                self.toast_info(message.into_owned());
            }
            Ok(GitWrite::SwitchedBranch(branch)) => {
                self.toast_info(rust_i18n::t!("git_switch_done", branch = branch).into_owned());
            }
            Ok(GitWrite::CreatedBranch(branch)) => {
                self.toast_info(rust_i18n::t!("git_branch_created", branch = branch).into_owned());
            }
            Ok(GitWrite::Fetched) => self.toast_info(rust_i18n::t!("git_fetch_done").into_owned()),
            Ok(GitWrite::Pulled) => self.toast_info(rust_i18n::t!("git_pull_done").into_owned()),
            Ok(GitWrite::Pushed) => self.toast_info(rust_i18n::t!("git_push_done").into_owned()),
            // Only read the remote: nothing to read again.
            Ok(GitWrite::RemoteUrl(url)) => {
                self.copy_text(url.clone());
                self.toast_info(rust_i18n::t!("git_remote_copied", url = url).into_owned());
                return;
            }
            Ok(GitWrite::Cloned) => {
                self.toast_info(
                    rust_i18n::t!("git_clone_done", path = repo_root.display().to_string())
                        .into_owned(),
                );
                self.navigate(self.state.focused_tile, repo_root);
                return;
            }
        }
        self.refresh_git_repo(&repo_root);
    }

    /// Re-probe the panes inside `repo_root` (status colors, branch chip) and
    /// read the Git window again when it shows that repository.
    fn refresh_git_repo(&mut self, repo_root: &Path) {
        let tabs: Vec<_> = self
            .state
            .tab_states
            .iter()
            .filter(|(_, ts)| {
                ts.git_head
                    .as_ref()
                    .is_some_and(|h| h.repo_root == repo_root)
            })
            .map(|(tab, _)| *tab)
            .collect();
        for tab in tabs {
            self.spawn_git_probes(tab);
        }
        self.refresh_git_changes(repo_root);
    }

    pub(super) fn open_git_overlay(&mut self, overlay: GitOverlay) {
        self.close_git_overlay();
        self.git_overlay = Some(overlay);
    }

    /// Close every git overlay, a Git window waiting under the branch picker
    /// included.
    pub(crate) fn close_git_overlay(&mut self) {
        self.git_overlay = None;
        self.git_overlay_input = None;
        self.git_clone_dest_input = None;
    }

    /// Close the open overlay; a branch picker opened from the Git window goes
    /// back to it, commit message and all.
    fn close_git_overlay_to_parent(&mut self) {
        let parent = match self.git_overlay.as_mut() {
            Some(GitOverlay::Branches { parent, .. }) => parent.take(),
            _ => None,
        };
        self.close_git_overlay();
        if let Some((view, input)) = parent {
            self.git_overlay = Some(GitOverlay::Changes(view));
            self.git_overlay_input = input;
            self.refresh_open_git_changes();
        }
    }

    /// The Git window, also while it waits under the branch picker.
    pub(super) fn git_changes_view_mut(
        &mut self,
    ) -> Option<&mut super::git_changes::GitChangesView> {
        match self.git_overlay.as_mut()? {
            GitOverlay::Changes(view) => Some(&mut **view),
            GitOverlay::Branches {
                parent: Some((view, _)),
                ..
            } => Some(&mut **view),
            _ => None,
        }
    }

    /// Branch list arrived; dropped when the picker closed or moved on.
    pub(crate) fn git_branches_loaded(
        &mut self,
        loaded_root: &Path,
        loaded: Option<Vec<GitBranch>>,
    ) {
        if let Some(GitOverlay::Branches {
            repo_root,
            branches,
            ..
        }) = self.git_overlay.as_mut()
        {
            if repo_root.as_path() == loaded_root {
                *branches = Some(loaded.unwrap_or_default());
            }
        }
    }

    pub(super) fn git_overlay_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        // The commit message takes a body below its summary line.
        let multi_line = matches!(self.git_overlay, Some(GitOverlay::Changes(_)));
        let placeholder = match &self.git_overlay {
            Some(GitOverlay::Changes(_)) => rust_i18n::t!("git_commit_placeholder").to_string(),
            Some(GitOverlay::Branches { .. }) => {
                rust_i18n::t!("git_branches_placeholder").to_string()
            }
            _ => "https://github.com/owner/repo.git".to_string(),
        };
        self.git_overlay_input
            .get_or_insert_with(|| {
                if multi_line {
                    crate::ui::text_input::multi_line(window, cx, placeholder, 3, 8)
                } else {
                    crate::ui::text_input::single_line(window, cx, placeholder, "")
                }
            })
            .clone()
    }

    fn git_clone_dest_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let initial = self
            .state
            .active_tab_data()
            .and_then(|t| t.location.fs_dir().map(|p| p.display().to_string()))
            .unwrap_or_default();
        self.git_clone_dest_input
            .get_or_insert_with(|| crate::ui::text_input::single_line(window, cx, "", initial))
            .clone()
    }

    /// Focus handle for the arbiter's claim (creates the inputs if needed).
    pub(crate) fn git_overlay_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        match self.git_overlay {
            None | Some(GitOverlay::Discard { .. }) => self.overlay_focus(cx),
            Some(GitOverlay::Clone) => {
                // Keep the field the user clicked; default to the URL.
                let url = self.git_overlay_input(window, cx).read(cx).focus_handle(cx);
                let dest = self
                    .git_clone_dest_input(window, cx)
                    .read(cx)
                    .focus_handle(cx);
                if dest.is_focused(window) {
                    dest
                } else {
                    url
                }
            }
            Some(_) => self.git_overlay_input(window, cx).read(cx).focus_handle(cx),
        }
    }

    pub(super) fn git_input_value(&self, cx: &Context<Self>) -> String {
        self.git_overlay_input
            .as_ref()
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Branches matching the filter, locals first, as the picker lists them.
    fn git_filtered_branches(&self, cx: &Context<Self>) -> Vec<GitBranch> {
        let Some(GitOverlay::Branches {
            branches: Some(branches),
            ..
        }) = &self.git_overlay
        else {
            return Vec::new();
        };
        let filter = self.git_input_value(cx).trim().to_lowercase();
        branches
            .iter()
            .filter(|b| filter.is_empty() || b.name.to_lowercase().contains(&filter))
            .cloned()
            .collect()
    }

    /// The filter text as a new branch, when no local branch has that name
    /// yet: offered after the matches.
    fn git_new_branch_name(&self, cx: &Context<Self>) -> Option<String> {
        let Some(GitOverlay::Branches {
            branches: Some(branches),
            ..
        }) = &self.git_overlay
        else {
            return None;
        };
        let name = self.git_input_value(cx).trim().to_string();
        (!name.is_empty() && !branches.iter().any(|b| !b.remote && b.name == name)).then_some(name)
    }

    pub(crate) fn render_git_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = {
            let t = cx.theme();
            // Diffs and file lists are dense text: keep the glass surface nearly
            // solid so the workspace behind does not bleed through.
            let mut popover = t.popover;
            popover.alpha = popover.alpha.max(0.96);
            Colors {
                popover,
                fg: t.popover_foreground,
                muted: t.muted_foreground,
                border: t.border,
                accent: t.accent,
                accent_fg: t.accent_foreground,
                danger: t.danger,
            }
        };
        let dark = cx.theme().is_dark();
        let view = cx.entity();
        let focus = self.overlay_focus(cx);
        // The Git window is a workspace; the rest are small dialogs.
        let wide = matches!(self.git_overlay, Some(GitOverlay::Changes(_)));
        let body = match self.git_overlay {
            Some(GitOverlay::Changes(_)) => self.git_changes_body(c, dark, window, cx),
            Some(GitOverlay::Discard { .. }) => self.git_discard_body(c, dark, cx),
            Some(GitOverlay::Branches { .. }) => self.git_branches_body(c, window, cx),
            Some(GitOverlay::Clone) => self.git_clone_body(c, window, cx),
            None => return div().into_any_element(),
        };
        let panel = v_flex()
            .w(px(if wide { 960. } else { 420. }))
            .when(wide, |panel| panel.h(px(620.)).max_h(gpui::relative(0.9)))
            .bg(c.popover)
            .text_color(c.fg)
            .border_1()
            .border_color(c.border)
            .rounded_lg()
            .shadow_lg()
            .occlude()
            .p_4()
            .gap_3()
            .track_focus(&focus)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.handle_git_overlay_key(ev, window, cx);
                cx.notify();
            }))
            .children(body);

        self.overlay_scrim_custom(
            "scrim-git",
            view,
            |this| this.process_actions(vec![Action::CloseGitOverlay]),
            focus,
            panel.into_any_element(),
            cx,
        )
    }

    fn git_title(title: String, subtitle: Option<String>, c: Colors) -> AnyElement {
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(subtitle.map(|text| {
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_sm()
                    .text_color(c.muted)
                    .child(icon(AtlasIcon::GitBranch, 12.0, c.muted))
                    .child(text)
            }))
            .into_any_element()
    }

    pub(super) fn git_footer(left: Option<AnyElement>, buttons: Vec<AnyElement>) -> AnyElement {
        h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .child(h_flex().children(left))
            .child(h_flex().gap_2().children(buttons))
            .into_any_element()
    }

    pub(super) fn git_cancel_button(c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        button(
            "git-cancel",
            rust_i18n::t!("overlay_cancel").to_string(),
            ButtonKind::Plain,
            c,
        )
        .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
            view.update(cx, |this, cx| {
                this.process_actions(vec![Action::CloseGitOverlay]);
                cx.notify();
            });
        })
        .into_any_element()
    }

    fn git_discard_body(
        &mut self,
        c: Colors,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(GitOverlay::Discard { repo_root, paths }) = &self.git_overlay else {
            return Vec::new();
        };
        let status = self.focused_git_status(repo_root);
        let rows: Vec<AnyElement> = paths
            .iter()
            .map(|path| {
                let s = status.as_ref().and_then(|map| map.get(path));
                file_row(repo_root, path, s, c, dark)
            })
            .collect();
        let view = cx.entity();
        let discard_paths = paths.clone();
        let discard = button(
            "git-discard-confirm",
            rust_i18n::t!("git_discard_confirm").to_string(),
            ButtonKind::Danger,
            c,
        )
        .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
            let paths = discard_paths.clone();
            view.update(cx, |this, cx| {
                this.process_actions(vec![Action::GitDiscard(paths)]);
                cx.notify();
            });
        })
        .into_any_element();
        vec![
            Self::git_title(rust_i18n::t!("git_discard_title").to_string(), None, c),
            div()
                .text_sm()
                .text_color(c.muted)
                .child(rust_i18n::t!("git_discard_body").to_string())
                .into_any_element(),
            file_list("git-discard-files", rows, c),
            Self::git_footer(None, vec![Self::git_cancel_button(c, cx), discard]),
        ]
    }

    fn git_branches_body(
        &mut self,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let input = self.git_overlay_input(window, cx);
        let filtered = self.git_filtered_branches(cx);
        let new_branch = self.git_new_branch_name(cx);
        let Some(GitOverlay::Branches {
            current,
            branches,
            selected,
            ..
        }) = &self.git_overlay
        else {
            return Vec::new();
        };
        let loading = branches.is_none();
        let count = filtered.len() + usize::from(new_branch.is_some());
        let selected = (*selected).min(count.saturating_sub(1));
        let view = cx.entity();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut last_remote = None;
        for (idx, branch) in filtered.iter().enumerate() {
            if last_remote != Some(branch.remote) {
                last_remote = Some(branch.remote);
                rows.push(
                    div()
                        .pt_1()
                        .child(field_label(
                            if branch.remote {
                                rust_i18n::t!("git_branches_remote").to_string()
                            } else {
                                rust_i18n::t!("git_branches_local").to_string()
                            },
                            c,
                        ))
                        .into_any_element(),
                );
            }
            let is_current = !branch.remote && current.as_deref() == Some(branch.name.as_str());
            let row_branch = branch.clone();
            let row_view = view.clone();
            rows.push(
                h_flex()
                    .id(SharedString::from(format!("git-branch-row-{idx}")))
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .when(idx == selected, |row| row.bg(c.border.opacity(0.6)))
                    .hover(move |h| h.bg(c.border.opacity(0.4)))
                    .child(div().w(px(12.)).flex_none().when(is_current, |d| {
                        d.child(icon(AtlasIcon::Check, 12.0, c.accent))
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .when(is_current, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(branch.name.clone()),
                    )
                    .when(is_current, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(rust_i18n::t!("git_branch_current").to_string()),
                        )
                    })
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                        let branch = row_branch.clone();
                        row_view.update(cx, |this, cx| {
                            this.process_actions(vec![Action::GitSwitchBranch(branch)]);
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
        }
        if let Some(name) = new_branch {
            let idx = filtered.len();
            let label = rust_i18n::t!("git_branch_create", name = name.as_str()).to_string();
            let row_view = view.clone();
            rows.push(
                h_flex()
                    .id("git-branch-create")
                    .mt_1()
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .when(idx == selected, |row| row.bg(c.border.opacity(0.6)))
                    .hover(move |h| h.bg(c.border.opacity(0.4)))
                    .child(div().w(px(12.)).flex_none().child(icon(
                        AtlasIcon::Plus,
                        12.0,
                        c.accent,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(label),
                    )
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                        let name = name.clone();
                        row_view.update(cx, |this, cx| {
                            this.process_actions(vec![Action::GitCreateBranch(name)]);
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
        }
        let list = if loading || count == 0 {
            div()
                .text_sm()
                .text_color(c.muted)
                .py_1()
                .child(if loading {
                    rust_i18n::t!("git_branches_loading").to_string()
                } else {
                    rust_i18n::t!("git_branches_empty").to_string()
                })
                .into_any_element()
        } else {
            div()
                .id("git-branch-list")
                .max_h(px(280.))
                .overflow_y_scroll()
                .child(v_flex().children(rows))
                .into_any_element()
        };
        vec![
            Self::git_title(
                rust_i18n::t!("git_branches_title").to_string(),
                current.clone(),
                c,
            ),
            crate::ui::text_input::bordered(&input).into_any_element(),
            list,
        ]
    }

    fn git_clone_body(
        &mut self,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let url_input = self.git_overlay_input(window, cx);
        let dest_input = self.git_clone_dest_input(window, cx);
        let can_clone = !url_input.read(cx).value().trim().is_empty()
            && !dest_input.read(cx).value().trim().is_empty();
        let view = cx.entity();
        let clone = button(
            "git-clone-confirm",
            rust_i18n::t!("git_clone_button").to_string(),
            ButtonKind::Primary { enabled: can_clone },
            c,
        )
        .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
            view.update(cx, |this, cx| {
                this.submit_git_overlay(cx);
                cx.notify();
            });
        })
        .into_any_element();
        vec![
            Self::git_title(rust_i18n::t!("git_clone_title").to_string(), None, c),
            v_flex()
                .gap_1()
                .child(field_label(rust_i18n::t!("git_clone_url").to_string(), c))
                .child(crate::ui::text_input::bordered(&url_input))
                .into_any_element(),
            v_flex()
                .gap_1()
                .child(field_label(rust_i18n::t!("git_clone_dest").to_string(), c))
                .child(crate::ui::text_input::bordered(&dest_input))
                .into_any_element(),
            div()
                .text_xs()
                .text_color(c.muted)
                .child(rust_i18n::t!("git_clone_note").to_string())
                .into_any_element(),
            Self::git_footer(None, vec![Self::git_cancel_button(c, cx), clone]),
        ]
    }

    fn handle_git_overlay_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_changes = matches!(self.git_overlay, Some(GitOverlay::Changes(_)));
        let modifiers = &ev.keystroke.modifiers;
        match ev.keystroke.key.as_str() {
            "escape" => {
                self.process_actions(vec![Action::CloseGitOverlay]);
                cx.stop_propagation();
            }
            // The commit message has lines: Enter starts one, Ctrl+Enter commits.
            "enter" if in_changes => {
                if modifiers.control || modifiers.platform {
                    self.submit_git_overlay(cx);
                    cx.stop_propagation();
                }
            }
            // Discard has no Enter: losing work takes a click.
            "enter" if !matches!(self.git_overlay, Some(GitOverlay::Discard { .. })) => {
                self.submit_git_overlay(cx);
                cx.stop_propagation();
            }
            _ if in_changes => {
                self.handle_git_changes_key(ev, cx);
            }
            "up" | "down" => {
                let count = self.git_filtered_branches(cx).len()
                    + usize::from(self.git_new_branch_name(cx).is_some());
                if let Some(GitOverlay::Branches { selected, .. }) = self.git_overlay.as_mut() {
                    *selected = if ev.keystroke.key == "up" {
                        selected.saturating_sub(1)
                    } else {
                        (*selected + 1).min(count.saturating_sub(1))
                    };
                    cx.stop_propagation();
                }
            }
            "tab" if matches!(self.git_overlay, Some(GitOverlay::Clone)) => {
                let url = self.git_overlay_input(window, cx).read(cx).focus_handle(cx);
                let dest = self
                    .git_clone_dest_input(window, cx)
                    .read(cx)
                    .focus_handle(cx);
                let next = if dest.is_focused(window) { url } else { dest };
                window.focus(&next, cx);
                cx.stop_propagation();
            }
            _ => {
                // Typing changes the filter: start again from the top.
                if let Some(GitOverlay::Branches { selected, .. }) = self.git_overlay.as_mut() {
                    *selected = 0;
                }
            }
        }
    }

    pub(super) fn submit_git_overlay(&mut self, cx: &mut Context<Self>) {
        let value = self.git_input_value(cx).trim().to_string();
        let action = match &self.git_overlay {
            Some(GitOverlay::Changes(view)) => view.commit_action(value),
            Some(GitOverlay::Branches { selected, .. }) => {
                let selected = *selected;
                let filtered = self.git_filtered_branches(cx);
                let new_branch = self.git_new_branch_name(cx);
                // As drawn: the cursor stays on the last row when the list shrinks.
                let count = filtered.len() + usize::from(new_branch.is_some());
                let selected = selected.min(count.saturating_sub(1));
                match filtered.get(selected) {
                    Some(branch) => Some(Action::GitSwitchBranch(branch.clone())),
                    None => new_branch.map(Action::GitCreateBranch),
                }
            }
            Some(GitOverlay::Clone) => {
                let dest = self
                    .git_clone_dest_input
                    .as_ref()
                    .map(|input| input.read(cx).value().trim().to_string())
                    .unwrap_or_default();
                (!value.is_empty() && !dest.is_empty()).then(|| Action::GitClone {
                    url: value,
                    dest: PathBuf::from(dest),
                })
            }
            Some(GitOverlay::Discard { .. }) | None => None,
        };
        if let Some(action) = action {
            self.process_actions(vec![action]);
        }
    }
}
