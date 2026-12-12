//! Chapter 1: name the profile. One big field, a few suggestions, and an
//! avatar in orbit that answers every keystroke.

use super::{glow, headline, rise, Cue, TITLE};
use crate::app::App;
use crate::ui::overlays::brand;
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::Focusable as _;
use gpui::{
    div, hsla, linear_color_stop, linear_gradient, point, px, AnyElement, BoxShadow, Context,
    MouseButton, SharedString, Window,
};
use gpui_component::{h_flex, v_flex};

/// First letter of a name, for avatars.
pub(super) fn initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "A".into())
}

/// Warm gradient disc with the profile initial, as in the sidebar switcher.
pub(super) fn avatar(name: &str, size: f32) -> AnyElement {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            145.,
            linear_color_stop(hsla(28. / 360., 1., 0.66, 1.), 0.0),
            linear_color_stop(brand::hot(), 1.0),
        ))
        .shadow(vec![
            BoxShadow {
                color: hsla(0., 0., 1., 0.35).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
            BoxShadow {
                color: brand::hot().opacity(0.35).into(),
                offset: point(px(0.), px(size * 0.15)),
                blur_radius: px(size * 0.5),
                spread_radius: px(-size * 0.1),
                inset: false,
            },
        ])
        .text_size(px(size * 0.42))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(hsla(0., 0., 1., 1.))
        .child(initial(name))
        .into_any_element()
}

impl App {
    pub(super) fn setup_profile(
        &mut self,
        cue: Cue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = self.getting_started_profile_input(window, cx);
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let name = self.setup_profile_name(cx);

        let underline = div().w_full().h(px(2.)).rounded_full().bg(if focused {
            linear_gradient(
                90.,
                linear_color_stop(brand::soft(), 0.0),
                linear_color_stop(brand::hot().opacity(0.0), 1.0),
            )
        } else {
            brand::rim().into()
        });

        let field = v_flex()
            .w_full()
            .max_w(px(520.))
            .gap(px(6.))
            .child(
                div().h(px(64.)).flex().items_center().child(
                    crate::ui::text_input::flat(&input)
                        .h(px(60.))
                        .text_size(px(40.))
                        // The input's own line height is sized for body text.
                        .line_height(px(52.))
                        .text_color(brand::ink())
                        .px_0(),
                ),
            )
            .child(underline);

        let suggestions = rust_i18n::t!("getting_started_profile_suggestions").to_string();
        let chips = suggestions
            .split('|')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|label| {
                let value = label.to_string();
                let input = input.clone();
                let selected = value == name;
                div()
                    .id(SharedString::from(format!("setup-name-{label}")))
                    .text_size(px(15.))
                    .text_color(if selected {
                        brand::soft()
                    } else {
                        brand::faint()
                    })
                    .cursor_pointer()
                    .hover(|h| h.text_color(brand::ink()))
                    .child(label.to_string())
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        let value = value.clone();
                        input.update(cx, |state, cx| state.set_value(value, window, cx));
                    })
            })
            .collect::<Vec<_>>();

        let left = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(22.))
            .child(rise(
                headline(
                    rust_i18n::t!("getting_started_profile_title").to_string(),
                    TITLE,
                ),
                cue.at(0., 800.),
                16.,
            ))
            .child(rise(
                div().mt(px(26.)).child(field),
                cue.at(200., 800.),
                12.,
            ))
            .child(rise(
                h_flex().gap(px(22.)).flex_wrap().children(chips),
                cue.at(340., 800.),
                10.,
            ));

        // Avatar in orbit: hairline rings, a warm bloom, the live initial.
        let t = cue.at(200., 1200.);
        let ring = |size: f32, alpha: f32| {
            div()
                .absolute()
                .left(px(190. - size / 2.))
                .top(px(190. - size / 2.))
                .size(px(size))
                .rounded_full()
                .border_1()
                .border_color(hsla(0., 0., 1., alpha * t))
        };
        let orbit = div()
            .relative()
            .size(px(380.))
            .child(glow(190., 200., 380., 380., brand::hot().opacity(0.30 * t)))
            .child(ring(370., 0.035))
            .child(ring(280., 0.055))
            .child(ring(196., 0.08))
            .child(
                div()
                    .absolute()
                    .left(px(190. + 98. - 4.))
                    .top(px(190. - 4.))
                    .size(px(8.))
                    .rounded_full()
                    .bg(brand::soft().opacity(t)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(190. - 140. * 0.71 - 3.))
                    .top(px(190. + 140. * 0.71 - 3.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(brand::muted().opacity(0.6 * t)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(190. - 60.))
                    .top(px(190. - 60.))
                    .child(avatar(&name, 120.)),
            );

        let right = div().flex_none().w(px(380.)).child(orbit);

        h_flex()
            .w_full()
            .items_center()
            .gap(px(48.))
            .child(left)
            .child(rise(right, t, 24.))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::initial;

    #[test]
    fn avatar_initial_skips_symbols_and_uppercases() {
        assert_eq!(initial("work"), "W");
        assert_eq!(initial("  #ñandú"), "Ñ");
        assert_eq!(initial("—"), "A");
    }
}
