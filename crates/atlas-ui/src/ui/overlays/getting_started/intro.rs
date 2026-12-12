//! Chapter 0: the opening. Logo under a sunrise, a two-tone line, and the
//! first lesson of the app disguised as a greeting: press Enter.

use super::{glow, rise, Cue};
use crate::app::App;
use crate::ui::icons::atlas_logo;
use crate::ui::overlays::brand;
use crate::ui::overlays::keycap::{keycap, CapSize};
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::{div, hsla, px, AnyElement, Context, HighlightStyle, MouseButton, StyledText};
use gpui_component::{h_flex, v_flex};

impl App {
    pub(super) fn setup_intro(&mut self, cue: Cue, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();

        // Concentric hairline orbits around the mark.
        let orbit = |size: f32, alpha: f32| {
            div()
                .absolute()
                .left(px(160. - size / 2.))
                .top(px(160. - size / 2.))
                .size(px(size))
                .rounded_full()
                .border_1()
                .border_color(hsla(0., 0., 1., alpha))
        };
        let ring_t = cue.at(0., 1600.);
        let mark = div()
            .relative()
            .size(px(320.))
            .flex()
            .items_center()
            .justify_center()
            .child(glow(
                160.,
                160.,
                300.,
                300.,
                brand::hot().opacity(0.30 * ring_t),
            ))
            .child(orbit(130. + 40. * ring_t, 0.07 * ring_t))
            .child(orbit(210. + 60. * ring_t, 0.05 * ring_t))
            .child(orbit(300. + 20. * ring_t, 0.03 * ring_t))
            .child(
                div()
                    .absolute()
                    .left(px(160. + 105. + 30. * ring_t - 3.))
                    .top(px(157.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(brand::soft().opacity(ring_t)),
            )
            .child(rise(div(), cue.at(150., 900.), 10.).child(atlas_logo(84.)));

        let title = rust_i18n::t!("getting_started_intro_title").to_string();
        let tagline = rust_i18n::t!("getting_started_intro_tagline").to_string();
        let split = title.len();
        let line = format!("{title} {tagline}");
        let headline = StyledText::new(line.clone()).with_highlights([
            (
                0..split,
                HighlightStyle {
                    color: Some(brand::ink()),
                    ..Default::default()
                },
            ),
            (
                split..line.len(),
                HighlightStyle {
                    color: Some(brand::faint()),
                    ..Default::default()
                },
            ),
        ]);

        let start = h_flex()
            .id("getting-started-enter")
            .items_center()
            .gap(px(16.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(18.))
            .cursor_pointer()
            .hover(|h| h.bg(brand::wash()))
            .child(keycap("Enter  ↵", false, CapSize::Large))
            .child(
                div()
                    .text_size(px(15.))
                    .text_color(brand::muted())
                    .child(rust_i18n::t!("getting_started_intro_cta").to_string()),
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                view.update(cx, |this, cx| {
                    this.setup_go(1, cx);
                    cx.notify();
                });
            });

        v_flex()
            .items_center()
            .child(div().mt(px(-40.)).child(mark))
            .child(rise(
                div()
                    .mt(px(18.))
                    .max_w(px(820.))
                    .text_align(gpui::TextAlign::Center)
                    .text_size(px(50.))
                    .line_height(px(58.))
                    .font_weight(gpui::FontWeight::LIGHT)
                    .child(headline),
                cue.at(480., 900.),
                18.,
            ))
            .child(rise(
                div().mt(px(52.)).child(start),
                cue.at(1050., 700.),
                10.,
            ))
            .into_any_element()
    }
}
