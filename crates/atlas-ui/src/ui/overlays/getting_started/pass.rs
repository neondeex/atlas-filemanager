//! Chapter 4: the membership pass. The choices of the setup printed on a
//! card (name, theme, view, a title earned from the chosen view), revealed out
//! of focus, swept by a foil highlight that later follows the pointer.

use super::profile::avatar;
use super::{headline, rise, Cue};
use crate::app::App;
use crate::ui::icons::{atlas_logo, icon, AtlasIcon};
use crate::ui::overlays::brand;
use atlas_model::settings::ViewMode;
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::{
    div, hsla, linear_color_stop, linear_gradient, point, px, AnyElement, BoxShadow, Context,
    MouseButton, MouseMoveEvent,
};
use gpui_component::{h_flex, v_flex};
use std::hash::{Hash, Hasher};

const CARD_W: f32 = 520.;
const CARD_H: f32 = 328.;
const SHEEN_W: f32 = 80.;

/// Title printed on the pass, earned from the chosen view.
fn archetype(mode: &ViewMode) -> &'static str {
    match mode {
        ViewMode::Details => "getting_started_archetype_details",
        ViewMode::Grid => "getting_started_archetype_grid",
        ViewMode::List => "getting_started_archetype_list",
        ViewMode::Miller => "getting_started_archetype_miller",
        ViewMode::Tree => "getting_started_archetype_tree",
    }
}

fn view_label(mode: &ViewMode) -> &'static str {
    match mode {
        ViewMode::Details => "settings_view_details_btn",
        ViewMode::Grid => "settings_view_grid_btn",
        ViewMode::List => "settings_view_list_btn",
        ViewMode::Miller => "settings_view_miller_btn",
        ViewMode::Tree => "settings_view_tree_btn",
    }
}

fn field(label: &str, value: String) -> AnyElement {
    v_flex()
        .gap(px(3.))
        .child(
            brand::mono(
                rust_i18n::t!(label).to_string().to_uppercase(),
                brand::faint(),
            )
            .text_size(px(9.5)),
        )
        .child(
            div()
                .text_size(px(13.5))
                .text_color(brand::ink())
                .child(value),
        )
        .into_any_element()
}

/// A smart-card contact chip, in warm metal.
fn chip() -> AnyElement {
    let line = hsla(25. / 360., 0.5, 0.18, 0.55);
    div()
        .relative()
        .w(px(46.))
        .h(px(36.))
        .rounded(px(8.))
        .overflow_hidden()
        .border_1()
        .border_color(hsla(30. / 360., 0.6, 0.25, 0.6))
        .bg(linear_gradient(
            135.,
            linear_color_stop(hsla(36. / 360., 0.85, 0.78, 1.), 0.0),
            linear_color_stop(hsla(22. / 360., 0.70, 0.46, 1.), 1.0),
        ))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(11.))
                .h(px(1.))
                .bg(line),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(23.))
                .h(px(1.))
                .bg(line),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(22.))
                .w(px(1.))
                .bg(line),
        )
        .child(
            div()
                .absolute()
                .left(px(14.))
                .top(px(11.))
                .w(px(17.))
                .h(px(13.))
                .rounded(px(3.))
                .border_1()
                .border_color(line),
        )
        .into_any_element()
}

impl App {
    pub(super) fn setup_pass(&mut self, cue: Cue, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let name = self.setup_profile_name(cx);
        let mode = self.setup_view_mode();
        let theme = self.state.profiles.active().theme.clone();
        let theme = theme.strip_prefix("Atlas ").unwrap_or(&theme).to_string();
        let number = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.state.profiles.active().id.hash(&mut h);
            h.finish() % 1_000_000
        };
        let since = {
            let date = atlas_core::util::display::format_date(std::time::SystemTime::now());
            match (date.get(0..4), date.get(5..7)) {
                (Some(y), Some(m)) => format!("{m} · {y}"),
                _ => date,
            }
        };

