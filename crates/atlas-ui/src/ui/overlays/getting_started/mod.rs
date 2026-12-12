//! First-run setup: a full-bleed stage in five chapters.
//!
//! Intro → Profile → Look → Space → Pass. One decision per chapter, every
//! choice applied live, everything reachable from the keyboard. Each chapter
//! enters with a short staggered choreography ([`Cue`]); a warm light travels
//! across the stage between chapters, and the setup ends on a membership pass
//! that dissolves into the app.

mod intro;
mod look;
mod pass;
mod profile;
mod space;

use super::brand;
use super::keycap::{keycap, listen_modifiers, CapSize};
use crate::app::App;
use crate::input::action::Action;
use crate::ui::icons::{atlas_logo, icon, AtlasIcon};
use atlas_model::settings::ViewMode;
use gpui::prelude::*;
use gpui::ColorExt as _;
use gpui::{
    deferred, div, hsla, linear_color_stop, linear_gradient, point, px, AnyElement, Context,
    Entity, FocusHandle, Hsla, KeyDownEvent, MouseButton, SharedString, Window,
};
use gpui::{AnimationExt as _, Focusable as _};
use gpui_component::input::InputState;
use gpui_component::{h_flex, v_flex};
use std::time::Instant;

pub(crate) const SETUP_PROFILE_STEP: usize = 1;
const LOOK_STEP: usize = 2;
const SPACE_STEP: usize = 3;
const PASS_STEP: usize = 4;
const STEPS: usize = 5;
const EXIT_MS: f32 = 850.;
/// Longest entrance in any chapter (the pass sheen); frames stop after it.
const SETTLE_MS: f32 = 2400.;

/// View modes offered by the setup; the position is the keyboard digit.
pub(super) const VIEW_MODES: [(ViewMode, &str); 4] = [
    (ViewMode::Details, "settings_view_details_btn"),
    (ViewMode::Grid, "settings_view_grid_btn"),
    (ViewMode::List, "settings_view_list_btn"),
    (ViewMode::Miller, "settings_view_miller_btn"),
];

/// Stage black: a hair warmer than the brand ink so the glow reads as light.
fn stage_bg() -> Hsla {
    hsla(20. / 360., 0.12, 0.025, 1.0)
}

/// Entrance clock of the open chapter. Infinite when motion is off, so every
/// element is simply in place.
#[derive(Clone, Copy)]
pub(super) struct Cue {
    ms: f32,
}

impl Cue {
    /// Eased 0→1 progress of an element that starts `delay` ms into the chapter.
    pub(super) fn at(self, delay: f32, duration: f32) -> f32 {
        let t = ((self.ms - delay) / duration).clamp(0., 1.);
        1. - (1. - t).powi(3)
    }

    /// Linear 0→1 progress, for sweeps that should not decelerate.
    pub(super) fn linear(self, delay: f32, duration: f32) -> f32 {
        ((self.ms - delay) / duration).clamp(0., 1.)
    }

    pub(super) fn animating(self) -> bool {
        self.ms.is_finite()
    }
}

/// Rise `distance` px into place while fading in.
pub(super) fn rise<E: Styled>(el: E, t: f32, distance: f32) -> E {
    el.opacity(t)
        .paint_offset(point(px(0.), px(distance * (1. - t))))
}

/// Size of the chapter titles: two words each, so they can be big.
pub(super) const TITLE: f32 = 64.;

/// Large light headline.
pub(super) fn headline(text: String, size: f32) -> gpui::Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.1).round()))
        .font_weight(gpui::FontWeight::LIGHT)
        .text_color(brand::ink())
        .child(text)
}

pub(super) use brand::glow;

