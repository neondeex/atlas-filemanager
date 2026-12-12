//! Physical keycaps for shortcuts in the first-run setup, the guide and the coach.
//!
//! A cap is a raised key standing on a dark lip. While the user holds a
//! modifier its cap sinks and warms up, so the shortcut on screen answers the
//! hands on the keyboard. Containers that show caps must re-render on
//! modifier changes: see [`listen_modifiers`].

use super::brand;
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::{
    div, hsla, linear_color_stop, linear_gradient, point, px, AnyElement, BoxShadow, Keystroke,
    Modifiers, SharedString,
};
use gpui_component::h_flex;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CapSize {
    Small,
    Medium,
    Large,
}

impl CapSize {
    fn height(self) -> f32 {
        match self {
            CapSize::Small => 22.,
            CapSize::Medium => 30.,
            CapSize::Large => 50.,
        }
    }
    fn text(self) -> f32 {
        match self {
            CapSize::Small => 10.5,
            CapSize::Medium => 12.,
            CapSize::Large => 15.,
        }
    }
    fn lip(self) -> f32 {
        match self {
            CapSize::Small => 2.,
            CapSize::Medium => 3.,
            CapSize::Large => 5.,
        }
    }
    fn radius(self) -> f32 {
        match self {
            CapSize::Small => 6.,
            CapSize::Medium => 8.,
            CapSize::Large => 12.,
        }
    }
    fn gap(self) -> f32 {
        match self {
            CapSize::Small => 4.,
            CapSize::Medium => 6.,
            CapSize::Large => 10.,
        }
    }
}

/// One raised key. `pressed` sinks it onto its lip and lights it warm.
pub(crate) fn keycap(label: impl Into<SharedString>, pressed: bool, size: CapSize) -> AnyElement {
    cap(label, pressed, false, size)
}

/// `primed`: still raised, but ringed in warm light as the next key to hit.
/// The ring is a spread shadow so it never changes the layout.
fn cap(label: impl Into<SharedString>, pressed: bool, primed: bool, size: CapSize) -> AnyElement {
    let h = size.height();
    let lip = size.lip();
    let travel = if pressed { lip - 1. } else { 0. };
    let (top, bottom) = if pressed {
        (
            hsla(22. / 360., 0.30, 0.16, 1.),
            hsla(22. / 360., 0.30, 0.10, 1.),
        )
    } else {
        (hsla(0., 0., 0.17, 1.), hsla(0., 0., 0.105, 1.))
    };
    let mut shadows = vec![
        // The lip: a hard, unblurred step under the cap.
        BoxShadow {
            color: hsla(0., 0., 0.03, 1.).into(),
            offset: point(px(0.), px(lip - travel)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: false,
        },
        // Contact shadow on the desk.
        BoxShadow {
            color: hsla(0., 0., 0., 0.5).into(),
            offset: point(px(0.), px(lip + 3. - travel)),
            blur_radius: px(h * 0.25),
            spread_radius: px(-1.),
            inset: false,
        },
        // Specular along the top edge of the cap.
        BoxShadow {
            color: hsla(0., 0., 1., if pressed { 0.05 } else { 0.09 }).into(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        },
    ];
    if pressed {
        shadows.push(BoxShadow {
            color: brand::hot().opacity(0.32).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(h * 0.6),
            spread_radius: px(0.),
            inset: false,
        });
    }
    if primed {
        shadows.push(BoxShadow {
            color: brand::soft().opacity(0.7).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(2.),
            inset: false,
        });
        shadows.push(BoxShadow {
            color: brand::hot().opacity(0.35).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(h * 0.5),
            spread_radius: px(0.),
            inset: false,
        });
    }
    div()
        .flex_none()
        .h(px(h))
        .min_w(px(h))
        .px(px((h * 0.3).round()))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(size.radius()))
        .border_1()
        .border_color(if pressed {
            brand::soft().opacity(0.55)
        } else {
            hsla(0., 0., 1., 0.11)
        })
        .bg(linear_gradient(
            180.,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        ))
        .shadow(shadows)
        .paint_offset(point(px(0.), px(travel)))
        .font_family("Geist Mono")
        .text_size(px(size.text()))
        .text_color(if pressed {
            brand::soft()
        } else {
            brand::text()
        })
        .child(label.into())
        .into_any_element()
}

/// Human label for a gpui key name.
pub(crate) fn key_label(key: &str) -> String {
    match key {
        "enter" => "Enter".into(),
        "escape" => "Esc".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "space" => "Space".into(),
        "backspace" => "⌫".into(),
        "delete" => "Del".into(),
        "tab" => "Tab".into(),
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => {
            let mut chars = k.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}

/// A shortcut as a row of caps; modifiers that are being held sink.
pub(crate) fn keystroke_caps(ks: &Keystroke, held: Modifiers, size: CapSize) -> AnyElement {
    let mac = cfg!(target_os = "macos");
    let m = &ks.modifiers;
    let mut caps: Vec<(&str, bool)> = Vec::new();
    if m.control {
        caps.push((if mac { "⌃" } else { "Ctrl" }, held.control));
    }
    if m.alt {
        caps.push((if mac { "⌥" } else { "Alt" }, held.alt));
    }
    if m.shift {
        caps.push((if mac { "⇧" } else { "Shift" }, held.shift));
    }
    if m.platform {
        caps.push((if mac { "⌘" } else { "Win" }, held.platform));
    }
    let key = key_label(&ks.key);
    // The main key lights once every modifier is down: "you're one key away".
    let primed = !caps.is_empty() && caps.iter().all(|(_, down)| *down);
    h_flex()
        .flex_none()
        .items_center()
        .gap(px(size.gap()))
        .children(
            caps.into_iter()
                .map(|(label, down)| keycap(label, down, size)),
        )
        .child(cap(key, false, primed, size))
        .into_any_element()
}

/// Re-render the window whenever modifiers change so held caps sink live.
pub(crate) fn listen_modifiers<E: InteractiveElement>(el: E) -> E {
    el.on_modifiers_changed(|_, window, _| window.refresh())
}

#[cfg(test)]
mod tests {
    use super::key_label;

    #[test]
    fn key_labels_read_like_the_keyboard() {
        assert_eq!(key_label("k"), "K");
        assert_eq!(key_label("enter"), "Enter");
        assert_eq!(key_label("escape"), "Esc");
        assert_eq!(key_label("left"), "←");
        assert_eq!(key_label("f5"), "F5");
        assert_eq!(key_label("ñ"), "Ñ");
    }
}
