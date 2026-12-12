//! Feature guide: a short, interactive help overlay.
//!
//! The overlay lists topics phrased as what the user wants to do. "Start" turns
//! a topic into a *coach*: a small card that stays out of the way while the user
//! really does each step. Progress is detected from the `Action`s that flow
//! through `process_actions`, so the shortcut and the manual route (menus,
//! palette, clicks) both count.
//!
//! Shortcuts are drawn as physical keycaps that sink while their modifiers are
//! held. Steps that point at a piece of the window spotlight it: the rest of
//! the app dims for a moment and a warm ring stays on the target. Topics
//! practised to the end are remembered in settings.

use super::brand;
use super::keycap::{keystroke_caps, listen_modifiers, CapSize};
use crate::app::App;
use crate::input::action::Action;
use crate::ui::icons::{icon, AtlasIcon};
use atlas_model::overlay::GuideCoach;
use gpui::prelude::*;
use gpui::AnimationExt as _;
use gpui::ColorExt as _;
use gpui::{
    deferred, div, hsla, linear_color_stop, linear_gradient, point, px, AnyElement, Bounds,
    BoxShadow, Context, Entity, MouseButton, Pixels, SharedString, Window,
};
use gpui_component::{h_flex, v_flex};
use std::time::{Duration, Instant};

struct Step {
    /// Command id whose (remappable) shortcut is shown next to the step.
    command: Option<&'static str>,
    /// Detects the step being done, by shortcut or by any manual route.
    hit: Option<fn(&Action) -> bool>,
    /// Fingerprint of app state; any change means the user did the step, even
    /// through a path that never goes through `process_actions` (bottom bar,
    /// settings page, ...).
    probe: Option<fn(&App) -> u64>,
    /// i18n key of the palette command that does the same, shown as a second route.
    palette: Option<&'static str>,
    /// Offer the optional icon-theme downloads under this step.
    icons: bool,
    /// Guide anchor of the UI this step happens in; the coach spotlights it.
    anchor: Option<&'static str>,
}

struct Topic {
    /// i18n key prefix: `guide_<id>_title|lead|s1..s3`.
    id: &'static str,
    steps: &'static [Step],
}

const fn step(command: Option<&'static str>, hit: fn(&Action) -> bool) -> Step {
    Step {
        command,
        hit: Some(hit),
        probe: None,
        palette: None,
        icons: false,
        anchor: None,
    }
}

const fn read(command: Option<&'static str>) -> Step {
    Step {
        command,
        hit: None,
        probe: None,
        palette: None,
        icons: false,
        anchor: None,
    }
}

impl Step {
    const fn watch(mut self, probe: fn(&App) -> u64) -> Self {
        self.probe = Some(probe);
        self
    }

    const fn icons(mut self) -> Self {
        self.icons = true;
        self
    }

    const fn via(mut self, palette_title_key: &'static str) -> Self {
        self.palette = Some(palette_title_key);
        self
    }

    const fn at(mut self, anchor: &'static str) -> Self {
        self.anchor = Some(anchor);
        self
    }

    fn detectable(&self) -> bool {
        self.hit.is_some() || self.probe.is_some()
    }
}