/// iOS-style switch; the knob slides when `on` flips.
pub(super) fn switch(id: &str, on: bool, animate: bool) -> AnyElement {
    let (from, to) = if on { (2., 18.) } else { (18., 2.) };
    let knob = div()
        .absolute()
        .top(px(2.))
        .size(px(16.))
        .rounded_full()
        .bg(if on {
            hsla(0., 0., 1., 1.)
        } else {
            brand::text()
        })
        .shadow(vec![gpui::BoxShadow {
            color: hsla(0., 0., 0., 0.45).into(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: false,
        }]);
    let knob = if animate {
        knob.with_animation(
            SharedString::from(format!("{id}-knob-{on}")),
            gpui::Animation::new(std::time::Duration::from_millis(220))
                .with_easing(gpui::ease_out_quint()),
            move |k, t| k.left(px(from + (to - from) * t)),
        )
        .into_any_element()
    } else {
        knob.left(px(to)).into_any_element()
    };
    div()
        .relative()
        .flex_none()
        .w(px(36.))
        .h(px(20.))
        .rounded_full()
        .border_1()
        .border_color(if on {
            brand::soft().opacity(0.6)
        } else {
            brand::rim()
        })
        .bg(if on {
            linear_gradient(
                90.,
                linear_color_stop(brand::hot(), 0.0),
                linear_color_stop(brand::soft(), 1.0),
            )
        } else {
            hsla(0., 0., 1., 0.08).into()
        })
        .child(knob)
        .into_any_element()
}

/// The chapter number, huge and barely there, cropped by the bottom-left
/// corner of the stage. It replaces any "02 — Look" label.
fn numeral(step: usize, cue: Cue) -> AnyElement {
    let t = cue.at(0., 1400.);
    div()
        .absolute()
        .left(px(-34.))
        .bottom(px(-210.))
        .text_size(px(560.))
        .line_height(px(560.))
        .font_weight(gpui::FontWeight::EXTRA_LIGHT)
        .text_color(hsla(0., 0., 1., 0.035 * t))
        .paint_offset(point(px(0.), px(60. * (1. - t))))
        .child(step.to_string())
        .into_any_element()
}

/// Where the warm light sits for each chapter, as fractions of the stage.
fn light_anchor(step: usize) -> (f32, f32) {
    match step {
        0 => (0.50, 1.04),
        SETUP_PROFILE_STEP => (0.76, 0.62),
        LOOK_STEP => (0.68, 1.02),
        SPACE_STEP => (0.30, 1.06),
        _ => (0.50, 0.58),
    }
}

impl App {
    pub(crate) fn render_getting_started(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let animate = !self.state.settings.disable_animations && !cx.reduce_motion();
        let exit = match self.state.overlay.getting_started_exit_since {
            Some(since) => {
                let p = since.elapsed().as_secs_f32() * 1000. / EXIT_MS;
                if p >= 1. {
                    self.close_getting_started();
                    // One more frame so focus moves on to the app right away.
                    window.request_animation_frame();
                    return div().into_any_element();
                }
                Some(p)
            }
            None => None,
        };
        let step = self.state.overlay.getting_started_step.min(STEPS - 1);
        // First run opens the setup from startup: start the clock on first paint.
        let since = *self
            .state
            .overlay
            .getting_started_step_since
            .get_or_insert_with(Instant::now);
        let cue = Cue {
            ms: if animate {
                since.elapsed().as_secs_f32() * 1000.
            } else {
                f32::INFINITY
            },
        };
        let view_moving = animate && step == SPACE_STEP && self.setup_view_swap() < 1.;
        if exit.is_some() || cue.ms < SETTLE_MS || view_moving {
            window.request_animation_frame();
        }

        let focus = self.overlay_focus(cx);
        let content = match step {
            0 => self.setup_intro(cue, cx),
            SETUP_PROFILE_STEP => self.setup_profile(cue, window, cx),
            LOOK_STEP => self.setup_look(cue, animate, cx),
            SPACE_STEP => self.setup_space(cue, animate, cx),
            _ => self.setup_pass(cue, cx),
        };

        let stage = div()
            .id("getting-started-stage")
            .absolute()
            .inset_0()
            .size_full()
            .overflow_hidden()
            .occlude()
            .bg(stage_bg())
            .text_color(brand::ink())
            .track_focus(&focus)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| {
                if this.setup_key(ev, cx) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(self.setup_ambient(step, cue, window))
            .when(step > 0 && step < PASS_STEP, |d| {
                d.child(numeral(step, cue))
            })
            .child(
                v_flex()
                    .absolute()
                    .inset_0()
                    .child(self.setup_top_bar(step, cue, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(px(56.))
                            .child(div().w_full().max_w(px(1080.)).child(content)),
                    )
                    .child(self.setup_bottom_bar(step, cue, cx)),
            )
            .when_some(exit, |d, p| {
                // Ease-in: hold the pass on screen a beat, then let it melt away.
                d.opacity(1. - p * p).blur(px(14. * p))
            });

        deferred(listen_modifiers(stage)).into_any_element()
    }

    /// Keyboard map of the stage. Returns whether the key was consumed.
    fn setup_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        // While dissolving, swallow keys so nothing reaches the app half-revealed.
        if self.state.overlay.getting_started_exit_since.is_some() {
            return true;
        }
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        let step = self.state.overlay.getting_started_step;
        let typing = step == SETUP_PROFILE_STEP;
        match ks.key.as_str() {
            "escape" => self.finish_setup(false, cx),
            "enter" if step >= PASS_STEP => self.finish_setup(false, cx),
            "enter" => self.setup_go(step + 1, cx),
            "right" if !typing && step < PASS_STEP => self.setup_go(step + 1, cx),
            "left" if !typing && step > 0 => self.setup_go(step - 1, cx),
            "up" | "down" if step == LOOK_STEP => {
                self.setup_cycle_theme(if ks.key == "up" { -1 } else { 1 }, cx)
            }
            "g" if step == LOOK_STEP => self.setup_toggle_glass(cx),
            "1" | "2" | "3" | "4" if step == SPACE_STEP => {
                self.setup_pick_view(ks.key.parse::<usize>().unwrap_or(1) - 1);
            }
            _ => return false,
        }
        true
    }

    /// Move to chapter `target`, saving the profile name on the way out of it.
    pub(super) fn setup_go(&mut self, target: usize, cx: &mut Context<Self>) {
        let current = self.state.overlay.getting_started_step;
        let target = target.min(STEPS - 1);
        if target == current {
            return;
        }
        if current == SETUP_PROFILE_STEP {
            self.submit_getting_started_profile_name(cx);
        }
        self.state.overlay.getting_started_from_step = current;
        self.state.overlay.getting_started_step = target;
        self.state.overlay.getting_started_step_since = Some(Instant::now());
    }

    /// Leave the setup; `tour` opens the guide underneath the dissolving stage.
    pub(super) fn finish_setup(&mut self, tour: bool, cx: &mut Context<Self>) {
        self.submit_getting_started_profile_name(cx);
        self.process_actions([Action::FinishGettingStarted]);
        if tour {
            self.process_actions([Action::OpenGuide(0)]);
        }
    }

    pub(crate) fn close_getting_started(&mut self) {
        self.mark_getting_started_seen();
        self.state.overlay.show_getting_started = false;
        self.state.overlay.getting_started_exit_since = None;
        self.getting_started_profile_input = None;
    }

    pub(crate) fn mark_getting_started_seen(&mut self) {
        if !self.state.settings.getting_started_seen {
            self.state.settings.getting_started_seen = true;
            atlas_core::util::config::save_settings(&self.state.settings);
        }
    }

    fn submit_getting_started_profile_name(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.getting_started_profile_input.clone() else {
            return;
        };
        let value = input.read(cx).value().trim().to_string();
        if !value.is_empty() && value != self.state.profiles.active().name {
            self.rename_active_profile(value);
        }
    }

    pub(super) fn getting_started_profile_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = &self.getting_started_profile_input {
            return input.clone();
        }
        let name = self.state.profiles.active().name.clone();
        let input = crate::ui::text_input::single_line(
            window,
            cx,
            rust_i18n::t!("getting_started_profile_placeholder").to_string(),
            name,
        );
        // The avatar and the pass follow the name as it is typed.
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        self.getting_started_profile_input = Some(input.clone());
        input
    }

    pub(crate) fn getting_started_profile_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        self.getting_started_profile_input(window, cx)
            .read(cx)
            .focus_handle(cx)
    }

    /// Name being typed, or the active profile's name.
    pub(super) fn setup_profile_name(&self, cx: &gpui::App) -> String {
        self.getting_started_profile_input
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| self.state.profiles.active().name.clone())
    }

    pub(super) fn setup_view_mode(&self) -> ViewMode {
        self.state
            .active_tab_data()
            .map(|tab| tab.view_mode.clone())
            .unwrap_or_else(|| self.state.settings.view_mode.clone())
    }

    /// Warm light drifting between chapter anchors.
    fn setup_ambient(&self, step: usize, cue: Cue, window: &Window) -> AnyElement {
        let size = window.viewport_size();
        let (vw, vh) = (f32::from(size.width), f32::from(size.height));
        let from = light_anchor(self.state.overlay.getting_started_from_step.min(STEPS - 1));
        let to = light_anchor(step);
        let t = if cue.animating() {
            cue.at(0., 1400.)
        } else {
            1.
        };
        let x = (from.0 + (to.0 - from.0) * t) * vw;
        let y = (from.1 + (to.1 - from.1) * t) * vh;
        let core = (vw * 0.9).clamp(720., 1500.);

        div()
            .absolute()
            .inset_0()
            .child(glow(x, y, core, core * 0.62, brand::hot().opacity(0.34)))
            .child(glow(
                x + core * 0.12,
                y - core * 0.04,
                core * 0.42,
                core * 0.24,
                hsla(35. / 360., 1., 0.72, 0.14),
            ))
            // Keep the top of the stage in deep shadow for the chapter bar.
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(hsla(0., 0., 0., 0.55), 0.0),
                linear_color_stop(hsla(0., 0., 0., 0.0), 0.35),
            )))
            .into_any_element()
    }

    /// Top bar: the mark, the chapter track, and the way out. No words but "Skip".
    fn setup_top_bar(&self, step: usize, cue: Cue, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        // One dot per chapter; the open one stretches into a lit pill, and the
        // stretch travels from the chapter we came from.
        let from = self.state.overlay.getting_started_from_step;
        let t = cue.at(0., 520.);
        let span = |open: usize, n: usize| if open == n { 28. } else { 6. };
        let track = (1..STEPS).fold(h_flex().items_center().gap(px(7.)), |row, n| {
            let w = span(from, n) + (span(step, n) - span(from, n)) * t;
            let fill: gpui::Background = if n == step {
                linear_gradient(
                    90.,
                    linear_color_stop(brand::hot(), 0.0),
                    linear_color_stop(brand::soft(), 1.0),
                )
            } else if n < step {
                brand::soft().opacity(0.7).into()
            } else {
                hsla(0., 0., 1., 0.16).into()
            };
            let v = view.clone();
            row.child(
                div()
                    .id(SharedString::from(format!("setup-chapter-{n}")))
                    .py(px(10.))
                    .when(n != step && n <= step + 1, |d| {
                        d.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                v.update(cx, |this, cx| {
                                    this.setup_go(n, cx);
                                    cx.notify();
                                });
                            })
                    })
                    .child(div().w(px(w)).h(px(6.)).rounded_full().bg(fill)),
            )
        });
        let track_t = if step == 0 {
            0.
        } else {
            cue.at(0., 500.).max(0.6)
        };

        let skip_view = view;
        h_flex()
            .flex_none()
            .h(px(76.))
            .px(px(36.))
            .items_center()
            .justify_between()
            .child(h_flex().w(px(220.)).child(atlas_logo(18.)))
            .child(div().opacity(track_t).child(track))
            .child(
                h_flex().w(px(220.)).justify_end().child(
                    h_flex()
                        .id("getting-started-skip")
                        .items_center()
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded_full()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(brand::muted())
                        .hover(|h| h.bg(brand::wash()).text_color(brand::ink()))
                        .child(rust_i18n::t!("getting_started_secondary").to_string())
                        .child(keycap("Esc", false, CapSize::Small))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            skip_view.update(cx, |this, cx| {
                                this.finish_setup(false, cx);
                                cx.notify();
                            });
                        }),
                ),
            )
            .into_any_element()
    }

    fn setup_bottom_bar(&self, step: usize, cue: Cue, cx: &mut Context<Self>) -> AnyElement {
        let bar = h_flex()
            .flex_none()
            .h(px(92.))
            .px(px(36.))
            .items_center()
            .justify_between();
        // The intro and the pass carry their own call to action.
        if step == 0 || step >= PASS_STEP {
            return bar.into_any_element();
        }
        let view = cx.entity();
        let back_view = view.clone();

        bar.opacity(cue.at(250., 600.))
            .child(
                h_flex()
                    .id("getting-started-back")
                    .items_center()
                    .gap(px(8.))
                    .h(px(36.))
                    .px(px(14.))
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(brand::muted())
                    .hover(|h| h.bg(brand::wash()).text_color(brand::ink()))
                    .child(icon(AtlasIcon::ArrowLeft, 12., brand::muted()))
                    .child(rust_i18n::t!("overlay_back").to_string())
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        back_view.update(cx, |this, cx| {
                            let step = this.state.overlay.getting_started_step;
                            this.setup_go(step.saturating_sub(1), cx);
                            cx.notify();
                        });
                    }),
            )
            .child(
                brand::pill(
                    "getting-started-primary",
                    rust_i18n::t!("getting_started_next").to_string(),
                    Some(
                        icon(AtlasIcon::ArrowRight, 13., hsla(0., 0., 0.04, 1.)).into_any_element(),
                    ),
                )
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    view.update(cx, |this, cx| {
                        let step = this.state.overlay.getting_started_step;
                        this.setup_go(step + 1, cx);
                        cx.notify();
                    });
                }),
            )
            .into_any_element()
    }
}
