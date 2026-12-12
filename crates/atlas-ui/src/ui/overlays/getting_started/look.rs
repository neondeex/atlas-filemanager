//! Chapter 2: pick a theme. Theme names set as a column of type on the left,
//! a live miniature of Atlas on the right, painted with the real theme colours
//! over a wallpaper so the glass variants show what they do.

use super::profile::initial;
use super::{glow, headline, rise, switch, Cue, TITLE};
use crate::app::App;
use crate::input::action::Action;
use crate::ui::icons::{icon, AtlasIcon};
use crate::ui::overlays::brand;
use atlas_model::profiles::DEFAULT_THEME;
use gpui::prelude::*;
use gpui::AnimationExt as _;
use gpui::ColorExt as _;
use gpui::{
    div, hsla, linear_color_stop, linear_gradient, point, px, AnyElement, BoxShadow, Context, Hsla,
    MouseButton, SharedString,
};
use gpui_component::{h_flex, v_flex, ActiveTheme as _};

const GLASS: &str = " Glass";

/// A theme and its optional glass twin, shown as one choice.
pub(super) struct Family {
    pub(super) name: String,
    plain: Option<String>,
    glass: Option<String>,
    /// The theme's accent, shown as a dot beside its name.
    accent: Hsla,
}

impl Family {
    /// Display name without the brand prefix.
    fn label(&self) -> &str {
        self.name.strip_prefix("Atlas ").unwrap_or(&self.name)
    }

    fn pick(&self, glass: bool) -> Option<&String> {
        if glass {
            self.glass.as_ref().or(self.plain.as_ref())
        } else {
            self.plain.as_ref().or(self.glass.as_ref())
        }
    }
}

/// The colour with its alpha forced to 1 (glass themes ship translucent fills).
fn opaque(mut c: Hsla) -> Hsla {
    c.alpha = 1.;
    c
}

fn parse(value: &Option<SharedString>, fallback: Hsla) -> Hsla {
    value
        .as_ref()
        .and_then(|v| <Hsla as gpui_component::Colorize>::parse_hex(v).ok())
        .map(opaque)
        .unwrap_or(fallback)
}

pub(super) fn families(cx: &gpui::App) -> Vec<Family> {
    let mut out: Vec<Family> = Vec::new();
    for cfg in gpui_component::ThemeRegistry::global(cx).sorted_themes() {
        let name = cfg.name.to_string();
        if !crate::app::theme::theme_is_available(&name) {
            continue;
        }
        let (base, glass) = match name.strip_suffix(GLASS) {
            Some(base) => (base.to_string(), true),
            None => (name.clone(), false),
        };
        let accent = parse(&cfg.colors.primary, brand::soft());
        let ix = match out.iter().position(|f| f.name == base) {
            Some(ix) => ix,
            None => {
                out.push(Family {
                    name: base,
                    plain: None,
                    glass: None,
                    accent,
                });
                out.len() - 1
            }
        };
        if glass {
            out[ix].glass = Some(name);
        } else {
            out[ix].plain = Some(name);
            out[ix].accent = accent;
        }
    }
    // The default theme's family leads, ahead of the alphabetical rest.
    let default = DEFAULT_THEME.strip_suffix(GLASS).unwrap_or(DEFAULT_THEME);
    if let Some(ix) = out.iter().position(|f| f.name == default) {
        let fam = out.remove(ix);
        out.insert(0, fam);
    }
    out
}

impl App {
    fn active_theme_parts(&self) -> (String, bool) {
        let active = self.state.profiles.active().theme.clone();
        match active.strip_suffix(GLASS) {
            Some(base) => (base.to_string(), true),
            None => (active, false),
        }
    }

    pub(super) fn setup_cycle_theme(&mut self, delta: isize, cx: &mut Context<Self>) {
        let fams = families(cx);
        if fams.is_empty() {
            return;
        }
        let (base, glass) = self.active_theme_parts();
        let ix = fams.iter().position(|f| f.name == base).unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(fams.len() as isize) as usize;
        if let Some(name) = fams[next].pick(glass) {
            self.process_actions([Action::SetTheme(name.clone())]);
            self.getting_started_theme_scroll.scroll_to_item(next);
        }
    }