fn fp<T: std::hash::Hash>(v: &T) -> u64 {
    use std::hash::Hasher as _;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

fn watch_view(app: &App) -> u64 {
    fp(&format!(
        "{:?}",
        app.state.active_tab_data().map(|t| t.view_mode.clone())
    ))
}
fn watch_group(app: &App) -> u64 {
    fp(&format!(
        "{:?}",
        app.state.active_tab_data().map(|t| t.group_by)
    ))
}
fn watch_inspector(app: &App) -> u64 {
    fp(&app.state.settings.show_inspector)
}
fn watch_panes(app: &App) -> u64 {
    fp(&app.state.all_pane_tile_ids().len())
}
fn watch_goto(app: &App) -> u64 {
    fp(&app.state.overlay.show_goto_bar)
}
fn watch_palette(app: &App) -> u64 {
    fp(&app.state.overlay.show_palette)
}
fn watch_settings(app: &App) -> u64 {
    fp(&app.state.overlay.show_settings)
}
fn watch_theme(app: &App) -> u64 {
    fp(&app.state.profiles.active().theme)
}
fn watch_converter(app: &App) -> u64 {
    fp(&app.converter.is_some())
}
fn watch_extensions(app: &App) -> u64 {
    fp(&app.state.ext.show_manager)
}

fn is_noise(a: &Action) -> bool {
    matches!(
        a,
        Action::OpenPalette
            | Action::ClosePalette
            | Action::CloseOverlays
            | Action::OpenGuide(_)
            | Action::CloseGuide
            | Action::SetGuideTopic(_)
            | Action::StartGuideCoach(_)
            | Action::StopGuideCoach
            | Action::DownloadIconTheme(_)
    )
}

static TOPICS: [Topic; 11] = [
    Topic {
        id: "goto",
        steps: &[
            step(Some("nav.goto"), |a| matches!(a, Action::OpenGotoBar)).watch(watch_goto),
            step(None, |a| {
                matches!(a, Action::Navigate { .. } | Action::NavigateLocation { .. })
            }),
        ],
    },
    Topic {
        id: "commands",
        steps: &[
            step(Some("sys.palette"), |a| matches!(a, Action::OpenPalette)).watch(watch_palette),
            step(None, |a| !is_noise(a)),
        ],
    },
    Topic {
        id: "views",
        steps: &[
            step(None, |a| matches!(a, Action::SetViewMode(_)))
                .watch(watch_view)
                .via("cmd_view_grid_title")
                .at(ANCHOR_VIEWS),
            step(None, |a| matches!(a, Action::SetGroupBy(_))).watch(watch_group),
            step(Some("view.inspector"), |a| {
                matches!(a, Action::ToggleInspector)
            })
            .watch(watch_inspector)
            .via("cmd_view_inspector_title"),
        ],
    },
    Topic {
        id: "panes",
        steps: &[
            step(Some("pane.split-h"), |a| {
                matches!(
                    a,
                    Action::SplitHorizontalFocused | Action::SplitVerticalFocused
                )
            })
            .watch(watch_panes)
            .via("cmd_pane_split_h_title"),
            step(Some("tab.new"), |a| {
                matches!(a, Action::NewTabFocused | Action::NewTab(_))
            })
            .watch(watch_panes)
            .via("cmd_tab_new_title"),
            step(Some("pane.close"), |a| {
                matches!(a, Action::CloseFocusedPane)
            })
            .watch(watch_panes)
            .via("cmd_pane_close_title"),
        ],
    },
    Topic {
        id: "convert",
        steps: &[
            read(None),
            step(Some("files.convert"), |a| {
                matches!(a, Action::OpenConverter)
            })
            .watch(watch_converter),
        ],
    },
    Topic {
        id: "analyze",
        steps: &[
            read(None).at(ANCHOR_DRIVES),
            step(None, |a| matches!(a, Action::OpenSpaceLens { .. })).at(ANCHOR_DRIVES),
        ],
    },
    Topic {
        id: "vault",
        steps: &[read(None), read(None), read(None)],
    },
    Topic {
        id: "tags",
        steps: &[
            step(None, |a| {
                matches!(
                    a,
                    Action::OpenCreateTagOverlay { .. } | Action::CreateTag { .. }
                )
            })
            .at(ANCHOR_TAGS),
            step(None, |a| matches!(a, Action::AssignTagToFiles { .. })),
            step(None, |a| matches!(a, Action::OpenTagResults { .. })).at(ANCHOR_TAGS),
        ],
    },
    Topic {
        id: "cloud",
        steps: &[read(None).at(ANCHOR_CLOUD), read(None), read(None)],
    },
    Topic {
        id: "themes",
        steps: &[
            step(Some("sys.settings"), |a| matches!(a, Action::OpenSettings)).watch(watch_settings),
            step(None, |a| matches!(a, Action::SetTheme(_))).watch(watch_theme),
            step(None, |a| matches!(a, Action::DownloadIconTheme(_))).icons(),
        ],
    },
    Topic {
        id: "extensions",
        steps: &[
            step(Some("ext.manager"), |a| matches!(a, Action::OpenExtManager))
                .watch(watch_extensions)
                .via("ext_manager_title"),
            read(None),
            read(None),
        ],
    },
];

/// Bottom-bar view switcher of the focused pane.
pub(crate) const ANCHOR_VIEWS: &str = "views";
/// Sidebar sections, header and (as `<id>:body`) their rows.
pub(crate) const ANCHOR_DRIVES: &str = "drives";
pub(crate) const ANCHOR_TAGS: &str = "tags";
pub(crate) const ANCHOR_CLOUD: &str = "cloud";

/// `on_prepaint_child` recorder publishing `id`'s window bounds for the coach
/// spotlight. Writes only when the bounds moved, so steady frames stay free.
pub(crate) fn guide_anchor(
    id: &'static str,
    view: &Entity<App>,
) -> impl Fn(Bounds<Pixels>, &mut Window, &mut gpui::App) + 'static {
    let view = view.clone();
    move |bounds, _, cx| {
        if view.read(cx).guide_anchors.get(id) != Some(&bounds) {
            view.update(cx, |this, _| {
                this.guide_anchors.insert(id, bounds);
            });
        }
    }
}

fn tr(id: &str, part: &str) -> String {
    let key = format!("guide_{id}_{part}");
    rust_i18n::t!(key.as_str()).to_string()
}

fn extension_manager_button(view: &gpui::Entity<App>) -> AnyElement {
    let view = view.clone();
    brand::ghost(
        "guide-open-extensions",
        rust_i18n::t!("ext_manager_title").to_string(),
    )
    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
        view.update(cx, |this, cx| {
            this.process_actions([Action::CloseGuide, Action::OpenExtManager]);
            cx.notify();
        });
    })
    .into_any_element()
}

fn practicable(topic: &Topic) -> bool {
    topic.steps.iter().any(|s| s.hit.is_some())
}

/// Eased 0→1 progress `delay` ms after `since`, over `duration` ms.
fn ease(since: Instant, delay: f32, duration: f32) -> f32 {
    let t = ((since.elapsed().as_secs_f32() * 1000. - delay) / duration).clamp(0., 1.);
    1. - (1. - t).powi(3)
}

