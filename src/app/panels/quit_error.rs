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

#[cfg(not(feature = "distro"))]
use crate::app::Tab;
use crate::app::eframe_impl::ProcessStateGui;
use crate::app::keys::KeyPressed;
#[cfg(not(feature = "distro"))]
use crate::app::submenu_enum::SubmenuGupax;
use crate::disk::node::Node;
use crate::disk::state::State;
use crate::helper::Helper;
use crate::miscs::wrapped;
use crate::utils::constants::*;
use crate::utils::resets::{reset_nodes, reset_state};
use egui::*;
use std::sync::{Arc, Mutex};

impl crate::app::App {
    pub(in crate::app) fn quit_error_panel(
        &mut self,
        ui: &mut egui::Ui,
        processes: &[ProcessStateGui],
        key: &KeyPressed,
    ) {
        // The text scrolls above the buttons.
        let buttons_height = ui.available_height() / 4.0;
        let asked = self.error_state.clone();
        self.question_buttons(ui, key, buttons_height);
        // The buttons are drawn before the text. After an answer, the frame is drawn again
        // with what replaces the question.
        if self.error_state != asked {
            ui.ctx().request_discard("question answered");
        }
        let question = egui::Id::new(&self.error_state.msg);
        super::page_panel(ui, question, |ui| {
            ui.vertical_centered(|ui| {
                let width = ui.available_width();
                let spacing = ui.spacing().item_spacing.y * 2.0;
                let height = ((ui.available_height() - spacing) / 3.0).floor().max(0.0);
                ui.style_mut().override_text_style = Some(TextStyle::Heading);

                use crate::utils::errors::ErrorButtons;
                use crate::utils::errors::ErrorButtons::*;
                use crate::utils::errors::ErrorFerris::*;
                let ferris = self.error_state.ferris.image();
                let msg = self.error_state.msg.trim_end();

                // Error/Quit screen
                match self.error_state.buttons {
                    StayQuit => {
                        let mut text = "".to_string();
                        if self.update.lock().unwrap().updating {
                            text = format!(
                                "{text}\nUpdate is in progress...! Quitting may cause file corruption!"
                            );
                        }
                        for process in processes {
                            if process.alive {
                            text = format!("{}\n{} is online...!", text, process.name);
                            }
                        }
                        let question = "--- Are you sure you want to quit? ---";
                        picture_and_texts(ui, ferris, height, [(question.into(), 1.0), (text.into(), 1.0)], 0.0)
                    }
                    ResetState | ResetNode => {
                        let title = "--- Gupax has encountered an error! ---";
                        picture_and_texts(ui, ferris, height, [(format!("{title}\n{msg}").into(), 1.0)], 0.0)
                    }
                    ErrorButtons::WindowsAdmin => {
                        let text = format!(
                            "Why does XMRig need admin privilege?\n{XMRIG_ADMIN_REASON}"
                        );
                        let title = "--- Only XMRig needs admin privilege! ---";
                        let title = format!("{title}\n{msg}");
                        let small = RichText::new(text).text_style(TextStyle::Small);
                        let link = Hyperlink::from_label_and_url(
                            RichText::new("Click here for more info.")
                                .text_style(TextStyle::Small)
                                .color(ui.visuals().hyperlink_color),
                            "https://xmrig.com/docs/miner/randomx-optimization-guide",
                        );
                        let texts = [(title.into(), 0.25), (small, 0.25)];
                        let rest = ui.text_style_height(&TextStyle::Small) + ui.spacing().item_spacing.y;
                        picture_and_texts(ui, ferris, height, texts, rest);
                        ui.add(link);
                    }
                    Debug => {
                        ui.add_sized(
                            [width, height / 4.0],
                            Label::new("--- Debug Info ---\n\nPress [ESC] to quit"),
                        );
                        egui::Frame::NONE.fill(DARK_GRAY).show(ui, |ui| {
                            let width = ui.available_width();
                            let height = ui.available_height();
                            egui::ScrollArea::vertical()
                                .max_width(width)
                                .max_height(height)
                                .auto_shrink([false; 2])
                                .show_viewport(ui, |ui, _| {
                                    ui.add_sized(
                                        [width - 20.0, height],
                                        TextEdit::multiline(&mut self.error_state.msg.as_str()),
                                    );
                                });
                        });
                    }
                    _ => {
                        let title = match self.error_state.ferris {
                            Panic => "--- Gupax has encountered an unrecoverable error! ---",
                            Happy => "--- Success! ---",
                            Cute => "--- Gupax needs your Attention ! ---",
                            _ => "--- Gupax has encountered an error! ---",
                        };
                        picture_and_texts(ui, ferris, height, [(title.into(), 1.0), (msg.into(), 0.5)], 0.0)
                    }
                };
            });
        });
        self.follow_threads();
    }