    pub(super) fn setup_toggle_glass(&mut self, cx: &mut Context<Self>) {
        let (base, glass) = self.active_theme_parts();
        let fams = families(cx);
        let Some(fam) = fams.iter().find(|f| f.name == base) else {
            return;
        };
        let target = if glass { &fam.plain } else { &fam.glass };
        if let Some(name) = target {
            self.process_actions([Action::SetTheme(name.clone())]);
        }
    }

    pub(super) fn setup_look(
        &mut self,
        cue: Cue,
        animate: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let fams = families(cx);
        let (active_base, glass_on) = self.active_theme_parts();
        let active_family = fams.iter().find(|f| f.name == active_base);
        let glass_available = active_family.is_some_and(|f| f.glass.is_some() && f.plain.is_some());

        // A column of names: the chosen one lit and nudged right behind a warm
        // dash, the rest left dim.
        let names = fams
            .iter()
            .enumerate()
            .map(|(i, fam)| {
                let selected = fam.name == active_base;
                let pick = fam.pick(glass_on).cloned();
                let v = view.clone();
                rise(
                    h_flex()
                        .id(SharedString::from(format!("setup-theme-{}", fam.name)))
                        .h(px(34.))
                        .gap(px(12.))
                        .items_center()
                        .cursor_pointer()
                        .when(selected, |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .w(px(18.))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(brand::soft()),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(19.))
                                .font_weight(gpui::FontWeight::LIGHT)
                                .text_color(if selected {
                                    brand::ink()
                                } else {
                                    brand::faint()
                                })
                                .hover(|h| h.text_color(brand::text()))
                                .child(fam.label().to_string()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .size(px(6.))
                                .rounded_full()
                                .bg(fam.accent.opacity(if selected { 1. } else { 0.35 })),
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            if let Some(name) = pick.clone() {
                                v.update(cx, |this, cx| {
                                    this.process_actions([Action::SetTheme(name)]);
                                    cx.notify();
                                });
                            }
                        }),
                    cue.at(200. + i.min(10) as f32 * 30., 600.),
                    8.,
                )
            })
            .collect::<Vec<_>>();

        let left = v_flex()
            .flex_none()
            .w(px(300.))
            .gap(px(30.))
            .child(rise(
                headline(
                    rust_i18n::t!("getting_started_look_title").to_string(),
                    TITLE,
                ),
                cue.at(0., 800.),
                16.,
            ))
            .child(
                v_flex()
                    .id("getting-started-theme-list")
                    .max_h(px(340.))
                    .overflow_y_scroll()
                    .track_scroll(&self.getting_started_theme_scroll)
                    .children(names),
            );

        let theme_name = self.state.profiles.active().theme.clone();
        let window_art = self.mini_window(glass_on, cx);
        let window_art = if animate {
            window_art
                .with_animation(
                    SharedString::from(format!("setup-mini-{theme_name}")),
                    gpui::Animation::new(std::time::Duration::from_millis(420))
                        .with_easing(gpui::ease_out_quint()),
                    |el, t| rise(el, t, 14.),
                )
                .into_any_element()
        } else {
            window_art.into_any_element()
        };

        // Wallpaper: colour behind the window so glass has something to frost.
        let frame = div()
            .relative()
            .w_full()
            .h(px(392.))
            .rounded(px(24.))
            .rounded_smoothing_ios()
            .overflow_hidden()
            .border_1()
            .border_color(brand::rim())
            .bg(linear_gradient(
                160.,
                linear_color_stop(hsla(250. / 360., 0.35, 0.16, 1.), 0.0),
                linear_color_stop(hsla(15. / 360., 0.45, 0.10, 1.), 1.0),
            ))
            // Kept clear of the rounded corners: children clip to the box, not the curve.
            .child(glow(
                200.,
                150.,
                440.,
                300.,
                hsla(255. / 360., 0.9, 0.62, 0.92),
            ))
            .child(glow(420., 330., 480., 200., brand::hot().opacity(0.95)))
            .child(glow(
                560.,
                110.,
                360.,
                210.,
                hsla(190. / 360., 0.9, 0.55, 0.6),
            ))
            .child(
                div()
                    .absolute()
                    // Bleeds off the right edge only, clear of the rounded corners.
                    .left(px(44.))
                    .top(px(40.))
                    .right(px(-60.))
                    .bottom(px(30.))
                    .child(window_art),
            )
            .child(brand::top_rim());

