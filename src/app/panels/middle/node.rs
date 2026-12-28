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

use crate::app::panels::lines::{checkbox_lines, next_block};
use crate::app::panels::middle::common::console::{console, input_args_field, start_options_field};
use crate::app::panels::middle::common::header_tab::header_tab;
use crate::app::panels::middle::common::state_edit_field::path_db_field;
use crate::app::panels::middle::common::state_edit_field::{
    least_peers_and_log_width, peers_and_log_sliders,
};
use crate::app::panels::middle::{rpc_bind_field, rpc_port_field, zmq_bind_field, zmq_port_field};
use crate::miscs::DisabledHover;
use crate::utils::constants::BYTES_MONERO;
use crate::{
    NODE_BAN_LIST, NODE_DNS_BLOCKLIST, NODE_DNS_CHECKPOINT, NODE_FULL_MEM, NODE_INPUT,
    NODE_INPUT_DETECTED, NODE_PRUNNING, NODE_URL, START_OPTIONS_HOVER,
};
use egui::{Image, TextStyle};
use std::sync::{Arc, Mutex};

use log::debug;

use crate::components::gupax::FileWindow;
use crate::disk::state::{Node, StartOptionsMode};
use crate::helper::node::PubNodeApi;
use crate::helper::{Process, ProcessName};
use crate::{NODE_LOG, NODE_LOG_LEVEL_MAX, SPACE};

impl Node {
    #[inline(always)] // called once
    pub fn show(
        &mut self,
        process: &Arc<Mutex<Process>>,
        api: &Arc<Mutex<PubNodeApi>>,
        buffer: &mut String,
        file_window: &Arc<Mutex<FileWindow>>,
        ui: &mut egui::Ui,
    ) -> bool {
        let mut left_rpc_bind = false;
        ui.style_mut().override_text_style = Some(TextStyle::Body);
        let logo = Some(Image::from_bytes("bytes:/monero.png", BYTES_MONERO));
        header_tab(
            ui,
            logo,
            &[("Monerod", NODE_URL, "")],
            Some("C++ Monero Node"),
            true,
        );
        // console output for log
        debug!("Node Tab | Rendering [Console]");
        ui.vertical(|ui| {
            ui.group(|ui| {
                console(
                    ui,
                    &api.lock().unwrap().output,
                    &mut self.console_height,
                    ProcessName::Node,
                );
                if !self.simple {
                    ui.separator();
                    // Gupax holds the input of a node only when it started it.
                    let detected = {
                        let process = process.lock().unwrap();
                        process.external && process.is_alive()
                    };
                    ui.add_enabled_ui(!detected, |ui| {
                        input_args_field(
                            ui,
                            buffer,
                            process,
                            r#"Commands: help, status, set_log <level>, diff"#,
                            NODE_INPUT,
                        );
                    })
                    .response
                    .on_disabled_hover_text_in_view(NODE_INPUT_DETECTED);
                }
            });
            //---------------------------------------------------------------------------------------------------- [Advanced] Console
            if !self.simple {
                //---------------------------------------------------------------------------------------------------- Arguments
                debug!("Node Tab | Rendering [Arguments]");
                let default_args_simple = self.start_options(StartOptionsMode::Simple);
                let default_args_advanced = self.start_options(StartOptionsMode::Advanced);
                start_options_field(
                    ui,
                    &mut self.arguments,
                    &default_args_simple,
                    &default_args_advanced,
                    Self::process_name().start_options_hint(),
                    START_OPTIONS_HOVER,
                );
                //---------------------------------------------------------------------------------------------------- Prunned checkbox
                if !self.arguments.is_empty() {
                    ui.disable();
                }
                ui.add_space(SPACE);
                debug!("Node Tab | Rendering DNS  and Prunning buttons");
                ui.group(|ui| {
                    let options = [
                        (&mut self.pruned, "Prunned", NODE_PRUNNING),
                        (&mut self.dns_blocklist, "DNS blocklist", NODE_DNS_BLOCKLIST),
                        (&mut self.ban_list, "Ban list", NODE_BAN_LIST),
                        (
                            &mut self.disable_dns_checkpoint,
                            "DNS checkpoint",
                            NODE_DNS_CHECKPOINT,
                        ),
                        (&mut self.full_memory, "Full memory", NODE_FULL_MEM),
                    ];
                    let options = options.map(|(on, text, help)| (on, text.into(), Some(help)));
                    checkbox_lines(ui, options.into());
                });

                ui.add_space(SPACE);
                //         // idea
                //         // need to warn the user if local firewall is blocking port
                //         // need to warn the user if NAT is blocking port
                //         // need to show local ip address
                //         // need to show public ip
                ui.horizontal_wrapped(|ui| {
                    ui.group(|ui| {
                        ui.vertical(|ui| {
                            left_rpc_bind = rpc_bind_field(&mut self.api_ip, ui).1.lost_focus();
                            rpc_port_field(&mut self.api_port, ui);
                            ui.add_space(SPACE);
                            zmq_bind_field(&mut self.zmq_ip, ui);
                            zmq_port_field(&mut self.zmq_port, ui);
                        });
                    });

                    //---------------------------------------------------------------------------------------------------- In/Out peers
                    debug!("Node Tab | Rendering sliders elements");
                    next_block(ui, least_peers_and_log_width(ui));
                    ui.vertical(|ui| {
                        ui.group(|ui| {
                            peers_and_log_sliders(
                                ui,
                                &mut self.out_peers,
                                &mut self.in_peers,
                                &mut self.log_level,
                                NODE_LOG_LEVEL_MAX,
                                NODE_LOG,
                            );
                            ui.add_space(SPACE);
                        });
                    });
                });
                //---------------------------------------------------------------------------------------------------- DB path
                ui.add_space(SPACE);
                ui.group(|ui| {
                    path_db_field(ui, &mut self.path_db, file_window);
                    let mut guard = file_window.lock().unwrap();
                    if guard.picked_nodedb {
                        self.path_db.clone_from(&guard.nodedb_path);
                        guard.picked_nodedb = false;
                    }
                });
                ui.add_space(SPACE);
            }
        });
        left_rpc_bind
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::not_alive;
    use egui::accesskit::Role;
    use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, pos2, vec2};

