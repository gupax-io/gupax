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

use crate::app::panels::middle::common::console::{console, input_args_field, start_options_field};
use crate::app::panels::middle::common::header_tab::header_tab;
use crate::app::panels::middle::common::list_poolnode::list_poolnode;
use crate::app::panels::middle::common::state_edit_field::{
    monero_address_field, slider_state_field,
};
use crate::constants::*;
use crate::disk::state::{StartOptionsMode, Xmrig};
use crate::helper::xrig::xmrig::PubXmrigApi;
use crate::helper::{Process, ProcessName};
use crate::miscs::height_txt_before_button;
use crate::regex::REGEXES;
use egui::{Checkbox, Image, Ui, vec2};
use log::*;

use std::sync::{Arc, Mutex};

use super::common::list_poolnode::PoolNode;
use super::common::state_edit_field::StateTextEdit;

impl Xmrig {
    #[inline(always)] // called once
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        pool_vec: &mut Vec<(String, PoolNode)>,
        process: &Arc<Mutex<Process>>,
        api: &Arc<Mutex<PubXmrigApi>>,
        buffer: &mut String,
        ui: &mut egui::Ui,
        p2pool_stratum_port: u16,
        threads_given: &mut ThreadsGiven,
        escape: bool,
    ) {
        let logo = Some(Image::from_bytes("bytes:/xmrig.png", BYTES_XMRIG));
        header_tab(
            ui,
            logo,
            &[("XMRig", XMRIG_URL, "")],
            Some("High performant miner for RandomX"),
            true,
        );
        debug!("XMRig Tab | Rendering [Console]");
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.group(|ui| {
                console(
                    ui,
                    &api.lock().unwrap().output,
                    &mut self.console_height,
                    ProcessName::Xmrig,
                );
                if !self.simple {
                    ui.separator();
                    input_args_field(
                        ui,
                        buffer,
                        process,
                        r#"Commands: [h]ashrate, [p]ause, [r]esume, re[s]ults, [c]onnection"#,
                        XMRIG_INPUT,
                    );
                }
            });
            if !self.simple {
                debug!("XMRig Tab | Rendering [Arguments]");
                let default_args_simple =
                    self.start_options(StartOptionsMode::Simple, p2pool_stratum_port);
                let default_args_advanced =
                    self.start_options(StartOptionsMode::Advanced, p2pool_stratum_port);
                start_options_field(
                    ui,
                    &mut self.arguments,
                    &default_args_simple,
                    &default_args_advanced,
                    Self::process_name().start_options_hint(),
                    START_OPTIONS_HOVER,
                );
                ui.add_enabled_ui(self.arguments.is_empty(), |ui| {
                    debug!("XMRig Tab | Rendering [Address]");
                    monero_address_field(&mut self.address, ui, XMRIG_ADDRESS);
                });
            }
            if self.simple {
                ui.add_space(SPACE);
            }
            debug!("XMRig Tab | Rendering [Threads]");
            ui.vertical_centered(|ui| {
                ui.set_max_width(ui.available_width() * 0.75);
                self.threads_field(ui, process, threads_given, escape);
                #[cfg(not(target_os = "linux"))] // Pause on active isn't supported on Linux
                slider_state_field(
                    ui,
                    "Pause on active [0-255]:",
                    &format!("{} [{}] seconds.", XMRIG_PAUSE, self.pause),
                    &mut self.pause,
                    0..=255,
                );
            });
            if !self.simple {
                if !self.arguments.is_empty() {
                    ui.disable();
                }
                egui::ScrollArea::horizontal()
                    .id_salt("xmrig_horizontal")
                    .show(ui, |ui| {
                        debug!("XMRig Tab | Rendering [Pool List] elements");
                        let mut incorrect_input = false; // This will disable [Add/Delete] on bad input
                        ui.horizontal(|ui| {
                            ui.group(|ui| {
                                ui.vertical(|ui| {
                                    if !self.name_field(ui) {
                                        incorrect_input = false;
                                    }
                                    if !self.ip_field(ui) {
                                        incorrect_input = false;
                                    }
                                    if !self.rpc_port_field(ui) {
                                        incorrect_input = false;
                                    }
                                    if !self.rig_field(ui) {
                                        incorrect_input = false;
                                    }
                                });
                                ui.vertical(|ui| {
                                    list_poolnode(
                                        ui,
                                        &mut (
                                            &mut self.name,
                                            &mut self.ip,
                                            &mut self.port,
                                            &mut self.rig,
                                        ),
                                        &mut self.selected_pool,
                                        pool_vec,
                                        incorrect_input,
                                    );
                                });
                            });
                        });
                        ui.add_space(5.0);
                        debug!("XMRig Tab | Rendering [API] TextEdits");
                        // [HTTP API IP/Port]
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    self.api_ip_field(ui);
                                    self.api_port_field(ui);
                                    self.api_token_field(ui);
                                });
                                ui.separator();
                                debug!("XMRig Tab | Rendering [TLS/Keepalive] buttons");
                                ui.vertical(|ui| {
                                    // TLS/Keepalive
                                    ui.horizontal(|ui| {
                                        let width = (ui.available_width() / 2.0) - 11.0;
                                        let height =
                                            height_txt_before_button(ui, &egui::TextStyle::Button)
                                                * 2.0;
                                        let size = vec2(width, height);
                                        ui.add_sized(
                                            size,
                                            Checkbox::new(&mut self.tls, "TLS Connection"),
                                        )
                                        .on_hover_text(XMRIG_TLS);
                                        ui.separator();
                                        ui.add_sized(
                                            size,
                                            Checkbox::new(&mut self.keepalive, "Keepalive"),
                                        )
                                        .on_hover_text(XMRIG_KEEPALIVE);
                                    });
                                });
                            });
                        });
                    });
            }
        });
    }
    fn threads_field(
        &mut self,
        ui: &mut Ui,
        process: &Mutex<Process>,
        given: &mut ThreadsGiven,
        escape: bool,
    ) {
        let slider = slider_state_field(
            ui,
            &format!("Threads [1-{}]:", self.max_threads),
            XMRIG_THREADS,
            &mut self.current_threads,
            1..=self.max_threads,
        );
        let lost_focus = slider.lost_focus();
        given.changed |= slider.changed();
        // Dragging inside the number field while typing selects text.
        let selected = ui.ctx().text_edit_focused()
            && ui
                .ctx()
                .drag_stopped_id()
                .is_some_and(|id| ui.memory(|memory| memory.has_focus(id)));
        if escape && (lost_focus || slider.drag_stopped()) {
            self.current_threads = given.count.unwrap_or(self.current_threads);
            given.changed = false;
        } else if slider.drag_stopped() && !selected {
            given.give(self.current_threads, process);
        }
        // A typed count or keyboard steps end when the focus leaves. `slider.id` can differ from
        // the focused widget while another window is active, and for two frames after the number
        // field lost the focus.
        let window_focused = ui.input(|i| i.focused);
        given.editing = slider.dragged()
            || ui.memory(|memory| {
                memory.has_focus(slider.id)
                    || (lost_focus || !window_focused) && memory.focused().is_some()
            });
    }
    fn name_field(&mut self, ui: &mut Ui) -> bool {
        StateTextEdit::new(ui)
            .description(" Name      ")
            .max_ch(30)
            .help_msg(XMRIG_NAME)
            .validations(&[|x| REGEXES.name.is_match(x)])
            .build(ui, &mut self.name)
    }
    fn rpc_port_field(&mut self, ui: &mut Ui) -> bool {
        StateTextEdit::new(ui)
            .description(" RPC PORT  ")
            .max_ch(5)
            .help_msg(XMRIG_PORT)
            .validations(&[|x| REGEXES.port.is_match(x)])
            .build(ui, &mut self.port)
    }
    fn ip_field(&mut self, ui: &mut Ui) -> bool {
        StateTextEdit::new(ui)
            .description(" IP        ")
            .max_ch(255)
            .help_msg(XMRIG_IP)
            .validations(&[|x| REGEXES.ipv4.is_match(x) || REGEXES.domain.is_match(x)])
            .build(ui, &mut self.ip)
    }
    fn rig_field(&mut self, ui: &mut Ui) -> bool {
        StateTextEdit::new(ui)
            .description(" RIG ID    ")
            .max_ch(30)
            .help_msg(XMRIG_RIG)
            .build(ui, &mut self.rig)
    }
    fn api_ip_field(&mut self, ui: &mut Ui) -> bool {
        StateTextEdit::new(ui)
            .description(" API IP    ")
            .max_ch(255)
            .help_msg(XMRIG_API_IP)
            .validations(&[|x| REGEXES.ipv4.is_match(x) || REGEXES.domain.is_match(x)])
            .build(ui, &mut self.api_ip)
    }
    fn api_port_field(&mut self, ui: &mut Ui) -> bool {
        StateTextEdit::new(ui)
            .description(" API PORT  ")
            .max_ch(5)
            .help_msg(XMRIG_API_PORT)
            .validations(&[|x| REGEXES.port.is_match(x)])
            .build(ui, &mut self.api_port)
    }
    fn api_token_field(&mut self, ui: &mut Ui) -> bool {
        StateTextEdit::new(ui)
            .description(" API TOKEN ")
            .max_ch(255)
            .help_msg(XMRIG_API_TOKEN)
            .build(ui, &mut self.token)
    }
}

