// Gupax
//
// Copyright (c) 2024-2025 Cyrix126
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use std::sync::{Arc, Mutex};

use egui::{Align, Layout, UiBuilder};
use egui::{Button, Margin, TextEdit, TextStyle, TextWrapMode, Ui};

use crate::{
    DARK_GRAY,
    app::panels::sections::{Section, named, setting_width, wide_row},
    helper::{Process, ProcessName},
    miscs::height_txt_before_button,
    regex::num_lines,
};

/// Least width of a page for its console on the left of its settings.
const MIN_CONSOLE_ASIDE_WIDTH: f32 = 2384.0;
/// Width of the settings on the right of the console, which takes the rest.
const SETTINGS_ASIDE_WIDTH: f32 = 1400.0;

/// A page with a console. Its settings are below the console, or on its right in a very wide page.
pub struct ConsolePage {
    pub console: Ui,
    settings: Option<Ui>,
}

impl ConsolePage {
    /// The console keeps the whole width when the page has no `settings`.
    pub fn new(ui: &mut Ui, settings: bool) -> Self {
        let page = ui.available_rect_before_wrap();
        let aside = settings && page.width() >= MIN_CONSOLE_ASIDE_WIDTH;
        let settings = page.with_min_x(page.right() - SETTINGS_ASIDE_WIDTH);
        let gap = ui.spacing().item_spacing.x;
        let console = if aside {
            page.with_max_x(settings.left() - gap)
        } else {
            page
        };
        let mut place = |name, place| {
            let place = UiBuilder::new().id_salt(name).max_rect(place);
            ui.new_child(place.layout(Layout::top_down(Align::Min)))
        };
        Self {
            console: place("console", console),
            settings: aside.then(|| place("settings", settings)),
        }
    }

    /// The height of the console for [`console`]: `saved` while the settings are below it.
    pub fn console_height<'a>(&self, saved: &'a mut u32) -> Option<&'a mut u32> {
        self.settings.is_none().then_some(saved)
    }

    /// Where to draw what follows the console.
    pub fn settings(&mut self) -> &mut Ui {
        self.settings.as_mut().unwrap_or(&mut self.console)
    }

    pub fn end(self, ui: &mut Ui) {
        let settings = self.settings.map(|settings| settings.min_rect());
        let console = self.console.min_rect();
        ui.advance_cursor_after_rect(settings.map_or(console, |place| place.union(console)));
    }
}

/// Without a `console_height`, the console goes down to the bottom of the window, with the field of
/// the commands below it if the page has one.
pub fn console(
    ui: &mut Ui,
    text: &str,
    console_height: Option<&mut u32>,
    process_name: ProcessName,
    commands: bool,
) {
    let resizable = console_height.is_some();
    let below = if commands {
        height_txt_before_button(ui, &TextStyle::Body) + ui.spacing().item_spacing.y * 2.0
    } else {
        0.0
    };
    let mut left = (ui.available_height() - below).max(0.0) as u32;
    let console_height = console_height.unwrap_or(&mut left);
    // The submenus of a tab share the height and the scroll position of its console.
    let shared = egui::Id::new(("console", process_name.to_string()));
    let shared = egui::UiBuilder::new().id(shared);
    ui.scope_builder(shared, |ui| {
        resizable_console(ui, text, console_height, resizable)
    });
}

// The state of a console since it was last opened. It opens at the start and when it gets another
// height: the one of a reset of the settings, or, beside the settings, the one of a resized window.
// A console that a low window made smaller opens again once the window is higher.
#[derive(Clone, Copy, Default)]
struct Opened {
    times: u32,
    setting: u32,
    drawn: u32,
    window: u32,
}

fn resizable_console(ui: &mut Ui, text: &str, console_height: &mut u32, resizable: bool) {
    let nb_lines = num_lines(text);
    let id = ui.id().with("opened");
    let last: Opened = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let window = ui.ctx().content_rect().height() as u32;
    // egui limits the height of a console to the window when it opens.
    let grows = last.drawn < last.setting && window > last.window;
    let opens = last.setting != *console_height || grows;
    let times = last.times + u32::from(opens);
    let drawn = egui::Resize::default()
        .id_salt(times)
        .resizable(resizable)
        .default_height(*console_height as f32)
        .min_width(ui.available_width())
        .max_width(ui.available_width())
        .show(ui, |ui| {
            egui::Frame::new().fill(DARK_GRAY).show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                ui.style_mut().override_text_style = Some(TextStyle::Small);
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .max_width(ui.available_width())
                    .max_height(ui.available_height())
                    .auto_shrink([false; 2])
                    // .show_viewport(ui, |ui, _| {
                    .show_rows(
                        ui,
                        ui.text_style_height(&TextStyle::Small),
                        nb_lines,
                        |ui, row_range| {
                            for i in row_range {
                                if let Some(line) = text.lines().nth(i) {
                                    ui.label(line);
                                }
                            }
                        },
                    );
            })
        })
        .response
        .rect
        .height() as u32;
    // Only a drag changes the height of an open console.
    if !opens && drawn != last.drawn {
        *console_height = drawn;
    }
    let setting = *console_height;
    let window = if opens { window } else { last.window };
    let opened = Opened {
        times,
        setting,
        drawn,
        window,
    };
    ui.data_mut(|data| data.insert_temp(id, opened));
}

