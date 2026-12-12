//! Chapter 3: how files look. Four drawn miniatures of the view modes stand
//! on one shelf, no boxes; the chosen one takes most of the width and the
//! others step back. Three bare switches for the panels around the files.

use super::{headline, rise, switch, Cue, TITLE, VIEW_MODES};
use crate::app::App;
use crate::input::action::Action;
use crate::ui::overlays::brand;
use atlas_model::settings::ViewMode;
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::{
    div, hsla, linear_color_stop, linear_gradient, px, relative, AnyElement, Context, Hsla,
    MouseButton, SharedString,
};
use gpui_component::{h_flex, v_flex};
use std::time::Instant;

/// Width handover between two views, in ms.
const SWAP_MS: f32 = 460.;
/// Shares of the shelf: the chosen view, and each of the other three. The
/// remainder is the space between them.
const WIDE: f32 = 0.40;
const NARROW: f32 = 0.16;

/// Ink for drawn miniatures: hairline bars, and the warm accent when chosen.
#[derive(Clone, Copy)]
struct Ink {
    line: Hsla,
    strong: Hsla,
    accent: Hsla,
}

impl Ink {
    fn new(selected: bool) -> Self {
        Ink {
            line: hsla(0., 0., 1., if selected { 0.14 } else { 0.09 }),
            strong: hsla(0., 0., 1., if selected { 0.32 } else { 0.18 }),
            accent: if selected {
                brand::soft()
            } else {
                hsla(0., 0., 1., 0.22)
            },
        }
    }
}

fn bar(w: f32, h: f32, color: Hsla) -> gpui::Div {
    div().flex_none().w(px(w)).h(px(h)).rounded_full().bg(color)
}

fn dot(size: f32, color: Hsla) -> gpui::Div {
    div().flex_none().size(px(size)).rounded(px(2.)).bg(color)
}

const NAMES: [f32; 7] = [62., 48., 70., 40., 56., 66., 44.];

fn art_details(ink: Ink) -> AnyElement {
    let rows = NAMES
        .iter()
        .enumerate()
        .fold(v_flex().gap(px(7.)), |col, (i, w)| {
            let hot = i == 2;
            col.child(
                h_flex()
                    .items_center()
                    .gap(px(6.))
                    .child(dot(7., if i < 2 { ink.accent } else { ink.strong }))
                    .child(bar(*w, 3., if hot { ink.accent } else { ink.strong }))
                    .child(div().flex_1())
                    .child(bar(14., 3., ink.line))
                    .child(bar(26., 3., ink.line)),
            )
        });
    v_flex()
        .gap(px(9.))
        .child(
            h_flex()
                .gap(px(6.))
                .child(bar(30., 2., ink.accent))
                .child(div().flex_1())
                .child(bar(14., 2., ink.line))
                .child(bar(26., 2., ink.line)),
        )
        .child(rows)
        .into_any_element()
}

fn art_grid(ink: Ink, selected: bool) -> AnyElement {
    let tints = [
        (20., 0.55),
        (250., 0.45),
        (190., 0.45),
        (35., 0.55),
        (330., 0.45),
        (140., 0.40),
        (210., 0.45),
        (10., 0.50),
    ];
    let tiles = tints
        .iter()
        .fold(h_flex().flex_wrap().gap(px(7.)), |row, (hue, sat)| {
            let a = if selected { 0.55 } else { 0.22 };
            row.child(
                v_flex()
                    .gap(px(4.))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(28.))
                            .rounded(px(5.))
                            .bg(linear_gradient(
                                150.,
                                linear_color_stop(hsla(hue / 360., *sat, 0.55, a), 0.0),
                                linear_color_stop(hsla(hue / 360., *sat, 0.30, a), 1.0),
                            )),
                    )
                    .child(bar(24., 2., ink.line)),
            )
        });
    tiles.into_any_element()
}

fn art_list(ink: Ink) -> AnyElement {
    let column = |offset: usize| {
        (0..7).fold(v_flex().flex_1().gap(px(7.)), |col, i| {
            let w = NAMES[(i + offset) % NAMES.len()] * 0.6;
            col.child(
                h_flex()
                    .gap(px(5.))
                    .items_center()
                    .child(dot(
                        6.,
                        if i == 1 && offset == 0 {
                            ink.accent
                        } else {
                            ink.strong
                        },
                    ))
                    .child(bar(w, 3., ink.line)),
            )
        })
    };
    h_flex()
        .gap(px(10.))
        .child(column(0))
        .child(column(3))
        .into_any_element()
}

fn art_miller(ink: Ink) -> AnyElement {
    let column = |rows: usize, hot: usize, widths: f32| {
        (0..rows).fold(v_flex().flex_1().gap(px(7.)).px(px(4.)), |col, i| {
            let on = i == hot;
            col.child(
                h_flex()
                    .h(px(10.))
                    .px(px(3.))
                    .gap(px(4.))
                    .items_center()
                    .rounded(px(3.))
                    .when(on, |d| d.bg(ink.accent.opacity(0.25)))
                    .child(dot(5., if on { ink.accent } else { ink.strong }))
                    .child(bar(
                        widths - (i as f32 * 3.) % 12.,
                        2.,
                        if on { ink.accent } else { ink.line },
                    )),
            )
        })
    };
    h_flex()
        .h(px(96.))
        .child(column(7, 1, 26.))
        .child(div().w(px(1.)).h_full().bg(ink.line))
        .child(column(5, 3, 22.))
        .child(div().w(px(1.)).h_full().bg(ink.line))
        .child(
            v_flex()
                .flex_1()
                .px(px(6.))
                .gap(px(5.))
                .child(div().w_full().h(px(40.)).rounded(px(4.)).bg(ink.line))
                .child(bar(30., 2., ink.strong))
                .child(bar(22., 2., ink.line)),
        )
        .into_any_element()
}