// Stored in the app: Linux creates a new egui context each time the window returns from the tray.
#[derive(Default)]
pub struct ThreadsGiven {
    // The slider value at the last XMRig start, at the last change sent to the watchdog, or at
    // the first frame.
    count: Option<u16>,
    changed: bool,
    // Set by the XMRig tab in each frame where the slider is being edited.
    editing: bool,
}

impl ThreadsGiven {
    fn give(&mut self, threads: u16, process: &Mutex<Process>) {
        process.lock().unwrap().threads = Some(threads);
        self.count = Some(threads);
        self.changed = false;
    }

    // XMRig starts with the slider value in its arguments, or with custom options that replace it.
    pub fn start(&mut self, threads: u16, process: &Mutex<Process>) {
        process.lock().unwrap().threads = None;
        self.count = Some(threads);
        self.changed = false;
    }

    // Called after each frame and when the window hides, so a change is also sent when its edit
    // ends on another tab.
    pub fn follow(&mut self, threads: u16, process: &Mutex<Process>) {
        let given = *self.count.get_or_insert(threads);
        if !std::mem::take(&mut self.editing) && (self.changed || threads != given) {
            self.give(threads, process);
        }
    }
}

impl crate::app::App {
    pub fn follow_threads(&mut self) {
        self.xmrig_threads
            .follow(self.state.xmrig.current_threads, &self.xmrig);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::eframe_impl::ProcessStatesGui;
    use crate::app::keys::KeyPressed;
    use crate::app::{App, Tab};
    use crate::helper::not_alive;
    use crate::utils::errors::{ErrorButtons, ErrorFerris};
    use egui::accesskit::Role;
    use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2};
    use egui::{ViewportEvent, ViewportId, ViewportInfo};
    use std::time::Instant;