    struct NodeTab {
        ctx: Context,
        node: Node,
        // The middle of each widget of the last frame.
        widgets: Vec<(Role, Option<String>, Pos2)>,
    }

    impl NodeTab {
        fn shown() -> Self {
            let ctx = Context::default();
            ctx.enable_accesskit();
            crate::inits::init_text_styles(&ctx, 1.0);
            let node = Node {
                simple: false,
                ..Node::default()
            };
            let mut tab = Self {
                ctx,
                node,
                widgets: Vec::new(),
            };
            tab.frame(vec![]);
            tab
        }

        fn frame(&mut self, events: Vec<Event>) {
            let (process, api) = (
                not_alive(ProcessName::Node),
                Arc::new(Mutex::new(PubNodeApi::new())),
            );
            let (mut buffer, file_window) = (String::new(), FileWindow::new());
            let input = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 960.0))),
                events,
                ..Default::default()
            };
            let mut output = self.ctx.run_ui(input, |ui| {
                self.node
                    .show(&process, &api, &mut buffer, &file_window, ui);
            });
            let update = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            self.widgets = update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let bounds = node.bounds()?;
                    let middle = pos2(
                        ((bounds.x0 + bounds.x1) / 2.0) as f32,
                        ((bounds.y0 + bounds.y1) / 2.0) as f32,
                    );
                    Some((node.role(), node.label().map(str::to_string), middle))
                })
                .collect();
        }

        fn widget(&self, role: Role, label: &str) -> Pos2 {
            self.widgets
                .iter()
                .find(|(found, name, _)| *found == role && name.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("no {role:?} {label}"))
                .2
        }

        fn checkbox(&self, label: &str) -> Pos2 {
            self.widget(Role::CheckBox, label)
        }

        fn button(&self, label: &str) -> Pos2 {
            self.widget(Role::Button, label)
        }

        fn click(&mut self, at: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at), button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    #[test]
    fn click_on_a_checkbox_changes_its_setting() {
        let mut tab = NodeTab::shown();
        tab.click(tab.checkbox("Prunned"));
        assert!(!tab.node.pruned);
    }

    #[test]
    fn reset_to_advanced_options_writes_the_options_of_the_checkboxes() {
        let mut tab = NodeTab::shown();
        tab.click(tab.checkbox("Prunned"));
        tab.click(tab.button("Reset to Advanced options"));
        let options = &tab.node.arguments;
        assert!(options.contains("--rpc-bind-port"), "{options}");
        assert!(!options.contains("--prune-blockchain"), "{options}");
    }

    #[test]
    fn reset_to_simple_options_writes_the_options_of_the_simple_mode() {
        let mut tab = NodeTab::shown();
        tab.click(tab.checkbox("Prunned"));
        tab.click(tab.button(" Reset to Simple options "));
        let options = &tab.node.arguments;
        assert!(options.contains("--prune-blockchain"), "{options}");
    }

    #[test]
    fn ban_list_checkbox_turns_the_ban_list_off() {
        let mut tab = NodeTab::shown();
        tab.click(tab.checkbox("Ban list"));
        assert!(!tab.node.ban_list);
    }

    const BAN_LIST_OPTION: &str = "--ban-list gupax_ban_list.txt";

    #[test]
    fn reset_to_advanced_options_writes_the_ban_list_option_while_its_checkbox_is_ticked() {
        let mut tab = NodeTab::shown();
        tab.click(tab.button("Reset to Advanced options"));
        let options = &tab.node.arguments;
        assert!(options.contains(BAN_LIST_OPTION), "{options}");
    }

    #[test]
    fn reset_to_advanced_options_leaves_the_ban_list_option_out_once_its_checkbox_is_unticked() {
        let mut tab = NodeTab::shown();
        tab.click(tab.checkbox("Ban list"));
        tab.click(tab.button("Reset to Advanced options"));
        let options = &tab.node.arguments;
        assert!(options.contains("--zmq-pub"), "{options}");
        assert!(!options.contains("--ban-list"), "{options}");
    }

    #[test]
    fn reset_to_simple_options_writes_the_ban_list_option() {
        let mut tab = NodeTab::shown();
        tab.click(tab.button(" Reset to Simple options "));
        let options = &tab.node.arguments;
        assert!(options.contains(BAN_LIST_OPTION), "{options}");
    }
}