    fn question_buttons(&mut self, ui: &mut egui::Ui, key: &KeyPressed, height: f32) {
        super::bottom_panel(ui, Id::new("question_buttons"), false, |ui| {
            ui.vertical_centered(|ui| {
                use crate::utils::errors::ErrorButtons;
                use crate::utils::errors::ErrorButtons::*;
                use crate::utils::errors::ErrorFerris;
                let width = ui.available_width();
                ui.style_mut().override_text_style = Some(TextStyle::Heading);

                // The error can fill the window, so its question is just above the buttons.
                let question = match self.error_state.buttons {
                    ResetState => Some("Reset Gupax state? (Your settings)"),
                    ResetNode => Some("Reset the manual node list?"),
                    _ => None,
                };
                if let Some(question) = question {
                    ui.add_space(SPACE);
                    ui.label(question);
                    ui.add_space(SPACE);
                }

                match self.error_state.buttons.clone() {
                    UseDetectedLocalNode((rpc, zmq)) => {
                        if ui
                            .add_sized([width, height / 2.0], Button::new("Use the detected Node"))
                            .clicked()
                        {
                            *self
                                .helper
                                .lock()
                                .unwrap()
                                .ports_detected_local_node
                                .lock()
                                .unwrap() = Some((rpc, zmq));
                            self.error_state.reset();
                            Helper::start_node(
                                &self.helper,
                                &self.state.node,
                                &self.state.gupax.absolute_node_path,
                                &self.os_data_path,
                            );
                        }
                        // If [Esc] was pressed, assume [No]
                        if key.is_esc()
                            || ui
                                .add_sized([width, height / 2.0], Button::new("Cancel"))
                                .clicked()
                        {
                            self.error_state.reset()
                        }
                    }
                    UseNonSyncedNode => {
                        if ui
                            .add_sized([width, height / 2.0], Button::new("Use the unsynced Node"))
                            .clicked()
                        {
                            self.error_state.reset();
                            Helper::start_p2pool(
                                &self.helper,
                                &self.state.p2pool,
                                &self.state.node,
                                &self.state.gupax.absolute_p2pool_path,
                                &self.backup_hosts,
                                false,
                                &self.crawler,
                            )
                        }
                        // If [Esc] was pressed, assume [No]
                        if key.is_esc()
                            || ui
                                .add_sized([width, height / 2.0], Button::new("Cancel"))
                                .clicked()
                        {
                            self.error_state.reset()
                        }
                    }
                    ConfirmExternalBind(launch) => {
                        if ui
                            .add_sized(
                                [width, height / 2.0],
                                Button::new("Bind the RPC outside this machine"),
                            )
                            .clicked()
                        {
                            self.error_state.reset();
                            self.confirm_external_bind();
                            self.launch_node(launch);
                        } else if key.is_esc()
                            || ui
                                .add_sized([width, height / 2.0], Button::new("Cancel"))
                                .clicked()
                        {
                            self.error_state.reset();
                            self.state.node.api_ip = crate::disk::state::Node::default().api_ip;
                        }
                    }
                    // One-time question on the first close of the window.
                    // [Esc] cancels the close and asks again at the next close.
                    TrayOnClose => {
                        if ui
                            .add_sized([width, height / 2.0], Button::new("Yes"))
                            .clicked()
                        {
                            self.save_tray_on_close_answer(true);
                            self.error_state.reset();
                            self.hide_to_tray(ui.ctx(), true);
                        }
                        if ui
                            .add_sized([width, height / 2.0], Button::new("No"))
                            .clicked()
                        {
                            self.save_tray_on_close_answer(false);
                            self.error_state.reset();
                            // Answering No still closes the window: send the close again, now
                            // that the question is answered.
                            ui.ctx()
                                .send_viewport_cmd(egui::viewport::ViewportCommand::Close);
                        }
                        if key.is_esc() {
                            self.error_state.reset();
                        }
                    }
                    // Quit means exiting saving the state
                    StayQuit => {
                        // If [Esc] was pressed, assume [Stay]
                        if key.is_esc()
                            || ui
                                .add_sized([width, height / 2.0], Button::new("Stay"))
                                .clicked()
                        {
                            self.error_state.stay();
                        }
                        if ui
                            .add_sized([width, height / 2.0], Button::new("Quit"))
                            .clicked()
                        {
                            self.request_quit();
                        }
                    }
                    // This code handles the [state.toml/node.toml] resetting, [panic!]'ing if it errors once more
                    // Another error after this either means an IO error or permission error, which Gupax can't fix.
                    // [Yes/No] buttons
                    ResetState => {
                        if ui
                            .add_sized([width, height / 2.0], Button::new("Yes"))
                            .clicked()
                        {
                            match reset_state(&self.state_path) {
                                Ok(_) => match State::get(&self.state_path) {
                                    Ok(s) => {
                                        self.state = s;
                                        self.og = Arc::new(Mutex::new(self.state.clone()));
                                        self.gupax_p2pool_api
                                            .lock()
                                            .unwrap()
                                            .observers
                                            .clone_from(&self.state.p2pool.observers);
                                        self.error_state.set(
                                            "State read OK",
                                            ErrorFerris::Happy,
                                            ErrorButtons::Okay,
                                        );
                                    }
                                    Err(e) => self.error_state.set(
                                        format!("State read fail: {e}"),
                                        ErrorFerris::Panic,
                                        ErrorButtons::Quit,
                                    ),
                                },
                                Err(e) => self.error_state.set(
                                    format!("State reset fail: {e}"),
                                    ErrorFerris::Panic,
                                    ErrorButtons::Quit,
                                ),
                            };
                        }
                        if key.is_esc()
                            || ui
                                .add_sized([width, height / 2.0], Button::new("No"))
                                .clicked()
                        {
                            self.error_state.reset()
                        }
                    }
                    ResetNode => {
                        if ui
                            .add_sized([width, height / 2.0], Button::new("Yes"))
                            .clicked()
                        {
                            match reset_nodes(&self.node_path) {
                                Ok(_) => match Node::get(&self.node_path) {
                                    Ok(s) => {
                                        self.node_vec = s;
                                        self.og_node_vec.clone_from(&self.node_vec);
                                        self.error_state.set(
                                            "Node read OK",
                                            ErrorFerris::Happy,
                                            ErrorButtons::Okay,
                                        );
                                    }
                                    Err(e) => self.error_state.set(
                                        format!("Node read fail: {e}"),
                                        ErrorFerris::Panic,
                                        ErrorButtons::Quit,
                                    ),
                                },
                                Err(e) => self.error_state.set(
                                    format!("Node reset fail: {e}"),
                                    ErrorFerris::Panic,
                                    ErrorButtons::Quit,
                                ),
                            };
                        }
                        if key.is_esc()
                            || ui
                                .add_sized([width, height / 2.0], Button::new("No"))
                                .clicked()
                        {
                            self.error_state.reset()
                        }
                    }
                    crate::app::ErrorButtons::Okay | crate::app::ErrorButtons::WindowsAdmin => {
                        if key.is_esc()
                            || ui.add_sized([width, height], Button::new("Okay")).clicked()
                        {
                            self.error_state.reset();
                        }
                    }
                    Debug => {
                        if key.is_esc() {
                            self.error_state.reset();
                        }
                    }
                    Quit => {
                        if ui.add_sized([width, height], Button::new("Quit")).clicked() {
                            // Nothing is saved: the files the error is about stay unchanged.
                            crate::tray::request(crate::tray::TrayCmd::Exit(1));
                        }
                    }
                    WarnUpdate(data) => {
                        if ui
                            .add_sized([width, height / 2.0], Button::new(data.yes_button.clone()))
                            .clicked()
                        {
                            #[cfg(not(feature = "distro"))]
                            match data.yes_button.as_str() {
                                "Download missing binaries" => {
                                    self.ask_download_start_acknowledge = true;
                                    self.state.gupax.submenu = SubmenuGupax::Updates;
                                    self.tab = Tab::Settings;
                                    self.update.update_all(
                                        data.name.split(" ").map(|s| s.to_string()).collect(),
                                        self.state.gupax.clone(),
                                        self.binaries_version.clone(),
                                        self.restart.clone(),
                                        self.xmrig.clone(),
                                    );
                                }
                                "Yes downgrade" => {
                                    if self.warn_switch_beta(&data.name.clone()) {
                                        self.update.update_version(
                                            vec![data.name.to_string()],
                                            self.state.gupax.clone(),
                                            self.binaries_version.clone(),
                                            self.restart.clone(),
                                            self.xmrig.clone(),
                                        );
                                    }
                                }
                                "Yes, switch to BETA" => {
                                    self.update.update_version(
                                        vec![data.name.to_string()],
                                        self.state.gupax.clone(),
                                        self.binaries_version.clone(),
                                        self.restart.clone(),
                                        self.xmrig.clone(),
                                    );
                                }
                                _ => panic!("unknown button"),
                            };
                            self.error_state.reset();
                        } else if key.is_esc()
                            || ui
                                .add_sized(
                                    [width, height / 2.0],
                                    Button::new(data.no_button.clone()),
                                )
                                .clicked()
                        {
                            #[cfg(not(feature = "distro"))]
                            if data.yes_button == "Download missing binaries" {
                                self.state.gupax.updates.ask_download_start = false;
                            }
                            self.error_state.reset();
                        }
                    }
                }
            });
        });
    }
}

// The picture is `third` high. The number beside each text is its height, as a part of `third`, and
// `rest` is the height needed below them. In a window too low for all of it, the picture shrinks
// until the texts fit.
fn picture_and_texts<const N: usize>(
    ui: &mut Ui,
    picture: Image,
    third: f32,
    texts: [(RichText, f32); N],
    rest: f32,
) {
    let width = ui.available_width();
    let room = ui.available_height() - ui.spacing().item_spacing.y * N as f32 - rest;
    let lines = texts.each_ref();
    let lines = lines.map(|text| wrapped(ui, text.0.clone()).size().y);
    let mut heights = std::array::from_fn(|nr| lines[nr].max(third * texts[nr].1));
    let mut height = third;
    if third + heights.iter().sum::<f32>() > room {
        let left = (room - lines.iter().sum::<f32>()).max(0.0).floor();
        height = left.min(third);
        heights = lines.map(|lines| lines + (left - height) / N as f32);
    }
    // A smaller picture is hard to make out.
    if height > 40.0 {
        ui.add_sized([width, height], picture);
    }
    for (text, height) in texts.into_iter().zip(heights) {
        ui.add_sized([width, height], Label::new(wrapped(ui, text.0)));
    }
}