    struct ThreadsSlider {
        ctx: Context,
        xmrig: Xmrig,
        process: Arc<Mutex<Process>>,
        given: ThreadsGiven,
        area: Rect,
    }

    impl ThreadsSlider {
        fn shown(threads: u16) -> Self {
            let xmrig = Xmrig {
                current_threads: threads,
                max_threads: 16,
                ..Default::default()
            };
            let mut slider = Self {
                ctx: Self::context(),
                xmrig,
                process: not_alive(ProcessName::Xmrig),
                given: ThreadsGiven::default(),
                area: Rect::NOTHING,
            };
            slider.frame(vec![]);
            slider
        }

        fn context() -> Context {
            let ctx = Context::default();
            ctx.enable_accesskit();
            ctx
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.frame_with(RawInput {
                events,
                ..Default::default()
            });
        }

        // Draws one frame, then sends a finished change as the app does on every tab.
        fn frame_with(&mut self, input: RawInput) {
            let mut output = self.ctx.run_ui(input, |ui| {
                // Same as keys_handle.
                let escape = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                self.xmrig
                    .threads_field(ui, &self.process, &mut self.given, escape);
            });
            let update = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            // The slider rail and its number field.
            self.area = update
                .nodes
                .iter()
                .filter(|(_, node)| matches!(node.role(), Role::Slider | Role::SpinButton))
                .filter_map(|(_, node)| node.bounds())
                .map(|b| {
                    Rect::from_min_max(
                        pos2(b.x0 as f32, b.y0 as f32),
                        pos2(b.x1 as f32, b.y1 as f32),
                    )
                })
                .fold(Rect::NOTHING, Rect::union);
            self.given.follow(self.xmrig.current_threads, &self.process);
        }