impl App {
    /// Pick view `ix` of [`VIEW_MODES`], remembering the previous one so the
    /// shelf can hand its width over.
    pub(super) fn setup_pick_view(&mut self, ix: usize) {
        let current = VIEW_MODES
            .iter()
            .position(|(mode, _)| *mode == self.setup_view_mode());
        if current == Some(ix) {
            return;
        }
        self.getting_started_view_change = current.map(|c| (c, Instant::now()));
        self.process_actions([Action::SetViewMode(VIEW_MODES[ix].0.clone())]);
    }

    /// Eased progress of the last width handover, 1 when settled.
    pub(super) fn setup_view_swap(&self) -> f32 {
        match self.getting_started_view_change {
            Some((_, at)) => {
                let t = (at.elapsed().as_secs_f32() * 1000. / SWAP_MS).clamp(0., 1.);
                1. - (1. - t).powi(4)
            }
            None => 1.,
        }
    }

    pub(super) fn setup_space(
        &mut self,
        cue: Cue,
        animate: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let current = self.setup_view_mode();
        let swap = if animate { self.setup_view_swap() } else { 1. };
        let previous = self.getting_started_view_change.map(|(ix, _)| ix);

        let shelf = VIEW_MODES
            .iter()
            .enumerate()
            .map(|(i, (mode, label))| {
                let selected = *mode == current;
                let was = previous.map_or(selected, |p| p == i);
                let share = |on: bool| if on { WIDE } else { NARROW };
                let width = share(was) + (share(selected) - share(was)) * swap;
                // Presence follows the width, so the handover reads as one motion.
                let presence = (width - NARROW) / (WIDE - NARROW);
                let ink = Ink::new(selected);
                let art = match mode {
                    ViewMode::Details => art_details(ink),
                    ViewMode::Grid => art_grid(ink, selected),
                    ViewMode::List => art_list(ink),
                    _ => art_miller(ink),
                };
                let v = view.clone();
                let panel = v_flex()
                    .id(SharedString::from(format!("setup-view-{i}")))
                    .w_full()
                    .gap(px(14.))
                    .cursor_pointer()
                    .opacity(0.6 + 0.4 * presence)
                    .hover(|h| h.opacity(1.))
                    // Capped so a stretched drawing never runs into its neighbour.
                    .child(
                        div()
                            .h(px(150.))
                            .max_w(px(340.))
                            .pt(px(6.))
                            .overflow_hidden()
                            .child(art),
                    )
                    .child(div().w_full().h(px(1.)).bg(if selected {
                        linear_gradient(
                            90.,
                            linear_color_stop(brand::soft(), 0.0),
                            linear_color_stop(brand::hot().opacity(0.0), 1.0),
                        )
                    } else {
                        brand::rim().into()
                    }))
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .items_baseline()
                            .child(brand::mono(
                                (i + 1).to_string(),
                                if selected {
                                    brand::soft()
                                } else {
                                    brand::faint()
                                },
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(15.))
                                    .text_color(if selected {
                                        brand::ink()
                                    } else {
                                        brand::muted()
                                    })
                                    .child(rust_i18n::t!(*label).to_string()),
                            ),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        v.update(cx, |this, cx| {
                            this.setup_pick_view(i);
                            cx.notify();
                        });
                    });
                rise(
                    div().flex_none().w(relative(width)).min_w_0().child(panel),
                    cue.at(240. + i as f32 * 70., 700.),
                    16.,
                )
            })
            .collect::<Vec<_>>();

        let toggles = [
            (
                "setup-sidebar",
                self.state.settings.show_sidebar,
                "getting_started_sidebar_title",
                Action::ToggleSidebar,
            ),
            (
                "setup-preview",
                self.state.settings.show_inspector,
                "getting_started_preview_title",
                Action::ToggleInspector,
            ),
            (
                "setup-hidden",
                self.state.settings.show_hidden,
                "getting_started_hidden_title",
                Action::ToggleHidden,
            ),
        ]
        .into_iter()
        .map(|(id, on, title, action)| {
            let v = view.clone();
            h_flex()
                .id(id)
                .gap(px(12.))
                .items_center()
                .cursor_pointer()
                .child(switch(id, on, animate))
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(if on { brand::ink() } else { brand::muted() })
                        .child(rust_i18n::t!(title).to_string()),
                )
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    let action = action.clone();
                    v.update(cx, |this, cx| {
                        this.process_actions([action]);
                        cx.notify();
                    });
                })
        })
        .collect::<Vec<_>>();

        v_flex()
            .w_full()
            .gap(px(48.))
            .child(rise(
                headline(
                    rust_i18n::t!("getting_started_space_title").to_string(),
                    TITLE,
                ),
                cue.at(0., 800.),
                16.,
            ))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .justify_between()
                    .children(shelf),
            )
            .child(rise(
                h_flex().gap(px(36.)).children(toggles),
                cue.at(560., 700.),
                10.,
            ))
            .into_any_element()
    }
}
