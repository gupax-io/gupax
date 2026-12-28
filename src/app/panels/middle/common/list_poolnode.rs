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

use egui::{Button, ComboBox, Response, RichText, Ui};
use log::{debug, info, warn};

use crate::app::panels::sections::{button_share, list_area, row};

use crate::{
    LIST_ADD, LIST_CLEAR, LIST_DELETE, LIST_SAVE,
    disk::{node::Node, pool::Pool, state::SelectedPoolNode},
};

#[derive(Clone, Debug, PartialEq)]
pub enum PoolNode {
    Node(Node),
    Pool(Pool),
}

impl PoolNode {
    pub fn ip(&self) -> &str {
        match &self {
            PoolNode::Node(n) => &n.ip,
            PoolNode::Pool(p) => &p.ip,
        }
    }
    pub fn port(&self) -> &str {
        match &self {
            PoolNode::Node(n) => &n.rpc,
            PoolNode::Pool(p) => &p.port,
        }
    }
    pub fn custom(&self) -> &str {
        match &self {
            PoolNode::Node(n) => &n.zmq,
            PoolNode::Pool(p) => &p.rig,
        }
    }
    // The name that begins the log lines of the list holding the entry.
    fn list_name(&self) -> &str {
        match &self {
            PoolNode::Node(_) => "Node",
            PoolNode::Pool(_) => "Pool",
        }
    }
    fn port_name(&self) -> &str {
        match &self {
            PoolNode::Node(_) => "RPC",
            PoolNode::Pool(_) => "Port",
        }
    }
    pub fn custom_name(&self) -> &str {
        match &self {
            PoolNode::Node(_) => "ZMQ",
            PoolNode::Pool(_) => "rig",
        }
    }
    fn set_ip(&mut self, new_ip: String) {
        match self {
            PoolNode::Node(n) => n.ip = new_ip,
            PoolNode::Pool(p) => p.ip = new_ip,
        }
    }
    fn set_port(&mut self, new_port: String) {
        match self {
            PoolNode::Node(n) => n.rpc = new_port,
            PoolNode::Pool(p) => p.port = new_port,
        }
    }
    fn set_custom(&mut self, new_custom: String) {
        match self {
            PoolNode::Node(n) => n.zmq = new_custom,
            PoolNode::Pool(p) => p.rig = new_custom,
        }
    }
}
/// The row of the saved nodes of P2Pool, or of the saved pools of XMRig and XMRig-Proxy.
/// current is (name, ip, port, zmq/rig)
pub fn list_poolnode(
    ui: &mut Ui,
    label: &str,
    current: &mut (&mut String, &mut String, &mut String, &mut String),
    selected: &mut SelectedPoolNode,
    node_vec: &mut Vec<(String, PoolNode)>,
    incorrect_input: bool,
) {
    debug!("{} List | Rendering", node_vec[0].1.list_name());
    row(ui, label, |ui| {
        ui.vertical(|ui| {
            let text = format!("{}. {}", selected.index + 1, selected.name);
            list_area(ui, &text, |ui, width| {
                menu_list_node(ui, node_vec, &text, width, selected, current)
            });
            let button = button_share(ui, 3);
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.x = button;
                list_buttons(ui, current, selected, node_vec, incorrect_input);
            });
        });
    });
}

// A button with the least size of the clickable widgets of `ui`.
fn list_button(ui: &mut Ui, text: &str) -> Response {
    let size = ui.spacing().interact_size;
    ui.add(Button::new(text).min_size(size))
}

fn list_buttons(
    ui: &mut Ui,
    current: &mut (&mut String, &mut String, &mut String, &mut String),
    selected: &mut SelectedPoolNode,
    node_vec: &mut Vec<(String, PoolNode)>,
    incorrect_input: bool,
) {
    let len = node_vec.len();
    add_save_node(ui, selected, node_vec, current, len, incorrect_input);
    delete_node(ui, selected, node_vec, current, len);
    clear_node(ui, current);
}

// The other tab sharing the list, a reset or a hand edit of the list can move or remove the
// selected entry.
pub fn follow_entry(owner: &str, selected: &mut SelectedPoolNode, node_vec: &[(String, PoolNode)]) {
    if let Some(index) = node_vec.iter().position(|(name, _)| *name == selected.name) {
        selected.index = index;
        return;
    }
    let (name, node) = &node_vec[0];
    warn!(
        "{owner} | Selected entry {}. \"{}\" not in the list of length {}, selecting 1. \"{name}\"",
        selected.index + 1,
        selected.name,
        node_vec.len()
    );
    selected.index = 0;
    selected.name.clone_from(name);
    selected.ip = node.ip().to_string();
    selected.rpc = node.port().to_string();
    selected.zmq_rig = node.custom().to_string();
}