        fn other_tab(&mut self) {
            self.ctx
                .run_ui(RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            self.given.follow(self.xmrig.current_threads, &self.process);
        }

        // A frame drawn while another window is active.
        fn unfocused_frame(&mut self) {
            self.frame_with(RawInput {
                focused: false,
                ..Default::default()
            });
        }

        // Same as the app when its window hides.
        fn hide(&mut self) {
            self.given.follow(self.xmrig.current_threads, &self.process);
        }

        // Same as the Start button.
        fn start(&mut self) {
            self.given.start(self.xmrig.current_threads, &self.process);
        }

        // Same as returning from the tray on Linux.
        fn new_window(&mut self) {
            self.ctx = Self::context();
            self.frame(vec![]);
        }

        fn button(at: Pos2, pressed: bool) -> Event {
            Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }
        }

        fn click(&mut self, at: Pos2) {
            self.frame(vec![Event::PointerMoved(at), Self::button(at, true)]);
            self.frame(vec![Self::button(at, false)]);
        }

        fn press_low_end(&mut self) {
            let low_end = self.area.left_center();
            self.frame(vec![
                Event::PointerMoved(low_end),
                Self::button(low_end, true),
            ]);
            self.frame(vec![]);
        }

        fn release(&mut self) {
            self.frame(vec![Self::button(self.area.left_center(), false)]);
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.frame(vec![Event::PointerMoved(from), Self::button(from, true)]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![Self::button(to, false)]);
        }

        // A drag leaves the focus in place.
        fn drag_to_low_end(&mut self) {
            self.drag(self.area.center(), self.area.left_center());
        }

        fn count(&self) -> Pos2 {
            self.area.right_center() - vec2(4.0, 0.0)
        }

        fn click_count(&mut self) {
            self.click(self.count());
            self.frame(vec![]);
        }

        fn type_count(&mut self, text: &str) {
            self.click_count();
            self.frame(vec![Event::Text(text.to_string())]);
        }

        fn select_typed_count(&mut self) {
            self.drag(self.count(), self.count() - vec2(10.0, 0.0));
        }

        fn press_with(&mut self, key: Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
        }

        fn press(&mut self, key: Key) {
            self.press_with(key, Modifiers::NONE);
        }

        fn tab_to_slider(&mut self) {
            self.press(Key::Tab);
            // egui sends arrow keys to the slider one frame after it got the focus.
            self.frame(vec![]);
        }

        fn click_below(&mut self) {
            self.click(self.area.center_bottom() + vec2(0.0, 20.0));
        }

        fn change(&self) -> Option<u16> {
            self.process.lock().unwrap().threads
        }
    }

    #[test]
    fn a_dragged_threads_slider_sends_nothing_before_release() {
        let mut slider = ThreadsSlider::shown(8);
        slider.press_low_end();
        assert_eq!(slider.xmrig.current_threads, 1);
        assert_eq!(slider.change(), None);
    }

    #[test]
    fn a_released_threads_slider_sends_its_count_to_xmrig() {
        let mut slider = ThreadsSlider::shown(8);
        slider.press_low_end();
        slider.release();
        assert_eq!(slider.change(), Some(1));
    }

    #[test]
    fn a_threads_slider_change_is_sent_once() {
        let mut slider = ThreadsSlider::shown(8);
        slider.press_low_end();
        slider.release();
        // Same as the watchdog.
        slider.process.lock().unwrap().threads.take();
        slider.click_below();
        assert_eq!(slider.change(), None);
    }

    #[test]
    fn clicking_the_threads_slider_sends_its_count_to_xmrig() {
        // Same as when custom start options set another count.
        let mut slider = ThreadsSlider::shown(1);
        slider.press_low_end();
        slider.release();
        assert_eq!(slider.change(), Some(1));
    }

    #[test]
    fn a_drag_while_a_count_is_typed_sends_the_dragged_count() {
        let mut slider = ThreadsSlider::shown(8);
        slider.click_count();
        slider.drag_to_low_end();
        assert_eq!(slider.change(), Some(1));
    }