        let glass_view = view.clone();
        let glass_row = h_flex()
            .id("setup-glass")
            .items_center()
            .gap(px(12.))
            .when(!glass_available, |d| d.opacity(0.4))
            .when(glass_available, |d| {
                d.cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        glass_view.update(cx, |this, cx| {
                            this.setup_toggle_glass(cx);
                            cx.notify();
                        });
                    })
            })
            .child(switch("setup-glass", glass_on, animate))
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(if glass_on {
                        brand::ink()
                    } else {
                        brand::muted()
                    })
                    .child(rust_i18n::t!("getting_started_glass").to_string()),
            );

        let right = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(18.))
            .child(frame)
            .child(glass_row);

        h_flex()
            .w_full()
            .items_center()
            .gap(px(48.))
            .child(left)
            .child(rise(right, cue.at(200., 1000.), 24.))
            .into_any_element()
    }

    /// Atlas in miniature, painted with the active theme.
    fn mini_window(&self, glass: bool, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme();
        let bg = theme.background;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let border = theme.border;
        let sidebar_bg = theme.sidebar;
        let sidebar_fg = theme.sidebar_foreground;
        let active = theme.list_active;
        let primary = theme.primary;
        let tab_bar = theme.tab_bar;
        let even = theme.list_even;
        let name = self.state.profiles.active().name.clone();
        let t = |k: &str| rust_i18n::t!(k).to_string();

        let place = |glyph: AtlasIcon, key: &str, on: bool| {
            h_flex()
                .h(px(24.))
                .px(px(8.))
                .gap(px(8.))
                .items_center()
                .rounded(px(6.))
                .when(on, |d| d.bg(active))
                .child(icon(
                    glyph,
                    12.,
                    if on { primary } else { sidebar_fg.opacity(0.7) },
                ))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(if on { fg } else { sidebar_fg })
                        .child(t(key)),
                )
        };
        let sidebar = v_flex()
            .flex_none()
            .w(px(178.))
            .h_full()
            .bg(sidebar_bg)
            .border_r_1()
            .border_color(border)
            .px(px(10.))
            .py(px(12.))
            .gap(px(2.))
            .child(
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .mb(px(12.))
                    .child(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .bg(brand::hot())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9.5))
                            .text_color(hsla(0., 0., 1., 1.))
                            .child(initial(&name)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(name),
                    ),
            )
            .child(
                div()
                    .px(px(8.))
                    .pb(px(4.))
                    .text_size(px(9.5))
                    .text_color(muted)
                    .child(t("sidebar_places").to_uppercase()),
            )
            .child(place(AtlasIcon::House, "sidebar_home", false))
            .child(place(AtlasIcon::Monitor, "sidebar_desktop", false))
            .child(place(AtlasIcon::Folder, "sidebar_documents", true))
            .child(place(AtlasIcon::Download, "sidebar_downloads", false))
            .child(place(AtlasIcon::Image, "sidebar_pictures", false))
            .child(
                v_flex()
                    .mt(px(14.))
                    .px(px(8.))
                    .gap(px(6.))
                    .child(
                        h_flex()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(sidebar_fg)
                            .child("C:\\")
                            .child(div().text_color(muted).text_size(px(9.5)).child("412 GB")),
                    )
                    .child(
                        div()
                            .h(px(3.))
                            .rounded_full()
                            .bg(fg.opacity(0.12))
                            .child(div().w(px(64.)).h_full().rounded_full().bg(primary)),
                    ),
            );

        let rows: [(AtlasIcon, &str, &str, &str); 7] = [
            (AtlasIcon::Folder, "design-system", "—", "2026-12-10 09:41"),
            (AtlasIcon::Folder, "lisbon-trip", "—", "2026-12-08 18:12"),
            (
                AtlasIcon::File,
                "budget-2026.xlsx",
                "48 KB",
                "2026-12-09 11:05",
            ),
            (AtlasIcon::Image, "cover.png", "2.4 MB", "2026-12-07 16:30"),
            (AtlasIcon::TextFile, "notes.md", "6 KB", "2026-12-06 08:02"),
            (AtlasIcon::Video, "launch.mp4", "182 MB", "2026-12-02 21:47"),
            (AtlasIcon::File, "atlas.fig", "12 MB", "2026-11-28 10:15"),
        ];
        let list = rows
            .iter()
            .enumerate()
            .fold(v_flex(), |col, (i, (glyph, file, size, date))| {
                let selected = i == 2;
                col.child(
                    h_flex()
                        .h(px(26.))
                        .px(px(14.))
                        .gap(px(10.))
                        .items_center()
                        .when(i % 2 == 1, |d| d.bg(even))
                        .when(selected, |d| d.bg(active))
                        .child(icon(
                            *glyph,
                            12.,
                            if matches!(glyph, AtlasIcon::Folder) {
                                primary
                            } else {
                                muted
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(11.5))
                                .text_color(fg)
                                .child(*file),
                        )
                        .child(
                            div()
                                .w(px(64.))
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child(*size),
                        )
                        .child(
                            div()
                                .w(px(116.))
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child(*date),
                        ),
                )
            });

        let main = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                h_flex()
                    .h(px(34.))
                    .px(px(10.))
                    .gap(px(6.))
                    .items_end()
                    .bg(tab_bar)
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .h(px(26.))
                            .px(px(10.))
                            .gap(px(6.))
                            .items_center()
                            .rounded_t(px(8.))
                            .bg(opaque(bg))
                            .child(icon(AtlasIcon::Folder, 11., primary))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(fg)
                                    .child(t("sidebar_documents")),
                            ),
                    )
                    .child(div().pb(px(6.)).child(icon(AtlasIcon::Plus, 11., muted))),
            )
            .child(
                h_flex()
                    .h(px(32.))
                    .px(px(12.))
                    .gap(px(8.))
                    .items_center()
                    .child(icon(AtlasIcon::ArrowLeft, 11., muted))
                    .child(icon(AtlasIcon::ArrowRight, 11., muted.opacity(0.5)))
                    .child(icon(AtlasIcon::ArrowUp, 11., muted))
                    .child(
                        h_flex()
                            .ml(px(6.))
                            .flex_1()
                            .h(px(22.))
                            .px(px(8.))
                            .gap(px(6.))
                            .items_center()
                            .rounded(px(6.))
                            .bg(fg.opacity(0.05))
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child("C:")
                            .child("›")
                            .child("Users")
                            .child("›")
                            .child(div().text_color(fg).child(t("sidebar_documents"))),
                    ),
            )
            .child(
                h_flex()
                    .h(px(24.))
                    .px(px(14.))
                    .gap(px(10.))
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .text_size(px(10.))
                    .text_color(muted)
                    .child(div().w(px(12.)))
                    .child(div().flex_1().text_color(primary).child(t("column_name")))
                    .child(div().w(px(64.)).child(t("column_size")))
                    .child(div().w(px(116.)).child(t("column_modified"))),
            )
            .child(list);

        let shell = h_flex()
            .size_full()
            .rounded(px(14.))
            .overflow_hidden()
            .border_1()
            .border_color(border)
            .bg(bg)
            .shadow(vec![BoxShadow {
                color: hsla(0., 0., 0., 0.5).into(),
                offset: point(px(0.), px(24.)),
                blur_radius: px(48.),
                spread_radius: px(-12.),
                inset: false,
            }])
            .child(sidebar)
            .child(main);
        if glass {
            shell.backdrop_blur(px(26.))
        } else {
            // Solid themes: an opaque base so the wallpaper never shows through.
            div()
                .size_full()
                .rounded(px(14.))
                .bg(opaque(bg))
                .child(shell)
        }
    }
}