fn clear_node(ui: &mut Ui, current: &mut (&mut String, &mut String, &mut String, &mut String)) {
    ui.add_enabled_ui(
        !current.0.is_empty()
            || !current.1.is_empty()
            || !current.2.is_empty()
            || !current.3.is_empty(),
        |ui| {
            if list_button(ui, "Clear").on_hover_text(LIST_CLEAR).clicked() {
                current.0.clear();
                current.1.clear();
                current.2.clear();
                current.3.clear();
            }
        },
    );
}
fn menu_list_node(
    ui: &mut Ui,
    node_vec: &mut [(String, PoolNode)],
    text: &str,
    width: f32,
    selected: &mut SelectedPoolNode,
    current: &mut (&mut String, &mut String, &mut String, &mut String),
) -> Response {
    let list = ComboBox::from_id_salt("manual_nodes")
        .selected_text(text)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            // An entry can be wider than the window.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            for (n, (name, node)) in node_vec.iter().enumerate() {
                let text = RichText::new(format!(
                    "{}. {}\n     IP: {}\n{:>7}: {}\n    {}: {}",
                    n + 1,
                    name,
                    node.ip(),
                    node.port_name(),
                    node.port(),
                    node.custom_name(),
                    node.custom()
                ));
                if ui
                    .add(Button::selectable(selected.name == **name, text))
                    .clicked()
                {
                    selected.index = n;
                    let node = node.clone();
                    selected.name.clone_from(name);
                    selected.ip.clone_from(&node.ip().to_string());
                    selected.rpc.clone_from(&node.port().to_string());
                    selected.zmq_rig.clone_from(&node.custom().to_string());
                    current.0.clone_from(name);
                    *current.1 = node.ip().to_string();
                    *current.2 = node.port().to_string();
                    *current.3 = node.custom().to_string();
                }
            }
        });
    list.response
}
fn add_save_node(
    ui: &mut Ui,
    selected: &mut SelectedPoolNode,
    node_vec: &mut Vec<(String, PoolNode)>,
    current: &mut (&mut String, &mut String, &mut String, &mut String),
    node_vec_len: usize,
    incorrect_input: bool,
) {
    // [Node::get] and [Pool::get] read an empty list as the default one.
    let is_node = matches!(node_vec[0].1, PoolNode::Node(_));
    // [Add/Save]
    let mut exists = false;
    let mut save_diff = true;
    let mut existing_index = 0usize;
    for (name, node) in node_vec.iter() {
        if *name == *current.0 {
            exists = true;
            if *current.1 == node.ip() && *current.2 == node.port() && *current.3 == node.custom() {
                save_diff = false;
            }
            break;
        }
        existing_index += 1;
    }
    let text = if exists { LIST_SAVE } else { LIST_ADD };
    let text = format!(
        "{}\n    Currently selected node: {}. {}\n    Current amount of {}: {}/1000",
        text,
        selected.index + 1,
        selected.name,
        if is_node { "nodes" } else { "pools" },
        node_vec_len
    );
    // If the node already exists, show [Save] and mutate the already existing node
    if exists {
        ui.add_enabled_ui(!incorrect_input && save_diff, |ui| {
            if list_button(ui, "Save").on_hover_text(text).clicked() {
                let ip = current.1.clone();
                let rpc = current.2.clone();
                // zmq can be rig in case of Pool
                let zmq = current.3.clone();
                let poolnode = &mut node_vec[existing_index].1;
                poolnode.set_ip(ip);
                poolnode.set_port(rpc);
                poolnode.set_custom(zmq);
                info!(
                    "{} | S | [index: {}, name: \"{}\", ip: \"{}\", rpc: {}, {}: {}]",
                    poolnode.list_name(),
                    existing_index + 1,
                    current.0,
                    current.1,
                    current.2,
                    poolnode.custom_name(),
                    current.3
                );
                selected.index = existing_index;
                selected.name.clone_from(current.0);
                selected.ip.clone_from(current.1);
                selected.rpc.clone_from(current.2);
                selected.zmq_rig.clone_from(current.3);
            }
        });
    // Else, add to the list
    } else {
        ui.add_enabled_ui(!incorrect_input && node_vec_len < 1000, |ui| {
            if list_button(ui, "Add").on_hover_text(text).clicked() {
                let ip = current.1.clone();
                let rpc = current.2.clone();
                // zmq can be rig in case of Pool
                let zmq = current.3.clone();
                let poolnode = match node_vec[selected.index].1 {
                    PoolNode::Node(_) => PoolNode::Node(Node { ip, rpc, zmq }),
                    PoolNode::Pool(_) => PoolNode::Pool(Pool {
                        rig: zmq,
                        ip,
                        port: rpc,
                    }),
                };
                info!(
                    "{} | A | [index: {}, name: \"{}\", ip: \"{}\", rpc: {}, {}: {}]",
                    poolnode.list_name(),
                    node_vec_len,
                    current.0,
                    current.1,
                    current.2,
                    poolnode.custom_name(),
                    current.3
                );
                node_vec.push((current.0.clone(), poolnode));
                selected.index = node_vec_len;
                selected.name.clone_from(current.0);
                selected.ip.clone_from(current.1);
                selected.rpc.clone_from(current.2);
                selected.zmq_rig.clone_from(current.3);
            }
        });
    }
}

