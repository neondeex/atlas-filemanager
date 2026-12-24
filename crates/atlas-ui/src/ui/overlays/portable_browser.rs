use crate::app::App;
use crate::ui::icons::{icon, AtlasIcon};
use atlas_core::fs::portable_devices::{Device, Entry, Session};
use atlas_core::util::display::format_size;
use gpui::prelude::*;
use gpui::{
    div, px, uniform_list, AnyElement, Context, KeyDownEvent, UniformListScrollHandle, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable};
use std::path::PathBuf;
use std::sync::Arc;

type Job = Box<dyn FnOnce(&mut Option<Session>, &Device) + Send>;

pub(crate) struct Browser {
    name: String,
    worker: flume::Sender<Job>,
    folders: Vec<Entry>,
    entries: Arc<Vec<Entry>>,
    scroll: UniformListScrollHandle,
    busy: bool,
    copying: bool,
    status: Option<(bool, String)>,
}

impl App {
    pub(crate) fn browse_portable_device(&mut self, device: Device, cx: &mut Context<Self>) {
        if self.portable_browser.is_some() {
            return;
        }
        let (worker, jobs) = flume::unbounded::<Job>();
        let name = device.name.clone();
        // COM interfaces and WPD object IDs stay on this worker for the life of the browser.
        if let Err(error) = std::thread::Builder::new()
            .name("atlas-wpd".into())
            .spawn(move || {
                let mut session = None;
                while let Ok(job) = jobs.recv() {
                    job(&mut session, &device);
                }
            })
        {
            self.toast_error(error.to_string());
            cx.notify();
            return;
        }
        self.portable_browser = Some(Browser {
            name,
            worker,
            folders: Vec::new(),
            entries: Arc::default(),
            scroll: UniformListScrollHandle::new(),
            busy: false,
            copying: false,
            status: None,
        });
        self.list_portable_folder(Vec::new(), cx);
    }

    fn list_portable_folder(&mut self, folders: Vec<Entry>, cx: &mut Context<Self>) {
        if self.portable_browser.as_ref().is_none_or(|b| b.busy) {
            return;
        }
        let folder = folders.last().cloned();
        self.run_portable_job(
            move |session| session.list(folder.as_ref()),
            move |browser, entries| {
                browser.folders = folders;
                browser.entries = Arc::new(entries);
                browser.scroll = UniformListScrollHandle::new();
            },
            cx,
        );
    }