// input args
// Locks the process, which the helper locks before the APIs.
pub fn input_args_field(
    ui: &mut Ui,
    buffer: &mut String,
    process: &Arc<Mutex<Process>>,
    hint: &str,
    hover: &str,
) {
    ui.style_mut().spacing.text_edit_width = ui.available_width();
    let response = ui
        .add(TextEdit::hint_text(TextEdit::singleline(buffer), hint))
        .on_hover_text(hover);
    // If the user pressed enter, dump buffer contents into the process STDIN
    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        response.request_focus(); // Get focus back
        let buffer = std::mem::take(buffer); // Take buffer
        let mut process = process.lock().unwrap();
        if process.is_alive() {
            process.input.push(buffer);
        } // Push only if alive
    }
}

/// The start options written by the user, which replace the ones that the settings give.
pub fn start_options_field(
    ui: &mut Ui,
    arguments: &mut String,
    default_args_simple: &str,
    default_args_advanced: &str,
    hint: &str,
    hover: &str,
) {
    Section::new("Custom start options").show(ui, |ui| {
        wide_row(ui, "Options", |ui| {
            ui.vertical(|ui| {
                let width = setting_width(ui);
                ui.set_max_width(width);
                // One line of text makes it as tall as the other fields.
                let margin = Margin::symmetric(4, ui.spacing().button_padding.y as i8);
                let field = ui.add(
                    TextEdit::multiline(arguments)
                        .hint_text(hint)
                        .desired_rows(1)
                        .desired_width(width)
                        .margin(margin),
                );
                named(ui, field).on_hover_text(hover);
                ui.horizontal_wrapped(|ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);

                    if ui
                        .add_enabled(
                            default_args_simple != arguments,
                            Button::new(" Reset to Simple options "),
                        )
                        .on_hover_text("Reset the start options to arguments used for simple mode")
                        .clicked()
                    {
                        *arguments = default_args_simple.to_string();
                    }

                    if ui
                        .add_enabled(
                            default_args_advanced != arguments,
                            Button::new("Reset to Advanced options"),
                        )
                        .on_hover_text(
                            "Reset the start options to arguments used for advanced mode",
                        )
                        .clicked()
                    {
                        *arguments = default_args_advanced.to_string();
                    }
                    if ui
                        .add_enabled(!arguments.is_empty(), Button::new("Clear"))
                        .on_hover_text("Clear custom start options to use the advanced settings")
                        .clicked()
                    {
                        *arguments = String::new();
                    }
                });
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use crate::app::panels::middle::ThreadsGiven;
    use crate::app::submenu_enum::SubmenuP2pool;
    use crate::components::gupax::FileWindow;
    use crate::components::node::{Ping, RemoteNodes};
    use crate::disk::gupax_p2pool_api::GupaxP2poolApi;
    use crate::disk::pool::Pool;
    use crate::disk::state::{Node, P2pool, StartOptionsMode, State, Xmrig, XmrigProxy};
    use crate::helper::crawler::Crawler;
    use crate::helper::node::{ImgNode, PubNodeApi};
    use crate::helper::notification::NotificationApi;
    use crate::helper::p2pool::{ImgP2pool, PubP2poolApi};
    use crate::helper::sys_info::Sys;
    use crate::helper::xrig::xmrig::{ImgXmrig, PubXmrigApi};
    use crate::helper::xrig::xmrig_proxy::{ImgProxy, PubXmrigProxyApi};
    use crate::helper::xvb::PubXvbApi;
    use crate::helper::{Helper, Process, ProcessName};
    use egui::accesskit::{Role, TreeUpdate};
    use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    fn not_started(name: ProcessName) -> Arc<Mutex<Process>> {
        Arc::new(Mutex::new(Process::new(
            name,
            String::new(),
            PathBuf::new(),
        )))
    }

    fn frame(
        ctx: &Context,
        events: Vec<Event>,
        draw: &mut impl FnMut(&mut egui::Ui),
    ) -> Option<TreeUpdate> {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 960.0))),
                ..Default::default()
            },
            |ui| draw(ui),
        );
        let update = output.platform_output.accesskit_update.take();
        output.drop_without_applying_deltas();
        update
    }

    // Enters a command in the console that `draw` shows, while a panic poisoned `process`. The
    // panic of the command poisons `api` if the console kept its lock.
    fn console_locked_by_command<T>(
        api: &Mutex<T>,
        process: &Arc<Mutex<Process>>,
        mut draw: impl FnMut(&mut egui::Ui),
    ) -> bool {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let update = frame(&ctx, vec![], &mut draw).unwrap();
        // The command field comes first below the console.
        let field = update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::TextInput)
            .filter_map(|(_, node)| node.bounds())
            .min_by(|a, b| a.y0.total_cmp(&b.y0))
            .unwrap();
        let at = pos2(
            ((field.x0 + field.x1) / 2.0) as f32,
            ((field.y0 + field.y1) / 2.0) as f32,
        );
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, vec![Event::PointerMoved(at), button(true)], &mut draw);
        frame(&ctx, vec![button(false)], &mut draw);
        frame(&ctx, vec![Event::Text("h".to_string())], &mut draw);
        let poisoned = Arc::clone(process);
        let _ = std::thread::spawn(move || {
            let _lock = poisoned.lock().unwrap();
            panic!("poisons the process");
        })
        .join();
        let enter = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let command = catch_unwind(AssertUnwindSafe(|| frame(&ctx, vec![enter], &mut draw)));
        assert!(command.is_err(), "the command reached no process");
        api.is_poisoned()
    }

    #[test]
    fn a_command_in_the_node_console_leaves_the_console_unlocked() {
        let (api, process) = (
            Arc::new(Mutex::new(PubNodeApi::new())),
            not_started(ProcessName::Node),
        );
        let mut node = Node {
            simple: false,
            ..Default::default()
        };
        let (mut buffer, file_window) = (String::new(), FileWindow::new());
        assert!(!console_locked_by_command(&api, &process, |ui| {
            node.show(&process, &api, &mut buffer, &file_window, ui);
        }));
    }

    #[test]
    fn a_command_in_the_p2pool_console_leaves_the_console_unlocked() {
        let (api, process) = (
            Arc::new(Mutex::new(PubP2poolApi::new())),
            not_started(ProcessName::P2pool),
        );
        let mut p2pool = P2pool {
            submenu: SubmenuP2pool::Advanced,
            ..Default::default()
        };
        let (mut nodes, mut buffer) = (crate::disk::node::Node::new_vec(), String::new());
        let (state, ping) = (
            Arc::new(Mutex::new(State::new())),
            Arc::new(Mutex::new(Ping::new(RemoteNodes::default()))),
        );
        let (backup_nodes, crawler) = (Arc::new(Mutex::new(Vec::new())), Crawler::new());
        assert!(!console_locked_by_command(&api, &process, |ui| {
            p2pool.show(
                &mut nodes,
                &state,
                &ping,
                &process,
                &api,
                &mut buffer,
                ui,
                Arc::clone(&backup_nodes),
                Path::new(""),
                18083,
                18081,
                &crawler,
            )
        }));
    }

    #[test]
    fn a_command_in_the_xmrig_console_leaves_the_console_unlocked() {
        let (api, process) = (
            Arc::new(Mutex::new(PubXmrigApi::new())),
            not_started(ProcessName::Xmrig),
        );
        let mut xmrig = Xmrig {
            simple: false,
            ..Default::default()
        };
        let (mut pools, mut buffer) = (Pool::new_vec(), String::new());
        let mut threads = ThreadsGiven::default();
        assert!(!console_locked_by_command(&api, &process, |ui| {
            xmrig.show(
                &mut pools,
                &process,
                &api,
                &mut buffer,
                ui,
                3333,
                &mut threads,
                false,
            )
        }));
    }

    #[test]
    fn a_command_in_the_xmrig_proxy_console_leaves_the_console_unlocked() {
        let (api, process) = (
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            not_started(ProcessName::XmrigProxy),
        );
        let (local_ip, public_ip, reachable) = (
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(false)),
        );
        let helper = Arc::new(Mutex::new(Helper::new(
            std::time::Instant::now(),
            Arc::new(Mutex::new(Sys::new())),
            not_started(ProcessName::P2pool),
            not_started(ProcessName::Xmrig),
            Arc::clone(&process),
            not_started(ProcessName::Xvb),
            not_started(ProcessName::Node),
            Arc::new(Mutex::new(PubP2poolApi::new())),
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(PubXvbApi::new())),
            Arc::clone(&api),
            Arc::new(Mutex::new(PubNodeApi::new())),
            Arc::new(Mutex::new(ImgNode::new(
                &Node::default(),
                &StartOptionsMode::Simple,
            ))),
            Arc::new(Mutex::new(ImgP2pool::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            Arc::new(Mutex::new(ImgProxy::new())),
            Arc::new(Mutex::new(GupaxP2poolApi::new())),
            Arc::clone(&local_ip),
            Arc::clone(&public_ip),
            Arc::new(Mutex::new(None)),
            Arc::clone(&reachable),
            Arc::new(Mutex::new(false)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(sysinfo::System::new())),
            Arc::new(Mutex::new(NotificationApi {
                notifications: vec![],
            })),
        )));
        let mut xmrig_proxy = XmrigProxy {
            simple: false,
            ..Default::default()
        };
        let (mut pools, mut buffer) = (Pool::new_vec(), String::new());
        assert!(!console_locked_by_command(&api, &process, |ui| {
            xmrig_proxy.show(
                &process,
                &mut pools,
                &api,
                &mut buffer,
                ui,
                3333,
                false,
                &Mutex::new(ImgProxy::new()),
                &local_ip,
                &public_ip,
                &Arc::new(Mutex::new(None)),
                &reachable,
                &Arc::new(Mutex::new(false)),
                &helper,
            )
        }));
    }
}