/// Optional icon-theme downloads: (`icon-manager` command id, label).
pub(crate) const ICON_THEMES: [(&str, &str); 3] = [
    ("icon-manager.download-material", "Material"),
    ("icon-manager.download-catppuccin", "Catppuccin"),
    ("icon-manager.download-flow", "Flow"),
];

/// Row of pills that download an icon theme. Shared by the guide and the
/// first-run setup; colours are passed in because they use different palettes.
pub(crate) fn icon_theme_pills(
    view: &gpui::Entity<App>,
    fg: gpui::Hsla,
    muted: gpui::Hsla,
    border: gpui::Hsla,
    fill: gpui::Hsla,
) -> AnyElement {
    ICON_THEMES
        .iter()
        .fold(h_flex().gap_2().flex_wrap(), |row, (cmd, label)| {
            let v = view.clone();
            row.child(
                h_flex()
                    .id(SharedString::from(format!("icon-theme-{cmd}")))
                    .h(px(32.))
                    .px_4()
                    .gap_2()
                    .items_center()
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .bg(fill)
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |h| h.text_color(fg).border_color(fg.opacity(0.5)))
                    .child(icon(AtlasIcon::Download, 12., muted))
                    .child(*label)
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                        v.update(cx, |this, cx| {
                            this.process_actions([Action::DownloadIconTheme((*cmd).to_string())]);
                            cx.notify();
                        });
                    }),
            )
        })
        .into_any_element()
}

/// Round outlined icon button used in the guide header and the coach.
fn round_button(
    id: impl Into<gpui::ElementId>,
    glyph: AtlasIcon,
    size: f32,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|h| h.bg(brand::wash_hover()))
        .child(icon(glyph, size * 0.4, brand::muted()))
}

impl App {
    fn guide_done(&self, topic: &Topic) -> bool {
        self.state
            .settings
            .guide_done
            .iter()
            .any(|id| id == topic.id)
    }

    /// Move the coach to `step` of `topic`, remembering topics finished.
    fn guide_set_step(&mut self, topic: usize, step: usize) {
        self.state.overlay.guide_coach = Some(GuideCoach {
            topic,
            step,
            base: u64::MAX,
            since: Instant::now(),
        });
        let Some(t) = TOPICS.get(topic) else {
            return;
        };
        if step >= t.steps.len() && !self.guide_done(t) {
            self.state.settings.guide_done.push(t.id.to_string());
            atlas_core::util::config::save_settings(&self.state.settings);
        }
    }

    /// Derive names, descriptions and totals from the same live manifests as
    /// the manager, including optional tool providers in their own count.
    fn guide_extension_inventory(&self, fg: gpui::Hsla, muted: gpui::Hsla) -> AnyElement {
        use atlas_model::ext_model::ExtKind;
        let providers = self
            .ext_registry
            .extensions
            .iter()
            .filter(|e| e.manifest.kind == ExtKind::ToolProvider)
            .count();
        let count = self
            .ext_registry
            .extensions
            .iter()
            .filter(|e| !e.manifest.hidden && e.manifest.kind != ExtKind::ToolProvider)
            .count();
        let mut entries: Vec<_> = self
            .ext_registry
            .extensions
            .iter()
            .filter(|e| !e.manifest.hidden)
            .collect();
        entries.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
        v_flex()
            .gap_3()
            .child(
                div().text_sm().text_color(muted).child(
                    rust_i18n::t!("guide_extensions_count", count = count, tools = providers)
                        .to_string(),
                ),
            )
            .children(entries.into_iter().map(|e| {
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(fg)
                            .child(format!("{} · {}", e.manifest.name, e.manifest.version)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(e.manifest.description.clone()),
                    )
            }))
            .into_any_element()
    }

    /// "Or: [palette keys] “Command name”" — the manual route to the same step.
    fn guide_via(&self, key: Option<&'static str>, held: gpui::Modifiers) -> Option<AnyElement> {
        let key = key?;
        let title = rust_i18n::t!(key).to_string();
        let palette = self.command_shortcut_keystroke("sys.palette");
        Some(
            h_flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(brand::muted())
                .child(rust_i18n::t!("guide_or").to_string())
                .when_some(palette, |row, ks| {
                    row.child(keystroke_caps(&ks, held, CapSize::Small))
                })
                .child(format!("“{title}”"))
                .into_any_element(),
        )
    }

    /// Advance the coach when `action` completes its current step.
    pub(crate) fn observe_guide(&mut self, action: &Action) {
        let Some(GuideCoach { topic, step, .. }) = self.state.overlay.guide_coach else {
            return;
        };
        let Some(t) = TOPICS.get(topic) else {
            self.state.overlay.guide_coach = None;
            return;
        };
        let Some(current) = t.steps.get(step) else {
            return;
        };
        // Reading-only steps have no detector; the card's "Next" button moves on.
        if current.hit.is_some_and(|hit| hit(action)) {
            self.guide_set_step(topic, step + 1);
        }
    }

