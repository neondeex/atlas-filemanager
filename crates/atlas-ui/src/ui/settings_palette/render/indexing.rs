use super::{App, Colors};
use crate::ui::{rem_px, text_input};
use atlas_model::settings::SearchIndexSettings;
use gpui::prelude::*;
use gpui::{div, AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, Window};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::InputState;
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Sizable as _};

pub(crate) struct IndexEditor {
    focus: FocusHandle,
    excluded: Entity<InputState>,
    skipped: Entity<InputState>,
    invalid_path: bool,
}

impl IndexEditor {
    pub(super) fn new(
        settings: &SearchIndexSettings,
        window: &mut Window,
        cx: &mut Context<App>,
    ) -> Self {
        let mut field = |values: &[String]| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).auto_grow(3, 8);
                input.set_value(values.join("\n"), window, cx);
                input
            })
        };
        let excluded = field(&settings.excluded_dirs);
        let skipped = field(&settings.skipped_subdirs);
        Self {
            focus: cx.focus_handle(),
            excluded,
            skipped,
            invalid_path: false,
        }
    }

    pub(crate) fn focus_handle(&self, window: &Window, cx: &gpui::App) -> FocusHandle {
        window
            .focused(cx)
            .filter(|_| self.focus.contains_focused(window, cx))
            .unwrap_or_else(|| self.excluded.read(cx).focus_handle(cx))
    }

    fn settings(&self, cx: &gpui::App) -> SearchIndexSettings {
        let lines = |input: &Entity<InputState>| {
            input
                .read(cx)
                .value()
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        };
        SearchIndexSettings {
            excluded_dirs: lines(&self.excluded),
            skipped_subdirs: lines(&self.skipped),
        }
    }
}

impl App {
    fn index_editor_mut(&mut self) -> Option<&mut IndexEditor> {
        self.settings_ui.drill.as_mut()?.index_editor.as_mut()
    }

    fn save_index_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.index_editor_mut() else {
            return;
        };
        let settings = editor.settings(cx);
        if settings
            .excluded_dirs
            .iter()
            .any(|path| !SearchIndexSettings::is_absolute_exclusion(path))
        {
            editor.invalid_path = true;
            editor
                .excluded
                .update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        self.state.settings.search_index = settings;
        self.settings_leave_drill(false, cx);
    }

    fn restore_index_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.index_editor_mut() else {
            return;
        };
        let defaults = SearchIndexSettings::default();
        editor.excluded.update(cx, |input, cx| {
            input.set_value(defaults.excluded_dirs.join("\n"), window, cx);
        });
        editor.skipped.update(cx, |input, cx| {
            input.set_value(defaults.skipped_subdirs.join("\n"), window, cx);
        });
        editor.invalid_path = false;
        cx.notify();
    }

    pub(super) fn render_index_editor(
        &self,
        editor: &IndexEditor,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = |title, description, input: &Entity<InputState>| {
            v_flex()
                .w_full()
                .gap_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_xs().text_color(colors.muted).child(description))
                .child(text_input::bordered(input).w_full())
        };
        v_flex()
            .id("index-settings-form")
            .track_focus(&editor.focus)
            .tab_group()
            .w_full()
            .flex_shrink_0()
            .gap(rem_px(16.))
            .child(
                field(
                    rust_i18n::t!("sp_index_excluded").into_owned(),
                    rust_i18n::t!("sp_index_excluded_desc").into_owned(),
                    &editor.excluded,
                )
                .when(editor.invalid_path, |field| {
                    field.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(rust_i18n::t!("sp_index_invalid_path").into_owned()),
                    )
                }),
            )
            .child(field(
                rust_i18n::t!("sp_index_skipped").into_owned(),
                rust_i18n::t!("sp_index_skipped_desc").into_owned(),
                &editor.skipped,
            ))
            .child(
                h_flex()
                    .w_full()
                    .pt(rem_px(6.))
                    .gap(rem_px(8.))
                    .justify_end()
                    .child(
                        Button::new("index-defaults")
                            .small()
                            .ghost()
                            .label(rust_i18n::t!("sp_index_defaults").into_owned())
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.restore_index_defaults(window, cx);
                            })),
                    )
                    .child(
                        Button::new("index-save")
                            .primary()
                            .small()
                            .label(rust_i18n::t!("sp_index_save").into_owned())
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.save_index_settings(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