    #[test]
    fn a_drag_after_tab_sends_the_count_on_release() {
        let mut slider = ThreadsSlider::shown(8);
        slider.tab_to_slider();
        slider.drag_to_low_end();
        assert_eq!(slider.change(), Some(1));
    }

    #[test]
    fn a_typed_thread_count_is_sent_on_enter() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("12");
        assert_eq!(slider.change(), None);
        slider.press(Key::Enter);
        assert_eq!(slider.change(), Some(12));
    }

    #[test]
    fn entering_the_shown_count_sends_it_to_xmrig() {
        let mut slider = ThreadsSlider::shown(4);
        slider.type_count("4");
        slider.press(Key::Enter);
        assert_eq!(slider.change(), Some(4));
    }

    #[test]
    fn selecting_text_in_a_typed_count_sends_nothing() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("1");
        slider.select_typed_count();
        assert_eq!(slider.change(), None);
        slider.press(Key::Escape);
        assert_eq!(slider.xmrig.current_threads, 8);
    }

    #[test]
    fn a_typed_thread_count_is_sent_when_another_tab_opens() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("12");
        slider.other_tab();
        assert_eq!(slider.change(), Some(12));
    }

    #[test]
    fn a_typed_thread_count_is_held_while_another_window_is_active() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("1");
        slider.unfocused_frame();
        assert_eq!(slider.change(), None);
    }

    #[test]
    fn a_typed_thread_count_is_sent_when_the_window_hides() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("4");
        slider.hide();
        assert_eq!(slider.change(), Some(4));
    }

    #[test]
    fn a_typed_thread_count_is_sent_after_the_window_closed() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("4");
        slider.new_window();
        assert_eq!(slider.change(), Some(4));
    }

    #[test]
    fn escape_restores_the_threads_slider_count() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("1");
        slider.press(Key::Escape);
        slider.frame(vec![]);
        assert_eq!(slider.xmrig.current_threads, 8);
        assert_eq!(slider.change(), None);
    }

    #[test]
    fn escape_during_a_drag_restores_the_threads_slider_count() {
        let mut slider = ThreadsSlider::shown(8);
        slider.press_low_end();
        slider.press(Key::Escape);
        assert_eq!(slider.xmrig.current_threads, 8);
        assert_eq!(slider.change(), None);
    }

    #[test]
    fn keyboard_steps_are_sent_when_the_edit_ends() {
        let mut slider = ThreadsSlider::shown(8);
        slider.tab_to_slider();
        slider.press(Key::ArrowRight);
        slider.press(Key::ArrowRight);
        assert_eq!(slider.change(), None);
        slider.click_below();
        assert_eq!(slider.change(), Some(10));
    }

    #[test]
    fn keyboard_steps_back_to_the_sent_count_are_sent_again() {
        let mut slider = ThreadsSlider::shown(8);
        slider.tab_to_slider();
        slider.press(Key::ArrowRight);
        slider.press(Key::ArrowLeft);
        slider.click_below();
        assert_eq!(slider.change(), Some(8));
    }

    #[test]
    fn keyboard_steps_after_shift_tab_are_held_during_the_edit() {
        let mut slider = ThreadsSlider::shown(8);
        slider.click_count();
        slider.press_with(Key::Tab, Modifiers::SHIFT);
        slider.press_with(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(slider.change(), None);
    }

    #[test]
    fn a_reset_on_another_tab_is_sent_to_xmrig() {
        let mut slider = ThreadsSlider::shown(8);
        slider.press_low_end();
        slider.release();
        slider.xmrig.current_threads = 8;
        slider.other_tab();
        assert_eq!(slider.change(), Some(8));
    }

    #[test]
    fn starting_xmrig_drops_pending_threads_changes() {
        let mut slider = ThreadsSlider::shown(8);
        slider.press_low_end();
        slider.release();
        slider.start();
        assert_eq!(slider.change(), None);
    }

    #[test]
    fn a_count_typed_when_xmrig_starts_is_sent_only_by_the_start() {
        let mut slider = ThreadsSlider::shown(8);
        slider.type_count("12");
        slider.start();
        slider.click_below();
        assert_eq!(slider.change(), None);
    }

    // The app after XMRig received `threads` and the slider moved to `changed`.
    fn app_with_threads(threads: u16, changed: u16) -> App {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state.xmrig.current_threads = threads;
        app.follow_threads();
        app.state.xmrig.current_threads = changed;
        app
    }

    fn frame(run: impl FnMut(&mut Ui)) {
        Context::default()
            .run_ui(RawInput::default(), run)
            .drop_without_applying_deltas();
    }

    fn change(app: &App) -> Option<u16> {
        app.xmrig.lock().unwrap().threads
    }

    #[test]
    fn a_threads_change_is_sent_from_another_tab() {
        let mut app = app_with_threads(8, 4);
        app.tab = Tab::Node;
        let states = ProcessStatesGui::new(&app);
        frame(|ui| app.middle_panel(ui, KeyPressed::None, &states));
        assert_eq!(change(&app), Some(4));
    }

    #[test]
    fn a_threads_change_is_sent_while_a_message_is_shown() {
        let mut app = app_with_threads(8, 4);
        app.error_state
            .set("", ErrorFerris::Happy, ErrorButtons::Okay);
        let states = ProcessStatesGui::new(&app);
        frame(|ui| app.quit_error_panel(ui, &states, &KeyPressed::None));
        assert_eq!(change(&app), Some(4));
    }

    #[test]
    fn a_threads_change_is_sent_when_the_window_hides_to_the_tray() {
        let mut app = app_with_threads(8, 4);
        app.hide_to_tray(&Context::default(), false);
        assert_eq!(change(&app), Some(4));
    }

    #[test]
    fn a_threads_change_is_sent_when_the_window_closes_to_the_tray() {
        let mut app = app_with_threads(8, 4);
        app.state.gupax.auto.hide_to_tray = true;
        // The first hide shows a desktop notification.
        app.state.gupax.notified_hidden_to_tray = true;
        let close = ViewportInfo {
            events: vec![ViewportEvent::Close],
            ..Default::default()
        };
        let input = RawInput {
            viewports: [(ViewportId::ROOT, close)].into_iter().collect(),
            ..Default::default()
        };
        Context::default()
            .run_ui(input, |ui| app.quit(ui.ctx(), true))
            .drop_without_applying_deltas();
        assert_eq!(change(&app), Some(4));
    }

    // Draws one frame of the XMRig tab. Returns the low end of the Threads slider.
    fn tab_frame(ctx: &Context, app: &mut App, key: KeyPressed, events: Vec<Event>) -> Pos2 {
        app.tab = Tab::Xmrig;
        let states = ProcessStatesGui::new(app);
        let input = RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.middle_panel(ui, key.clone(), &states));
        let update = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        // The Threads slider starts at 1, the "Pause on active" slider at 0.
        update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Slider)
            .filter(|(_, node)| node.min_numeric_value() == Some(1.0))
            .filter_map(|(_, node)| node.bounds())
            .map(|b| pos2(b.x0 as f32, ((b.y0 + b.y1) / 2.0) as f32))
            .next()
            .unwrap()
    }

    // The app on the XMRig tab, with the Threads slider pressed at its low end.
    fn tab_with_pressed_slider() -> (Context, App) {
        let mut app = app_with_threads(8, 8);
        app.state.xmrig.max_threads = 16;
        let ctx = ThreadsSlider::context();
        let low_end = tab_frame(&ctx, &mut app, KeyPressed::None, vec![]);
        let press = vec![
            Event::PointerMoved(low_end),
            ThreadsSlider::button(low_end, true),
        ];
        tab_frame(&ctx, &mut app, KeyPressed::None, press);
        tab_frame(&ctx, &mut app, KeyPressed::None, vec![]);
        (ctx, app)
    }

    #[test]
    fn the_xmrig_tab_sends_nothing_during_a_drag() {
        let (_, app) = tab_with_pressed_slider();
        assert_eq!(app.state.xmrig.current_threads, 1);
        assert_eq!(change(&app), None);
    }

    #[test]
    fn escape_on_the_xmrig_tab_restores_the_threads_slider_count() {
        let (ctx, mut app) = tab_with_pressed_slider();
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        tab_frame(&ctx, &mut app, KeyPressed::Esc, vec![escape]);
        assert_eq!(app.state.xmrig.current_threads, 8);
        assert_eq!(change(&app), None);
    }
}