    /// Advance the coach when the state its current step watches changes.
    fn sync_guide_probe(&mut self) {
        let Some(c) = self.state.overlay.guide_coach else {
            return;
        };
        let Some(probe) = TOPICS
            .get(c.topic)
            .and_then(|t| t.steps.get(c.step))
            .and_then(|s| s.probe)
        else {
            return;
        };
        let now = probe(self);
        if c.base == u64::MAX {
            self.state.overlay.guide_coach = Some(GuideCoach { base: now, ..c });
        } else if now != c.base {
            self.guide_set_step(c.topic, c.step + 1);
        }
    }

    /// Window bounds of an anchor (header and rows united), if it is on screen.
    fn guide_anchor_bounds(&self, id: &str, window: &Window) -> Option<Bounds<Pixels>> {
        let sidebar = matches!(id, ANCHOR_DRIVES | ANCHOR_TAGS | ANCHOR_CLOUD);
        if sidebar && !self.state.settings.show_sidebar {
            return None;
        }
        let head = self.guide_anchors.get(id).copied();
        let body = self
            .guide_anchors
            .iter()
            .find(|(k, _)| k.strip_suffix(":body") == Some(id))
            .map(|(_, b)| *b)
            .filter(|b| b.size.height > px(1.));
        let bounds = match (head, body) {
            (Some(h), Some(b)) => h.union(&b),
            (h, b) => h.or(b)?,
        };
        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
        (bounds.size.width > px(1.) && bounds.intersects(&viewport)).then_some(bounds)
    }

    pub(crate) fn render_guide(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let held = window.modifiers();
        let active = self.state.overlay.guide_topic.min(TOPICS.len() - 1);
        let topic = &TOPICS[active];
        let total = TOPICS.len();
        let topic_done = self.guide_done(topic);
        let done_count = TOPICS.iter().filter(|t| self.guide_done(t)).count();

        let go = |target: usize| {
            let v = view.clone();
            move |_: &gpui::MouseDownEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                v.update(cx, |this, cx| {
                    this.process_actions([Action::SetGuideTopic(target)]);
                    cx.notify();
                });
            }
        };

        // Chapter scrubber: one hairline per topic, warm once practised.
        let scrubber = TOPICS.iter().enumerate().fold(
            h_flex().w_full().gap_1().items_center(),
            |row, (i, t)| {
                let done = self.guide_done(t);
                row.child(
                    div()
                        .id(SharedString::from(format!("guide-tick-{}", t.id)))
                        .flex_1()
                        .py(px(6.))
                        .cursor_pointer()
                        .child(div().h(px(2.)).rounded_full().bg(if i == active {
                            brand::ink()
                        } else if done {
                            brand::soft().opacity(0.75)
                        } else {
                            brand::rim()
                        }))
                        .on_mouse_down(MouseButton::Left, go(i)),
                )
            },
        );