    fn run_portable_job<T: Send + 'static>(
        &mut self,
        job: impl FnOnce(&Session) -> anyhow::Result<T> + Send + 'static,
        apply: impl FnOnce(&mut Browser, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(browser) = self.portable_browser.as_mut() else {
            return;
        };
        let (result, received) = flume::bounded(1);
        let _ = browser.worker.send(Box::new(move |session, device| {
            let outcome = (|| {
                if session.is_none() {
                    *session = Some(Session::open(device)?);
                }
                job(session
                    .as_ref()
                    .expect("portable device session was opened"))
            })();
            let _ = result.send(outcome);
        }));
        browser.busy = true;
        browser.status = None;
        let worker = browser.worker.clone();
        cx.notify();
        cx.spawn(async move |app, cx| {
            let outcome = received.recv_async().await;
            let _ = app.update(cx, |app, cx| {
                let Some(browser) = app
                    .portable_browser
                    .as_mut()
                    .filter(|b| b.worker.same_channel(&worker))
                else {
                    return;
                };
                browser.busy = false;
                browser.copying = false;
                match outcome {
                    Ok(Ok(value)) => apply(browser, value),
                    Ok(Err(error)) => browser.status = Some((true, format!("{error:#}"))),
                    Err(_) => {
                        browser.status = Some((
                            true,
                            rust_i18n::t!("portable_device_unavailable").into_owned(),
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_portable_copy_destination(&mut self, entry: Entry, cx: &mut Context<Self>) {
        let Some(browser) = self.portable_browser.as_mut().filter(|b| !b.busy) else {
            return;
        };
        browser.busy = true;
        browser.status = None;
        let worker = browser.worker.clone();
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(rust_i18n::t!("portable_copy_to").into_owned().into()),
        });
        cx.spawn(async move |app, cx| {
            let directory: Option<PathBuf> = picker
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|paths| paths.into_iter().next());
            let _ = app.update(cx, |app, cx| {
                let Some(browser) = app
                    .portable_browser
                    .as_mut()
                    .filter(|b| b.worker.same_channel(&worker))
                else {
                    return;
                };
                browser.busy = false;
                if let Some(directory) = directory {
                    browser.copying = true;
                    app.run_portable_job(
                        move |session| session.copy_file(&entry, &directory),
                        |browser, path| {
                            browser.status = Some((
                                false,
                                rust_i18n::t!("portable_copied", path = path.display())
                                    .into_owned(),
                            ));
                        },
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_portable_browser(&mut self) {
        if self.portable_browser.as_ref().is_some_and(|b| !b.copying) {
            self.portable_browser = None;
        }
    }

    pub(crate) fn render_portable_browser(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = self.overlay_focus(cx);
        let view = cx.entity();
        let browser = self
            .portable_browser
            .as_ref()
            .expect("portable browser is open");
        let busy = browser.busy;
        let folders = browser.folders.clone();
        let location = folders
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        let entries = browser.entries.clone();
        let row_app = view.downgrade();
        let row_folders = folders.clone();
        let fg = cx.theme().popover_foreground;
        let muted = cx.theme().muted_foreground;
        let list = uniform_list("portable-entries", entries.len(), move |range, _, _| {
            range
                .map(|index| {
                    let entry = &entries[index];
                    let app = row_app.clone();
                    let item = entry.clone();
                    let mut next = row_folders.clone();
                    let row = h_flex().h(px(32.)).gap_2().px_2().child(icon(
                        if entry.is_folder {
                            AtlasIcon::Folder
                        } else {
                            AtlasIcon::File
                        },
                        16.,
                        muted,
                    ));
                    if entry.is_folder {
                        next.push(item);
                        return row.child(
                            Button::new(("portable-folder", index))
                                .ghost()
                                .flex_1()
                                .min_w_0()
                                .tooltip(entry.name.clone())
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_left()
                                        .child(entry.name.clone()),
                                )
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    let _ = app.update(cx, |app, cx| {
                                        app.list_portable_folder(next.clone(), cx)
                                    });
                                }),
                        );
                    }
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(entry.name.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(entry.size.map(format_size).unwrap_or_default()),
                    )
                    .child(
                        Button::new(("portable-copy", index))
                            .ghost()
                            .label(rust_i18n::t!("portable_copy_to").into_owned())
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    app.pick_portable_copy_destination(item.clone(), cx)
                                });
                            }),
                    )
                })
                .collect()
        })
        .track_scroll(&browser.scroll)
        .flex_1()
        .min_h_0();

        let mut parent = folders.clone();
        parent.pop();
        let panel = v_flex()
            .w(px(640.))
            .max_w(window.viewport_size().width - px(32.))
            .h(px(500.))
            .max_h(window.viewport_size().height - px(48.))
            .bg(cx.theme().popover)
            .text_color(fg)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_lg()
            .shadow_lg()
            .occlude()
            .p_4()
            .gap_3()
            .track_focus(&focus)
            .capture_key_down(cx.listener(|app, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    app.close_portable_browser();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_lg()
                            .child(browser.name.clone()),
                    )
                    .child(
                        Button::new("portable-close")
                            .ghost()
                            .label(rust_i18n::t!("properties_close").into_owned())
                            .disabled(browser.copying)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.close_portable_browser();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("portable-up")
                            .ghost()
                            .label(rust_i18n::t!("portable_up").into_owned())
                            .disabled(busy || folders.is_empty())
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.list_portable_folder(parent.clone(), cx)
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(location),
                    )
                    .child(
                        Button::new("portable-refresh")
                            .ghost()
                            .label(rust_i18n::t!("portable_refresh").into_owned())
                            .disabled(busy)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.list_portable_folder(folders.clone(), cx)
                            })),
                    ),
            )
            .when(
                browser.entries.is_empty() && !busy && browser.status.is_none(),
                |panel| {
                    panel.child(
                        div().text_sm().text_color(muted).child(
                            rust_i18n::t!(if browser.folders.is_empty() {
                                "portable_no_storage"
                            } else {
                                "portable_empty_folder"
                            })
                            .into_owned(),
                        ),
                    )
                },
            )
            .child(list)
            .when(busy, |panel| {
                panel.child(
                    div().text_sm().text_color(muted).child(
                        rust_i18n::t!(if browser.copying {
                            "portable_copying"
                        } else {
                            "portable_waiting"
                        })
                        .into_owned(),
                    ),
                )
            })
            .when_some(browser.status.clone(), |panel, (error, message)| {
                panel.child(
                    div()
                        .text_sm()
                        .text_color(if error { cx.theme().danger } else { muted })
                        .child(message),
                )
            });
        self.overlay_scrim_custom(
            "scrim-portable",
            view,
            Self::close_portable_browser,
            focus,
            panel.into_any_element(),
            cx,
        )
    }
}