fn delete_node(
    ui: &mut Ui,
    selected: &mut SelectedPoolNode,
    node_vec: &mut Vec<(String, PoolNode)>,
    current: &mut (&mut String, &mut String, &mut String, &mut String),
    node_vec_len: usize,
) {
    ui.add_enabled_ui(node_vec_len > 1, |ui| {
        let text = format!(
            "{}\n    Currently selected node: {}. {}\n    Current amount of nodes: {}/1000",
            LIST_DELETE,
            selected.index + 1,
            selected.name,
            node_vec_len
        );
        if list_button(ui, "Delete").on_hover_text(text).clicked() {
            let new_name;
            let new_node;
            match selected.index {
                0 => {
                    new_name = node_vec[1].0.clone();
                    new_node = node_vec[1].1.clone();
                    node_vec.remove(0);
                }
                _ => {
                    node_vec.remove(selected.index);
                    selected.index -= 1;
                    new_name = node_vec[selected.index].0.clone();
                    new_node = node_vec[selected.index].1.clone();
                }
            };
            selected.name.clone_from(&new_name);
            selected.ip = new_node.ip().to_string();
            selected.rpc = new_node.port().to_string();
            selected.zmq_rig = new_node.custom().to_string();
            *current.0 = new_name;
            *current.1 = new_node.ip().to_string();
            *current.2 = new_node.port().to_string();
            *current.3 = new_node.custom().to_string();
            info!(
                "{} | D | [index: {}, name: \"{}\", ip: \"{}\", port: {}, {}: {}]",
                new_node.list_name(),
                selected.index,
                selected.name,
                selected.ip,
                selected.rpc,
                new_node.custom_name(),
                selected.zmq_rig
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::follow_entry;
    use super::{PoolNode, list_poolnode};
    use crate::disk::{pool::Pool, state::SelectedPoolNode};
    use egui::{Context, RawInput};

    #[test]
    fn saving_under_the_name_of_another_entry_writes_that_entry() {
        let pool = |ip: &str| {
            PoolNode::Pool(Pool {
                rig: String::new(),
                ip: ip.to_string(),
                port: "3333".to_string(),
            })
        };
        let mut pools = vec![
            ("A".to_string(), pool("10.0.0.1")),
            ("B".to_string(), pool("10.0.0.2")),
        ];
        let mut selected = SelectedPoolNode {
            index: 0,
            name: "A".to_string(),
            ip: "10.0.0.1".to_string(),
            rpc: "3333".to_string(),
            zmq_rig: String::new(),
        };
        let (mut name, mut ip) = ("B".to_string(), "10.0.0.9".to_string());
        let (mut port, mut rig) = ("3333".to_string(), String::new());
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut events = Vec::new();
        // The second frame clicks the button shown by the first one.
        for _ in 0..2 {
            let input = RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut current = (&mut name, &mut ip, &mut port, &mut rig);
                list_poolnode(ui, "Pools", &mut current, &mut selected, &mut pools, false);
            });
            let update = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            events = vec![crate::app::click_on(&update, "Save")];
        }
        assert_eq!(pools[0].1, pool("10.0.0.1"));
        assert_eq!(pools[1].1, pool("10.0.0.9"));
        assert_eq!((selected.index, selected.name.as_str()), (1, "B"));
    }

    fn entry(name: &str, ip: &str) -> (String, PoolNode) {
        let pool = Pool {
            rig: String::new(),
            ip: ip.to_string(),
            port: "3333".to_string(),
        };
        (name.to_string(), PoolNode::Pool(pool))
    }

    fn selection(index: usize, name: &str, ip: &str) -> SelectedPoolNode {
        SelectedPoolNode {
            index,
            name: name.to_string(),
            ip: ip.to_string(),
            rpc: "3333".to_string(),
            zmq_rig: String::new(),
        }
    }

    #[test]
    fn a_list_of_pools_is_logged_under_the_name_of_pools() {
        testing_logger::setup();
        let mut pools = vec![entry("A", "10.0.0.1")];
        let mut selected = selection(0, "A", "10.0.0.1");
        let (mut name, mut ip, mut port, mut rig) = Default::default();
        let output = Context::default().run_ui(RawInput::default(), |ui| {
            let mut current = (&mut name, &mut ip, &mut port, &mut rig);
            list_poolnode(ui, "Pools", &mut current, &mut selected, &mut pools, false);
        });
        output.drop_without_applying_deltas();
        testing_logger::validate(|logs| {
            assert!(logs.iter().any(|log| log.body == "Pool List | Rendering"));
        });
    }

    #[test]
    fn selection_follows_its_entry_moved_in_the_list() {
        let pools = vec![entry("B", "10.0.0.2"), entry("C", "10.0.0.3")];
        let mut selected = selection(2, "C", "10.0.0.3");
        follow_entry("XMRig pool", &mut selected, &pools);
        assert_eq!(selected, selection(1, "C", "10.0.0.3"));
    }

    #[test]
    fn selection_of_an_entry_removed_from_the_list_goes_to_the_first_entry() {
        let pools = vec![entry("A", "10.0.0.1")];
        let mut selected = selection(1, "B", "10.0.0.2");
        follow_entry("XMRig pool", &mut selected, &pools);
        assert_eq!(selected, selection(0, "A", "10.0.0.1"));
    }
}