        // Reveal out of focus, then one foil sweep; afterwards the foil follows the pointer.
        let t = cue.at(250., 1100.);
        let sweep = cue.linear(1150., 1250.);
        let sheen_x = if sweep < 1. {
            let e = sweep * sweep * (3. - 2. * sweep);
            -2. * SHEEN_W + (CARD_W + 3. * SHEEN_W) * e
        } else if let Some(p) = self.getting_started_pass_pointer {
            p * CARD_W - SHEEN_W
        } else {
            CARD_W + SHEEN_W
        };
        let sheen = h_flex()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(sheen_x))
            .w(px(SHEEN_W * 2.))
            .child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(hsla(35. / 360., 1., 0.9, 0.0), 0.0),
                linear_color_stop(hsla(35. / 360., 1., 0.9, 0.11), 1.0),
            )))
            .child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(hsla(35. / 360., 1., 0.9, 0.11), 0.0),
                linear_color_stop(hsla(35. / 360., 1., 0.9, 0.0), 1.0),
            )));

        let rings = [150., 220., 290.]
            .iter()
            .fold(div().absolute().inset_0(), |d, s| {
                d.child(
                    div()
                        .absolute()
                        .left(px(400. - s / 2.))
                        .top(px(150. - s / 2.))
                        .size(px(*s))
                        .rounded_full()
                        .border_1()
                        .border_color(hsla(0., 0., 1., 0.045)),
                )
            });

        let content = v_flex()
            .absolute()
            .inset_0()
            .p(px(28.))
            .justify_between()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .items_center()
                            .child(atlas_logo(22.))
                            .child(brand::mono("ATLAS".into(), brand::ink()))
                            .child(brand::mono(
                                rust_i18n::t!("getting_started_pass_label")
                                    .to_string()
                                    .to_uppercase(),
                                brand::muted(),
                            )),
                    )
                    .child(brand::mono(format!("Nº {number:06}"), brand::muted())),
            )
            .child(chip())
            .child(
                h_flex()
                    .items_end()
                    .justify_between()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .max_w(px(330.))
                                    .truncate()
                                    .text_size(px(32.))
                                    .line_height(px(36.))
                                    .font_weight(gpui::FontWeight::LIGHT)
                                    .text_color(brand::ink())
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(brand::soft())
                                    .child(rust_i18n::t!(archetype(&mode)).to_string()),
                            ),
                    )
                    .child(avatar(&name, 44.)),
            )
            .child(
                h_flex()
                    .gap(px(34.))
                    .child(field("getting_started_pass_theme", theme))
                    .child(field(
                        "getting_started_pass_view",
                        rust_i18n::t!(view_label(&mode)).to_string(),
                    ))
                    .child(field("getting_started_pass_since", since)),
            );

        let move_view = view.clone();
        let leave_view = view.clone();
        let card = div()
            .id("setup-pass")
            .relative()
            .flex_none()
            .w(px(CARD_W))
            .h(px(CARD_H))
            .rounded(px(26.))
            .rounded_smoothing_ios()
            .overflow_hidden()
            .border_1()
            .border_color(hsla(0., 0., 1., 0.12))
            .bg(linear_gradient(
                155.,
                linear_color_stop(hsla(22. / 360., 0.40, 0.13, 1.), 0.0),
                linear_color_stop(hsla(0., 0., 0.045, 1.), 0.75),
            ))
            .shadow(vec![
                BoxShadow {
                    color: hsla(0., 0., 0., 0.7).into(),
                    offset: point(px(0.), px(40.)),
                    blur_radius: px(70.),
                    spread_radius: px(-20.),
                    inset: false,
                },
                BoxShadow {
                    color: brand::hot().opacity(0.18).into(),
                    offset: point(px(0.), px(60.)),
                    blur_radius: px(120.),
                    spread_radius: px(-40.),
                    inset: false,
                },
            ])
            // Warm light from the top-right corner, on its own rounded layer so
            // it follows the card's curve (children clip to the box, not the curve).
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(26.))
                    .rounded_smoothing_ios()
                    .bg(linear_gradient(
                        225.,
                        linear_color_stop(brand::hot().opacity(0.42), 0.0),
                        linear_color_stop(brand::hot().opacity(0.0), 0.55),
                    )),
            )
            .child(rings)
            .child(sheen)
            .child(brand::top_rim())
            .child(content)
            .on_mouse_move(move |ev: &MouseMoveEvent, window, cx| {
                let vw = f32::from(window.viewport_size().width);
                let left = (vw - CARD_W) / 2.;
                let p = ((f32::from(ev.position.x) - left) / CARD_W).clamp(0., 1.);
                move_view.update(cx, |this, cx| {
                    this.getting_started_pass_pointer = Some(p);
                    cx.notify();
                });
            })
            .on_hover(move |hovered, _, cx| {
                if !hovered {
                    leave_view.update(cx, |this, cx| {
                        this.getting_started_pass_pointer = None;
                        cx.notify();
                    });
                }
            });
        let card = if t < 1. {
            rise(card, t, 40.).blur(px((1. - t) * 16.))
        } else {
            card
        };

        let enter_view = view.clone();
        let tour_view = view;
        let actions = h_flex()
            .gap(px(12.))
            .items_center()
            .child(
                brand::pill(
                    "getting-started-enter-app",
                    rust_i18n::t!("getting_started_enter").to_string(),
                    Some(
                        div()
                            .font_family("Geist Mono")
                            .text_size(px(12.))
                            .text_color(hsla(0., 0., 0.35, 1.))
                            .child("↵")
                            .into_any_element(),
                    ),
                )
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    enter_view.update(cx, |this, cx| {
                        this.finish_setup(false, cx);
                        cx.notify();
                    });
                }),
            )
            .child(
                brand::ghost(
                    "getting-started-tour",
                    rust_i18n::t!("getting_started_tour").to_string(),
                )
                .gap(px(10.))
                .child(icon(AtlasIcon::ArrowUpRight, 12., brand::muted()))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    tour_view.update(cx, |this, cx| {
                        this.finish_setup(true, cx);
                        cx.notify();
                    });
                }),
            );

        v_flex()
            .w_full()
            .items_center()
            .gap(px(14.))
            .child(rise(
                headline(
                    rust_i18n::t!("getting_started_ready_title", name = name).to_string(),
                    44.,
                )
                .max_w(px(760.))
                .text_align(gpui::TextAlign::Center),
                cue.at(80., 800.),
                14.,
            ))
            .child(div().mt(px(22.)).child(card))
            .child(rise(
                div().mt(px(30.)).child(actions),
                cue.at(1300., 700.),
                10.,
            ))
            .into_any_element()
    }
}