        // Chapter index: numeral (or a warm check once practised) + title.
        let index = TOPICS
            .iter()
            .enumerate()
            .fold(v_flex().gap_0p5(), |col, (i, t)| {
                let selected = i == active;
                let done = self.guide_done(t);
                col.child(
                    h_flex()
                        .id(SharedString::from(format!("guide-topic-{}", t.id)))
                        .h(px(32.))
                        .px_3()
                        .gap_3()
                        .items_center()
                        .rounded(px(10.))
                        .cursor_pointer()
                        .when(selected, |r| r.bg(brand::wash()))
                        .hover(|h| h.bg(brand::wash()))
                        .child(div().w(px(16.)).flex().justify_center().child(if done {
                            icon(AtlasIcon::Check, 12., brand::soft()).into_any_element()
                        } else {
                            brand::mono(
                                format!("{:02}", i + 1),
                                if selected {
                                    brand::soft()
                                } else {
                                    brand::faint()
                                },
                            )
                            .into_any_element()
                        }))
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(if selected {
                                    brand::ink()
                                } else if done {
                                    brand::text()
                                } else {
                                    brand::muted()
                                })
                                .truncate()
                                .child(tr(t.id, "title")),
                        )
                        .on_mouse_down(MouseButton::Left, go(i)),
                )
            });

        // "Try it": the topic's first shortcut, life-size, answering held keys.
        let try_it = topic
            .steps
            .iter()
            .find_map(|s| s.command.and_then(|c| self.command_shortcut_keystroke(c)))
            .map(|ks| {
                div()
                    .relative()
                    .flex_none()
                    .h(px(110.))
                    .rounded(px(20.))
                    .rounded_smoothing_ios()
                    .overflow_hidden()
                    .border_1()
                    .border_color(brand::rim())
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(hsla(0., 0., 1., 0.035), 0.0),
                        linear_color_stop(hsla(0., 0., 1., 0.01), 1.0),
                    ))
                    .child(
                        h_flex()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(-80.))
                            .h(px(170.))
                            .justify_center()
                            .child(div().relative().w(px(460.)).h_full().child(brand::glow(
                                230.,
                                85.,
                                460.,
                                170.,
                                brand::hot().opacity(0.42),
                            ))),
                    )
                    .child(
                        h_flex()
                            .absolute()
                            .top(px(14.))
                            .left(px(18.))
                            .right(px(18.))
                            .justify_between()
                            .child(brand::mono(
                                rust_i18n::t!("guide_try").to_string().to_uppercase(),
                                brand::soft(),
                            ))
                            .child(brand::mono(
                                rust_i18n::t!("guide_try_hint").to_string(),
                                brand::faint(),
                            )),
                    )
                    .child(
                        h_flex()
                            .absolute()
                            .inset_0()
                            .pt(px(18.))
                            .items_center()
                            .justify_center()
                            .child(keystroke_caps(&ks, held, CapSize::Large)),
                    )
            });

        // Steps on a timeline: numbered nodes threaded by a hairline.
        let steps = topic.steps.iter().enumerate().fold(
            v_flex().relative().gap(px(4.)).child(
                div()
                    .absolute()
                    .left(px(11.))
                    .top(px(22.))
                    .bottom(px(22.))
                    .w(px(1.))
                    .bg(if topic_done {
                        brand::soft().opacity(0.5)
                    } else {
                        brand::rim()
                    }),
            ),
            |col, (n, s)| {
                let keystroke = s.command.and_then(|c| self.command_shortcut_keystroke(c));
                let via = self.guide_via(s.palette, held);
                let node = div()
                    .flex_none()
                    .size(px(23.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .when(topic_done, |d| {
                        d.border_color(brand::soft().opacity(0.6))
                            .bg(hsla(20. / 360., 0.5, 0.09, 1.))
                            .child(icon(AtlasIcon::Check, 11., brand::soft()))
                    })
                    .when(!topic_done, |d| {
                        d.border_color(brand::rim())
                            .bg(hsla(240. / 360., 0.04, 0.07, 1.))
                            .child(brand::mono(format!("{}", n + 1), brand::muted()))
                    });
                col.child(
                    h_flex()
                        .items_start()
                        .gap(px(16.))
                        .py(px(8.))
                        .child(node)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .pt(px(1.))
                                .gap(px(8.))
                                .child(
                                    div()
                                        .w_full()
                                        .whitespace_normal()
                                        .text_size(px(15.))
                                        .line_height(px(22.))
                                        .text_color(brand::text())
                                        .child(tr(topic.id, &format!("s{}", n + 1))),
                                )
                                .when_some(via, |col, v| col.child(v))
                                .when(s.icons, |col| {
                                    col.child(icon_theme_pills(
                                        &view,
                                        brand::ink(),
                                        brand::muted(),
                                        brand::rim(),
                                        brand::wash(),
                                    ))
                                }),
                        )
                        .when_some(keystroke, |row, ks| {
                            row.child(keystroke_caps(&ks, held, CapSize::Small))
                        }),
                )
            },
        );

        let start = practicable(topic).then(|| {
            let v = view.clone();
            brand::pill(
                "guide-start",
                rust_i18n::t!(if topic_done {
                    "guide_again"
                } else {
                    "guide_start"
                })
                .to_string(),
                Some(
                    icon(AtlasIcon::ArrowRight, 13., gpui::hsla(0., 0., 0.04, 1.))
                        .into_any_element(),
                ),
            )
            .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                v.update(cx, |this, cx| {
                    this.process_actions([Action::StartGuideCoach(active)]);
                    cx.notify();
                });
            })
        });

        let page = v_flex()
            .id("guide-page")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .pl(px(48.))
            .pr(px(36.))
            .pt(px(28.))
            .pb(px(32.))
            .gap(px(22.))
            // Giant ghost numeral behind the chapter title.
            .child(
                div()
                    .absolute()
                    .top(px(-34.))
                    .right(px(28.))
                    .text_size(px(190.))
                    .line_height(px(200.))
                    .font_weight(gpui::FontWeight::THIN)
                    .text_color(hsla(0., 0., 1., 0.035))
                    .child(format!("{:02}", active + 1)),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .items_center()
                            .child(brand::mono(
                                format!("{:02} — {:02}", active + 1, total),
                                brand::soft(),
                            ))
                            .when(topic_done, |r| {
                                r.child(
                                    h_flex()
                                        .gap(px(5.))
                                        .items_center()
                                        .px(px(8.))
                                        .h(px(20.))
                                        .rounded_full()
                                        .bg(brand::soft().opacity(0.12))
                                        .child(icon(AtlasIcon::Check, 10., brand::soft()))
                                        .child(brand::mono(
                                            rust_i18n::t!("guide_mastered")
                                                .to_string()
                                                .to_uppercase(),
                                            brand::soft(),
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(38.))
                            .line_height(px(44.))
                            .font_weight(gpui::FontWeight::LIGHT)
                            .text_color(brand::ink())
                            .child(tr(topic.id, "title")),
                    )
                    .child(
                        div()
                            .max_w(px(460.))
                            .text_size(px(17.))
                            .line_height(px(25.))
                            .text_color(brand::muted())
                            .child(tr(topic.id, "lead")),
                    )
                    .when(topic.id == "extensions", |col| {
                        col.child(extension_manager_button(&view))
                    }),
            )
            .children(try_it)
            .child(steps.flex_none())
            .when(topic.id == "extensions", |col| {
                col.child(self.guide_extension_inventory(brand::text(), brand::muted()))
            })
            .when_some(start, |col, b| {
                col.child(
                    h_flex().gap_4().items_center().child(b).child(
                        div()
                            .flex_1()
                            .text_xs()
                            .line_height(px(17.))
                            .text_color(brand::faint())
                            .child(rust_i18n::t!("guide_hint").to_string()),
                    ),
                )
            });

        let nav_btn = |id: &'static str, glyph: AtlasIcon, enabled: bool, target: usize| {
            round_button(id, glyph, 30.)
                .border_1()
                .border_color(brand::rim())
                .when(!enabled, |d| d.opacity(0.35))
                .when(enabled, |d| d.on_mouse_down(MouseButton::Left, go(target)))
        };

        let close_view = view.clone();
        let header = h_flex()
            .px(px(28.))
            .pt(px(22.))
            .gap_4()
            .items_center()
            .child(brand::mono(
                rust_i18n::t!("guide_title").to_string().to_uppercase(),
                brand::faint(),
            ))
            .child(div().flex_1().child(scrubber))
            .child(brand::mono(
                rust_i18n::t!("guide_progress", done = done_count, total = total).to_string(),
                if done_count > 0 {
                    brand::soft()
                } else {
                    brand::faint()
                },
            ))
            .child(nav_btn(
                "guide-prev",
                AtlasIcon::ArrowLeft,
                active > 0,
                active.saturating_sub(1),
            ))
            .child(nav_btn(
                "guide-next",
                AtlasIcon::ArrowRight,
                active + 1 < total,
                (active + 1).min(total - 1),
            ))
            .child(
                round_button("guide-close", AtlasIcon::X, 30.).on_mouse_down(
                    MouseButton::Left,
                    move |_ev, _w, cx| {
                        close_view.update(cx, |this, cx| {
                            this.process_actions([Action::CloseGuide]);
                            cx.notify();
                        });
                    },
                ),
            );

        let panel = brand::panel()
            .id("guide-panel")
            .w(px(960.))
            .max_w_full()
            .h(px(680.))
            .max_h_full()
            .flex()
            .flex_col()
            .text_color(brand::ink())
            .occlude()
            .child(brand::top_rim())
            .child(brand::warm_edge())
            .child(header)
            .child(
                h_flex().flex_1().min_h_0().child(page).child(
                    div()
                        .id("guide-index")
                        .w(px(236.))
                        .flex_none()
                        .my(px(28.))
                        .mr(px(16.))
                        .pl(px(16.))
                        .border_l_1()
                        .border_color(brand::rim())
                        .overflow_y_scroll()
                        .child(index),
                ),
            );

        let close_view = view;
        let scrim = brand::scrim()
            .id("scrim-guide")
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .on_mouse_down(MouseButton::Left, move |_ev, _w, cx| {
                close_view.update(cx, |this, cx| {
                    this.process_actions([Action::CloseGuide]);
                    cx.notify();
                });
            })
            .child(panel);
        deferred(listen_modifiers(scrim)).into_any_element()
    }

    /// Floating card that guides the user through one topic while they use the
    /// real app. It never blocks the window: only the card itself takes clicks.
    pub(crate) fn render_guide_coach(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.sync_guide_probe();
        let Some(GuideCoach {
            topic, step, since, ..
        }) = self.state.overlay.guide_coach
        else {
            return div().into_any_element();
        };
        let animate = !self.state.settings.disable_animations && !cx.reduce_motion();
        let held = window.modifiers();
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let topic_ix = topic.min(TOPICS.len() - 1);
        let t = &TOPICS[topic_ix];
        let view = cx.entity();
        let total = t.steps.len();
        let finished = step >= total;
        let current = t.steps.get(step);
        let keystroke = current
            .and_then(|s| s.command)
            .and_then(|c| self.command_shortcut_keystroke(c));
        let via = current.and_then(|s| self.guide_via(s.palette, held));
        let spot = current
            .and_then(|s| s.anchor)
            .and_then(|id| self.guide_anchor_bounds(id, window));
        if current.and_then(|s| s.anchor).is_some() && spot.is_none() {
            // The target paints this frame; place the spotlight on the next.
            window.request_animation_frame();
        }
        // Entrance + the brief dim of the spotlight: ~3 s of frames per step.
        let elapsed = since.elapsed().as_secs_f32() * 1000.;
        if animate && elapsed < 3000. {
            window.request_animation_frame();
        }
        let enter = if animate { ease(since, 0., 380.) } else { 1. };

        let ticks = (0..total).fold(h_flex().flex_1().gap_1().items_center(), |row, i| {
            let color = if i < step || finished {
                brand::soft()
            } else if i == step {
                brand::ink().opacity(0.6)
            } else {
                brand::rim()
            };
            row.child(div().flex_1().h(px(2.)).rounded_full().bg(color))
        });

        let stop_view = view.clone();
        let label = if finished {
            tr(t.id, "title").to_uppercase()
        } else {
            format!(
                "{} · {:02}/{:02}",
                tr(t.id, "title").to_uppercase(),
                step + 1,
                total
            )
        };
        let header = h_flex()
            .items_center()
            .gap_4()
            .child(brand::mono(label, brand::faint()))
            .child(ticks)
            .child(
                round_button("guide-coach-close", AtlasIcon::X, 26.).on_mouse_down(
                    MouseButton::Left,
                    move |_ev, _w, cx| {
                        stop_view.update(cx, |this, cx| {
                            this.process_actions([Action::StopGuideCoach]);
                            cx.notify();
                        });
                    },
                ),
            );

        let advance = {
            let v = view.clone();
            move |_: &gpui::MouseDownEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                v.update(cx, |this, cx| {
                    this.guide_set_step(topic_ix, step + 1);
                    cx.notify();
                });
            }
        };

        let detect = current.is_some_and(Step::detectable);
        let icons_row = current.is_some_and(|s| s.icons).then(|| {
            icon_theme_pills(
                &view,
                brand::ink(),
                brand::muted(),
                brand::rim(),
                brand::wash(),
            )
        });
        let body = if finished {
            let next_ix = (topic_ix + 1) % TOPICS.len();
            let next_view = view.clone();
            let end_view = view.clone();
            v_flex()
                .gap(px(18.))
                .child(
                    h_flex()
                        .gap(px(18.))
                        .items_center()
                        .child(medallion(t.id, animate))
                        .child(
                            v_flex()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(24.))
                                        .line_height(px(30.))
                                        .font_weight(gpui::FontWeight::LIGHT)
                                        .child(rust_i18n::t!("guide_done").to_string()),
                                )
                                .child(
                                    div().text_size(px(13.)).text_color(brand::muted()).child(
                                        rust_i18n::t!(
                                            "guide_next_topic",
                                            title = tr(TOPICS[next_ix].id, "title")
                                        )
                                        .to_string(),
                                    ),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            brand::pill(
                                "guide-coach-next-topic",
                                rust_i18n::t!("guide_back").to_string(),
                                Some(
                                    icon(AtlasIcon::ArrowRight, 13., hsla(0., 0., 0.04, 1.))
                                        .into_any_element(),
                                ),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                move |_ev, _w, cx| {
                                    next_view.update(cx, |this, cx| {
                                        this.process_actions([
                                            Action::StopGuideCoach,
                                            Action::OpenGuide(next_ix),
                                        ]);
                                        cx.notify();
                                    });
                                },
                            ),
                        )
                        .child(
                            brand::ghost(
                                "guide-coach-end",
                                rust_i18n::t!("guide_finish").to_string(),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                move |_ev, _w, cx| {
                                    end_view.update(cx, |this, cx| {
                                        this.process_actions([Action::StopGuideCoach]);
                                        cx.notify();
                                    });
                                },
                            ),
                        ),
                )
        } else {
            let instruction = div()
                .w_full()
                .whitespace_normal()
                .text_size(px(20.))
                .line_height(px(27.))
                .font_weight(gpui::FontWeight::LIGHT)
                .text_color(brand::ink())
                .child(tr(t.id, &format!("s{}", step + 1)));
            v_flex()
                .gap(px(14.))
                .child(
                    v_flex()
                        .gap(px(10.))
                        .opacity(enter)
                        .paint_offset(point(px(0.), px(10. * (1. - enter))))
                        .child(instruction)
                        .when_some(keystroke, |col, ks| {
                            col.child(h_flex().pt(px(4.)).child(keystroke_caps(
                                &ks,
                                held,
                                CapSize::Medium,
                            )))
                        })
                        .when_some(via, |col, v| col.child(v)),
                )
                .when_some(icons_row, |col, r| col.child(r))
                .when(
                    current.is_some_and(|s| s.command == Some("ext.manager")),
                    |col| col.child(extension_manager_button(&view)),
                )
                .child(if detect {
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(div().size(px(6.)).rounded_full().bg(brand::soft()).shadow(
                                    vec![BoxShadow {
                                        color: brand::hot().opacity(0.6).into(),
                                        offset: point(px(0.), px(0.)),
                                        blur_radius: px(8.),
                                        spread_radius: px(0.),
                                        inset: false,
                                    }],
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(brand::muted())
                                        .child(rust_i18n::t!("guide_wait").to_string()),
                                ),
                        )
                        .child(
                            div()
                                .id("guide-coach-next")
                                .h(px(30.))
                                .px_3()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .text_xs()
                                .text_color(brand::muted())
                                .cursor_pointer()
                                .hover(|h| h.bg(brand::wash_hover()).text_color(brand::ink()))
                                .child(rust_i18n::t!("guide_skip").to_string())
                                .on_mouse_down(MouseButton::Left, advance),
                        )
                } else {
                    h_flex().child(
                        brand::pill(
                            "guide-coach-next",
                            rust_i18n::t!("guide_next").to_string(),
                            None,
                        )
                        .on_mouse_down(MouseButton::Left, advance),
                    )
                })
        };

        const CARD_W: f32 = 440.;
        let card = brand::panel()
            .id("guide-coach")
            .w(px(CARD_W))
            .max_w_full()
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .text_color(brand::ink())
            .occlude()
            .child(brand::top_rim())
            .child(brand::warm_edge())
            .child(header)
            .child(body);

        let Some(spot) = spot else {
            return deferred(listen_modifiers(
                div()
                    .absolute()
                    .bottom(px(32.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(card),
            ))
            .into_any_element();
        };

        // Spotlight: dim everything but the target for a beat, keep a warm ring.
        let pad = 6.;
        let (l, tp) = (
            f32::from(spot.origin.x) - pad,
            f32::from(spot.origin.y) - pad,
        );
        let (w, h) = (
            f32::from(spot.size.width) + pad * 2.,
            f32::from(spot.size.height) + pad * 2.,
        );
        let (r, b) = (l + w, tp + h);
        let dim_alpha = if animate {
            0.55 * ease(since, 0., 350.) * (1. - ease(since, 2200., 700.))
        } else {
            0.
        };
        let dim = hsla(0., 0., 0., dim_alpha);
        let shade = |x: f32, y: f32, w: f32, h: f32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w.max(0.)))
                .h(px(h.max(0.)))
                .bg(dim)
        };
        let pulse = if animate {
            // Two expanding echoes off the ring, then stillness.
            let p = (elapsed / 900.).min(2.);
            let phase = p.fract();
            if p < 2. {
                Some((phase * 16., 0.7 * (1. - phase)))
            } else {
                None
            }
        } else {
            None
        };
        let ring = div()
            .absolute()
            .left(px(l))
            .top(px(tp))
            .w(px(w))
            .h(px(h))
            .rounded(px(12.))
            .border_1()
            .border_color(brand::soft().opacity(0.85))
            .shadow(vec![BoxShadow {
                color: brand::hot().opacity(0.45).into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(22.),
                spread_radius: px(0.),
                inset: false,
            }]);
        let echo = pulse.map(|(grow, alpha)| {
            div()
                .absolute()
                .left(px(l - grow))
                .top(px(tp - grow))
                .w(px(w + grow * 2.))
                .h(px(h + grow * 2.))
                .rounded(px(12. + grow))
                .border_1()
                .border_color(brand::soft().opacity(alpha))
        });

        // Card beside the target: right of sidebar targets, above bottom ones.
        let gap = 22.;
        let card_slot = if r + gap + CARD_W < vw && (l + r) / 2. < vw * 0.4 {
            div()
                .absolute()
                .left(px(r + gap))
                .top(px(((tp + b) / 2. - 120.).clamp(16., (vh - 300.).max(16.))))
        } else if tp > vh * 0.5 {
            div().absolute().bottom(px(vh - tp + gap)).left(px(
                ((l + r) / 2. - CARD_W / 2.).clamp(16., (vw - CARD_W - 16.).max(16.))
            ))
        } else {
            div().absolute().top(px(b + gap)).left(px(
                ((l + r) / 2. - CARD_W / 2.).clamp(16., (vw - CARD_W - 16.).max(16.))
            ))
        };

        deferred(listen_modifiers(
            div()
                .absolute()
                .inset_0()
                .when(dim_alpha > 0.001, |d| {
                    d.child(shade(0., 0., vw, tp))
                        .child(shade(0., b, vw, vh - b))
                        .child(shade(0., tp, l, h))
                        .child(shade(r, tp, vw - r, h))
                })
                .children(echo)
                .child(ring)
                .child(card_slot.child(card)),
        ))
        .into_any_element()
    }
}

/// Completion medallion: a warm disc with a check, and a one-shot burst of
/// sparks the first time it appears for a topic.
fn medallion(topic: &'static str, animate: bool) -> AnyElement {
    const SIZE: f32 = 64.;
    let disc = div()
        .absolute()
        .left(px(8.))
        .top(px(8.))
        .size(px(48.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            145.,
            linear_color_stop(hsla(32. / 360., 1., 0.70, 1.), 0.0),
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
                color: brand::hot().opacity(0.45).into(),
                offset: point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(-4.),
                inset: false,
            },
        ])
        .child(icon(AtlasIcon::Check, 22., hsla(0., 0., 0.06, 1.)));
    let base = div().relative().flex_none().size(px(SIZE)).child(disc);
    if !animate {
        return base.into_any_element();
    }
    base.with_animation(
        SharedString::from(format!("guide-burst-{topic}")),
        gpui::Animation::new(Duration::from_millis(1100)).with_easing(gpui::ease_out_quint()),
        |el, t| {
            (0..14).fold(el, |el, i| {
                let angle = i as f32 / 14. * std::f32::consts::TAU + 0.2;
                let radius = 26. + 30. * t;
                let size = 4.5 * (1. - t) + 1.;
                let (x, y) = (
                    SIZE / 2. + angle.cos() * radius - size / 2.,
                    SIZE / 2. + angle.sin() * radius - size / 2.,
                );
                el.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .size(px(size))
                        .rounded_full()
                        .bg(if i % 3 == 0 {
                            hsla(40. / 360., 1., 0.8, 1. - t)
                        } else {
                            brand::soft().opacity(1. - t)
                        }),
                )
            })
        },
    )
    .into_any_element()
}
