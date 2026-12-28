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

use crate::app::Tab;
use crate::app::eframe_impl::ProcessStatesGui;
use crate::app::keys::KeyPressed;
use crate::components::gupax::FileWindow;
use crate::helper::ProcessName;
use crate::utils::constants::*;
use egui::*;
use log::debug;
use std::time::{Duration, Instant};
mod about;
pub mod common;
mod node;
mod p2pool;
pub mod settings;
mod status;
mod xmrig;
mod xmrig_proxy;
mod xvb;
pub use xmrig::ThreadsGiven;
impl crate::app::App {
    // The tab and its submenu, which tell the pages apart.
    fn page(&self) -> (u8, u8) {
        let state = &self.state;
        let submenu = match self.tab {
            Tab::About => 0,
            Tab::Status => state.status.submenu as u8,
            Tab::Settings => state.gupax.submenu as u8,
            Tab::Node => state.node.simple as u8,
            Tab::P2pool => state.p2pool.submenu as u8,
            Tab::Xmrig => state.xmrig.simple as u8,
            Tab::XmrigProxy => state.xmrig_proxy.simple as u8,
            Tab::Xvb => state.xvb.simple as u8,
        };
        (self.tab as u8, submenu)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn middle_panel(&mut self, ui: &mut egui::Ui, key: KeyPressed, states: &ProcessStatesGui) {
        self.follow_entries();
        // Middle panel, contents of the [Tab]
        debug!("App | Rendering CENTRAL_PANEL (tab contents)");
        super::page_panel(ui, self.page(), |ui| {
            ui.style_mut().override_text_style = Some(TextStyle::Body);
            match self.tab {
                Tab::About => self.about_show(key, ui),
                Tab::Status => {
                    debug!("App | Entering [Status] Tab");
                    crate::disk::state::Status::show(
                        &mut self.state.status,
                        &self.state.gupax.show_processes,
                        &self.pub_sys,
                        &self.node_api,
                        &self.p2pool_api,
                        &self.xmrig_api,
                        &self.xmrig_proxy_api,
                        &self.xvb_api,
                        &self.p2pool_img,
                        &self.xmrig_img,
                        states,
                        self.max_threads,
                        &self.gupax_p2pool_api,
                        &self.benchmarks,
                        &mut self.state.p2pool.observers,
                        &self.file_window,
                        ui,
                    );
                }
                Tab::Settings => {
                    debug!("App | Entering [Gupax] Tab");
                    self.show_settings(ui);
                }
                Tab::Node => {
                    debug!("App | Entering [Node] Tab");
                    let left_rpc_bind = crate::disk::state::Node::show(
                        &mut self.state.node,
                        &self.node,
                        &self.node_api,
                        &mut self.node_stdin,
                        &self.file_window,
                        ui,
                    );
                    // A Start or a Restart of this pass can hold the warning already.
                    if left_rpc_bind && !self.error_state.error {
                        self.launch_node(crate::errors::NodeLaunch::None);
                    }
                }
                Tab::P2pool => {
                    let (rpc_port, zmq_port) = self.state.node.current_ports(
                        states.is_alive(ProcessName::Node),
                        &self.node_img.lock().unwrap(),
                    );
                    debug!("App | Entering [P2Pool] Tab");
                    crate::disk::state::P2pool::show(
                        &mut self.state.p2pool,
                        &mut self.node_vec,
                        &self.og,
                        &self.ping,
                        &self.p2pool,
                        &self.p2pool_api,
                        &mut self.p2pool_stdin,
                        ui,
                        self.backup_hosts.clone(),
                        &self.state.gupax.absolute_p2pool_path,
                        zmq_port,
                        rpc_port,
                        &self.crawler,
                    );
                }
                Tab::Xmrig => {
                    debug!("App | Entering [XMRig] Tab");
                    let p2pool_stratum_port = self.p2pool_stratum_port(states, Instant::now());
                    crate::disk::state::Xmrig::show(
                        &mut self.state.xmrig,
                        &mut self.pool_vec,
                        &self.xmrig,
                        &self.xmrig_api,
                        &mut self.xmrig_stdin,
                        ui,
                        p2pool_stratum_port,
                        &mut self.xmrig_threads,
                        key.is_esc(),
                    );
                }
                Tab::XmrigProxy => {
                    debug!("App | Entering [XMRig-Proxy] Tab");
                    let p2pool_stratum_port = self.p2pool_stratum_port(states, Instant::now());
                    crate::disk::state::XmrigProxy::show(
                        &mut self.state.xmrig_proxy,
                        &self.xmrig_proxy,
                        &mut self.pool_vec,
                        &self.xmrig_proxy_api,
                        &mut self.xmrig_proxy_stdin,
                        ui,
                        p2pool_stratum_port,
                        states.is_alive(ProcessName::XmrigProxy),
                        &self.proxy_img,
                        &self.ip_local,
                        &self.ip_public,
                        &self.ip_public_v6,
                        &self.proxy_port_reachable,
                        &self.proxy_port_reachable_v6,
                        &self.helper,
                    );
                }
                Tab::Xvb => {
                    debug!("App | Entering [XvB] Tab");
                    crate::disk::state::Xvb::show(
                        &mut self.state.xvb,
                        &self.state.p2pool.address,
                        ui,
                        &self.xvb_api,
                        states.is_alive(ProcessName::Xvb),
                    );
                }
            }
        });
        self.follow_threads();
    }

    // A running P2Pool listens on the port it started with.
    fn p2pool_stratum_port(&mut self, states: &ProcessStatesGui, now: Instant) -> u16 {
        if states.is_alive(ProcessName::P2pool) {
            return self.p2pool_img.lock().unwrap().stratum_port;
        }
        let p2pool = &self.state.p2pool;
        let path = &self.state.gupax.absolute_p2pool_path;
        if let Some((read, read_path, read_at, port)) = &self.p2pool_settings_port
            && read == p2pool
            && read_path == path
            // An edit of the params file shows within a second.
            && now.duration_since(*read_at) < Duration::from_secs(1)
        {
            return *port;
        }
        let port = p2pool.with_params_file(path).stratum_port();
        self.p2pool_settings_port = Some((p2pool.clone(), path.clone(), now, port));
        port
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::app::Tab;
    use crate::app::eframe_impl::ProcessStatesGui;
    use crate::app::keys::KeyPressed;
    use crate::app::panels::tests::app;
    use crate::app::submenu_enum::SubmenuP2pool;
    use crate::app::submenu_enum::{SubmenuGupax, SubmenuStatus};
    use crate::helper::ProcessState;
    use egui::accesskit::{Rect, Role, TreeUpdate};
    use egui::{Context, Event, RawInput};
    use std::time::{Duration, Instant};
    use strum::IntoEnumIterator;

    #[test]
    fn each_submenu_has_its_own_page() {
        let mut app = app();
        let mut pages = std::collections::HashSet::new();
        for tab in Tab::iter() {
            app.tab = tab;
            pages.insert(app.page());
        }
        for submenu in SubmenuStatus::iter() {
            app.tab = Tab::Status;
            app.state.status.submenu = submenu;
            pages.insert(app.page());
        }
        for submenu in SubmenuGupax::iter() {
            app.tab = Tab::Settings;
            app.state.gupax.submenu = submenu;
            pages.insert(app.page());
        }
        for submenu in SubmenuP2pool::iter() {
            app.tab = Tab::P2pool;
            app.state.p2pool.submenu = submenu;
            pages.insert(app.page());
        }
        for simple in [false, true] {
            app.state.node.simple = simple;
            app.state.xmrig.simple = simple;
            app.state.xmrig_proxy.simple = simple;
            app.state.xvb.simple = simple;
            for tab in [Tab::Node, Tab::Xmrig, Tab::XmrigProxy, Tab::Xvb] {
                app.tab = tab;
                pages.insert(app.page());
            }
        }
        // One page for About, three for each of three tabs, and two for each of four tabs.
        assert_eq!(pages.len(), 1 + 3 * 3 + 2 * 4);
    }

    #[test]
    fn xmrig_tabs_show_the_stratum_port_of_the_running_p2pool() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state.p2pool.submenu = SubmenuP2pool::Advanced;
        app.state.p2pool.stratum_port = 3335;
        app.p2pool_img.lock().unwrap().stratum_port = 3334;
        app.p2pool.lock().unwrap().state = ProcessState::Alive;
        let states = ProcessStatesGui::new(&app);
        assert_eq!(app.p2pool_stratum_port(&states, Instant::now()), 3334);
    }

    #[test]
    fn xmrig_tabs_read_the_params_file_of_p2pool_each_second_or_on_a_settings_change() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state.gupax.absolute_p2pool_path = dir.path().join("p2pool");
        app.state.p2pool.submenu = SubmenuP2pool::Advanced;
        app.state.p2pool.arguments = "--params-file p2pool.conf".to_string();
        let states = ProcessStatesGui::new(&app);
        let now = Instant::now();
        assert_eq!(app.p2pool_stratum_port(&states, now), 3333);
        std::fs::write(dir.path().join("p2pool.conf"), "stratum 0.0.0.0:3334\n").unwrap();
        assert_eq!(app.p2pool_stratum_port(&states, now), 3333);
        let now = now + Duration::from_secs(1);
        assert_eq!(app.p2pool_stratum_port(&states, now), 3334);
        std::fs::write(dir.path().join("other.conf"), "stratum 0.0.0.0:3335\n").unwrap();
        app.state.p2pool.arguments = "--params-file other.conf".to_string();
        assert_eq!(app.p2pool_stratum_port(&states, now), 3335);
    }

    fn frame(ctx: &Context, app: &mut App, events: Vec<Event>) -> TreeUpdate {
        ctx.enable_accesskit();
        let states = ProcessStatesGui::new(app);
        let input = RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.middle_panel(ui, KeyPressed::None, &states));
        let tree = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        tree
    }

    fn enabled(tree: &TreeUpdate, label: &str) -> bool {
        (tree.nodes.iter())
            .find(|(_, node)| {
                matches!(node.role(), Role::Button | Role::CheckBox) && node.label() == Some(label)
            })
            .map(|(_, node)| !node.is_disabled())
            .unwrap()
    }

    #[test]
    fn xmrig_proxy_custom_start_options_disable_only_the_fields_they_replace() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        app.state.xmrig_proxy.simple = false;
        app.state.xmrig_proxy.name = "New pool".to_string();
        app.state.xmrig_proxy.arguments = "--bind 0.0.0.0:3355".to_string();
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Alive;
        let tree = frame(&Context::default(), &mut app, Vec::new());
        assert!(!enabled(&tree, "Add"));
        assert!(enabled(&tree, "Auto Redirect local Xmrig to Xmrig-Proxy"));
        assert!(enabled(&tree, "refresh ip"));
        let check = "check if XMRig-Proxy is accessible outside of the local network";
        assert!(enabled(&tree, check));
    }

    #[test]
    fn empty_payout_address_hints_at_its_beginning() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::P2pool;
        let tree = frame(&Context::default(), &mut app, Vec::new());
        let mut hints = tree.nodes.iter().filter_map(|(_, node)| node.placeholder());
        assert!(hints.any(|hint| hint == "4..."));
    }

    fn command_field_enabled(app: &mut App) -> bool {
        let tree = frame(&Context::default(), app, Vec::new());
        (tree.nodes.iter())
            .find(|(_, node)| {
                node.placeholder()
                    .is_some_and(|hint| hint.starts_with("Commands:"))
            })
            .map(|(_, node)| !node.is_disabled())
            .unwrap()
    }

    #[test]
    fn the_command_field_of_the_node_is_disabled_while_gupax_watches_a_node_it_did_not_start() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::Node;
        app.state.node.simple = false;
        app.node.lock().unwrap().state = ProcessState::Alive;
        assert!(command_field_enabled(&mut app));
        app.node.lock().unwrap().external = true;
        assert!(!command_field_enabled(&mut app));
        app.node.lock().unwrap().state = ProcessState::Dead;
        assert!(command_field_enabled(&mut app));
    }

    fn add_enabled(app: &mut App) -> bool {
        enabled(&frame(&Context::default(), app, Vec::new()), "Add")
    }

    fn text(tree: &TreeUpdate, start: &str) -> String {
        let text = (tree.nodes.iter())
            .filter_map(|(_, node)| node.value())
            .find(|text| text.starts_with(start));
        text.unwrap().to_string()
    }

    // The first text on the right of a label. The label is the first one below the title of its
    // section.
    fn text_beside(tree: &TreeUpdate, section: &str, label: &str) -> String {
        let texts = (tree.nodes.iter()).filter(|(_, node)| node.role() == Role::Label);
        let texts = texts.filter_map(|(_, node)| Some((node.value()?, node.bounds()?)));
        let texts: Vec<_> = texts.collect();
        let title = texts.iter().find(|(text, _)| *text == section).unwrap().1;
        // The labels of the next column are further on the right.
        let below =
            |place: &Rect| place.y0 >= title.y1 && (0.0..200.0).contains(&(place.x0 - title.x0));
        let labels = texts
            .iter()
            .filter(|(text, place)| *text == label && below(place));
        let label = labels.min_by(|a, b| a.1.y0.total_cmp(&b.1.y0)).unwrap().1;
        let middle = (label.y0 + label.y1) / 2.0;
        let beside = texts
            .iter()
            .filter(|(_, place)| place.x0 >= label.x1 && place.y0 < middle && middle < place.y1);
        let first = beside.min_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
        first.unwrap().0.to_string()
    }

    fn marked_valid(app: &mut App, section: &str, label: &str) -> bool {
        let tree = frame(&Context::default(), app, Vec::new());
        text_beside(&tree, section, label).ends_with('✔')
    }

    #[test]
    fn api_or_bind_ip_field_marks_valid_an_address_its_process_takes() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state.node.simple = false;
        app.state.xmrig.simple = false;
        app.state.xmrig_proxy.simple = false;
        let fields = [
            (
                Tab::Node,
                "Listening addresses",
                "RPC IP",
                ["::1", "0.0.0.0"],
                ["::", "mypc.lan"],
            ),
            (
                Tab::Node,
                "Listening addresses",
                "ZMQ IP",
                ["192.168.1.5", "LocalHost"],
                ["::1", "mypc.lan"],
            ),
            (
                Tab::Xmrig,
                "HTTP API",
                "IP",
                ["192.168.1.5", "::1"],
                ["[::1]", "mypc.lan"],
            ),
            (
                Tab::XmrigProxy,
                "HTTP API",
                "IP",
                ["192.168.1.5", "::1"],
                ["[::1]", "mypc.lan"],
            ),
            (
                Tab::XmrigProxy,
                "Miners",
                "Bind IP",
                ["::", "LocalHost"],
                ["[::1]", "mypc.lan"],
            ),
        ];
        for (tab, section, label, valid, invalid) in fields {
            app.tab = tab;
            for (ips, marked) in [(valid, true), (invalid, false)] {
                for ip in ips {
                    app.state.node.api_ip = ip.to_string();
                    app.state.node.zmq_ip = ip.to_string();
                    app.state.xmrig.api_ip = ip.to_string();
                    app.state.xmrig_proxy.api_ip = ip.to_string();
                    app.state.xmrig_proxy.ip = ip.to_string();
                    let shown = marked_valid(&mut app, section, label);
                    assert_eq!(shown, marked, "{label} {ip}");
                }
            }
        }
    }

    #[test]
    fn p2pool_node_with_an_invalid_ip_cannot_be_added() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::P2pool;
        app.state.p2pool.submenu = SubmenuP2pool::Advanced;
        app.state.p2pool.name = "New node".to_string();
        app.state.p2pool.ip = "node.example.com".to_string();
        assert!(add_enabled(&mut app));
        app.state.p2pool.ip = "node example".to_string();
        assert!(!add_enabled(&mut app));
    }

    #[test]
    fn xmrig_pool_with_an_invalid_ip_cannot_be_added() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::Xmrig;
        app.state.xmrig.simple = false;
        app.state.xmrig.name = "New pool".to_string();
        app.state.xmrig.rig = String::new();
        assert!(add_enabled(&mut app));
        app.state.xmrig.ip = "pool example".to_string();
        assert!(!add_enabled(&mut app));
    }

    #[test]
    fn xmrig_proxy_pool_with_an_invalid_ip_cannot_be_added() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        app.state.xmrig_proxy.simple = false;
        app.state.xmrig_proxy.name = "New pool".to_string();
        app.state.xmrig_proxy.rig = String::new();
        assert!(add_enabled(&mut app));
        app.state.xmrig_proxy.p2pool_ip = "pool example".to_string();
        assert!(!add_enabled(&mut app));
    }

    #[test]
    fn node_or_pool_with_a_name_in_any_format_can_be_added() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::P2pool;
        app.state.p2pool.submenu = SubmenuP2pool::Advanced;
        app.state.p2pool.name = "Node (EU)".to_string();
        app.state.p2pool.ip = "node.example.com".to_string();
        assert!(add_enabled(&mut app));
        app.tab = Tab::Xmrig;
        app.state.xmrig.simple = false;
        app.state.xmrig.name = "Pool (EU)".to_string();
        app.state.xmrig.ip = "pool.example.com".to_string();
        assert!(add_enabled(&mut app));
        app.tab = Tab::XmrigProxy;
        app.state.xmrig_proxy.simple = false;
        app.state.xmrig_proxy.name = "Pool (EU)".to_string();
        app.state.xmrig_proxy.p2pool_ip = "127.0.0.1".to_string();
        assert!(add_enabled(&mut app));
    }

    #[test]
    fn node_or_pool_without_a_name_or_with_a_space_at_either_end_of_it_cannot_be_added() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state.p2pool.submenu = SubmenuP2pool::Advanced;
        app.state.p2pool.ip = "node.example.com".to_string();
        app.state.xmrig.simple = false;
        app.state.xmrig_proxy.simple = false;
        for tab in [Tab::P2pool, Tab::Xmrig, Tab::XmrigProxy] {
            app.tab = tab;
            for (name, valid) in [
                ("New", true),
                ("", false),
                ("   ", false),
                (" New", false),
                ("New ", false),
            ] {
                let field = match tab {
                    Tab::P2pool => &mut app.state.p2pool.name,
                    Tab::Xmrig => &mut app.state.xmrig.name,
                    _ => &mut app.state.xmrig_proxy.name,
                };
                *field = name.to_string();
                assert_eq!(add_enabled(&mut app), valid, "{tab} {name:?}");
            }
        }
    }

    fn click(app: &mut App, label: &str) -> TreeUpdate {
        let ctx = Context::default();
        let tree = frame(&ctx, app, Vec::new());
        frame(&ctx, app, vec![crate::app::click_on(&tree, label)])
    }

    #[test]
    fn delete_after_the_other_tab_deleted_a_pool_removes_the_selected_pool() {
        use crate::disk::pool::Pool;

        let pool = |name: &str| (name.to_string(), Pool::p2pool());
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.pool_vec = vec![pool("A"), pool("B"), pool("C")];
        app.state.xmrig.simple = false;
        app.state.xmrig.selected_pool.index = 2;
        app.state.xmrig.selected_pool.name = "C".to_string();
        app.state.xmrig_proxy.simple = false;
        app.state.xmrig_proxy.selected_pool.name = "A".to_string();
        app.tab = Tab::XmrigProxy;
        click(&mut app, "Delete");
        app.tab = Tab::Xmrig;
        click(&mut app, "Delete");
        assert_eq!(app.pool_vec, vec![pool("B")]);
    }

    fn leave_rpc_bind_field(app: &mut App, api_ip: &str) {
        use egui::accesskit::{Action, ActionRequest, TreeId};
        use egui::{Key, Modifiers};

        let ctx = Context::default();
        app.tab = Tab::Node;
        app.state.node.simple = false;
        app.state.node.api_ip = api_ip.to_string();
        let tree = frame(&ctx, app, Vec::new());
        let (field, _) = (tree.nodes.iter())
            .find(|(_, node)| node.role() == Role::TextInput && node.value() == Some(api_ip))
            .unwrap();
        let focus = Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: *field,
            data: None,
        });
        frame(&ctx, app, vec![focus]);
        let enter = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, app, vec![enter]);
    }

    #[test]
    fn rpc_bind_field_left_with_an_address_outside_this_machine_shows_the_warning() {
        use crate::errors::{ErrorButtons, NodeLaunch};

        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        leave_rpc_bind_field(&mut app, "192.168.1.6");
        assert!(app.error_state.error);
        let warning = ErrorButtons::ConfirmExternalBind(NodeLaunch::None);
        assert_eq!(app.error_state.buttons, warning);
    }

    #[test]
    fn rpc_bind_field_shows_no_warning_on_this_machine_or_once_acknowledged() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        leave_rpc_bind_field(&mut app, "LocalHost");
        assert!(!app.error_state.error);
        app.state.node.confirmed_external_bind = true;
        leave_rpc_bind_field(&mut app, "10.0.0.2");
        assert!(!app.error_state.error);
    }

    #[test]
    fn rpc_bind_field_keeps_the_warning_held_by_a_start() {
        use crate::errors::{ErrorButtons, ErrorFerris, NodeLaunch};

        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        let warning = ErrorButtons::ConfirmExternalBind(NodeLaunch::Start);
        app.error_state.set("", ErrorFerris::Cute, warning.clone());
        leave_rpc_bind_field(&mut app, "192.168.1.6");
        assert_eq!(app.error_state.buttons, warning);
    }

    #[test]
    fn p2pool_options_reset_to_the_ports_of_the_running_node() {
        use crate::helper::node::ImgNode;

        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::P2pool;
        app.state.p2pool.submenu = SubmenuP2pool::Advanced;
        app.state.p2pool.local_node = true;
        *app.node_img.lock().unwrap() = ImgNode {
            rpc_port: 18089,
            zmq_port: 18084,
            ..ImgNode::default()
        };
        app.node.lock().unwrap().state = ProcessState::Alive;
        click(&mut app, " Reset to Simple options ");
        let arguments = &app.state.p2pool.arguments;
        assert!(
            arguments.contains("--rpc-port 18089 --zmq-port 18084"),
            "{arguments}"
        );
    }

    #[test]
    fn p2pool_options_reset_to_the_node_settings_while_the_node_is_stopped() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::P2pool;
        app.state.p2pool.submenu = SubmenuP2pool::Advanced;
        app.state.p2pool.local_node = true;
        app.state.node.simple = false;
        app.state.node.api_port = "18089".to_string();
        app.state.node.zmq_port = "18084".to_string();
        click(&mut app, " Reset to Simple options ");
        let arguments = &app.state.p2pool.arguments;
        assert!(
            arguments.contains("--rpc-port 18089 --zmq-port 18084"),
            "{arguments}"
        );
    }

    #[test]
    fn xmrig_proxy_tab_shows_the_port_the_proxy_runs_or_will_run_on() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        app.state.xmrig_proxy.simple = false;
        app.state.xmrig_proxy.port = "3356".to_string();
        app.proxy_img.lock().unwrap().port = 3357;
        let port = |app: &mut App| {
            text_beside(
                &frame(&Context::default(), app, Vec::new()),
                "Connect a miner",
                "Proxy port",
            )
        };
        assert_eq!(port(&mut app), "3356");
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Alive;
        assert_eq!(port(&mut app), "3357");
    }

    #[test]
    fn xmrig_proxy_tab_shows_the_port_of_options_set_in_the_same_frame() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        app.state.xmrig_proxy.simple = false;
        app.state.xmrig_proxy.port = "3356".to_string();
        let tree = click(&mut app, " Reset to Simple options ");
        assert_eq!(text_beside(&tree, "Connect a miner", "Proxy port"), "3355");
    }

    #[test]
    fn xmrig_proxy_tab_checks_the_port_the_proxy_runs_on() {
        use std::net::{Ipv4Addr, TcpListener};

        let [running, set] = [(); 2].map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
        let port = |listener: &TcpListener| listener.local_addr().unwrap().port();
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        app.state.xmrig_proxy.simple = false;
        app.state.xmrig_proxy.port = port(&set).to_string();
        app.proxy_img.lock().unwrap().port = port(&running);
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Alive;
        *app.ip_public.lock().unwrap() = Some(Ipv4Addr::LOCALHOST);
        *app.ip_public_v6.lock().unwrap() = Some(std::net::Ipv6Addr::LOCALHOST);
        click(
            &mut app,
            "check if XMRig-Proxy is accessible outside of the local network",
        );
        running.set_nonblocking(true).unwrap();
        let start = Instant::now();
        while running.accept().is_err() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
        set.set_nonblocking(true).unwrap();
        assert!(set.accept().is_err());
    }

    #[test]
    fn xmrig_proxy_tab_checks_the_port_on_the_public_ipv6_address() {
        use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};

        let running = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        app.proxy_img.lock().unwrap().port = running.local_addr().unwrap().port();
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Alive;
        *app.ip_public.lock().unwrap() = Some(Ipv4Addr::LOCALHOST);
        *app.ip_public_v6.lock().unwrap() = Some(Ipv6Addr::LOCALHOST);
        click(
            &mut app,
            "check if XMRig-Proxy is accessible outside of the local network",
        );
        running.set_nonblocking(true).unwrap();
        let start = Instant::now();
        while running.accept().is_err() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn xmrig_proxy_tab_shows_the_public_ipv6_address_in_brackets_as_possibly_temporary() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        *app.ip_public_v6.lock().unwrap() = Some(std::net::Ipv6Addr::LOCALHOST);
        let tree = frame(&Context::default(), &mut app, Vec::new());
        let address = text_beside(&tree, "Connect a miner", "Public IPv6");
        assert_eq!(address, "[::1]");
        assert_eq!(text(&tree, "(can"), "(can be temporary)");
    }

    #[test]
    fn xmrig_proxy_tab_shows_whether_the_proxy_listens_on_a_known_public_ipv6_address() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Alive;
        *app.proxy_port_reachable_v6.lock().unwrap() = true;
        let shown = |app: &mut App| {
            let tree = frame(&Context::default(), app, Vec::new());
            let mut texts = tree.nodes.iter().filter_map(|(_, node)| node.value());
            let text = texts.find(|text| text.ends_with("the public IPv6 address"));
            text.map(str::to_owned)
        };
        assert_eq!(shown(&mut app), None);
        *app.ip_public_v6.lock().unwrap() = Some(std::net::Ipv6Addr::LOCALHOST);
        assert_eq!(
            shown(&mut app).as_deref(),
            Some("Proxy listens on the public IPv6 address")
        );
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Dead;
        assert_eq!(
            shown(&mut app).as_deref(),
            Some("Proxy does not listen on the public IPv6 address")
        );
    }

    #[test]
    fn xmrig_proxy_tab_shows_its_port_reachable_only_while_the_proxy_runs() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::XmrigProxy;
        *app.proxy_port_reachable.lock().unwrap() = true;
        let reachable = |app: &mut App| {
            text(
                &frame(&Context::default(), app, Vec::new()),
                "Proxy port is",
            )
        };
        assert_eq!(
            reachable(&mut app),
            "Proxy port is not reachable from outside the local network"
        );
        app.xmrig_proxy.lock().unwrap().state = ProcessState::Alive;
        assert_eq!(
            reachable(&mut app),
            "Proxy port is reachable from outside the local network"
        );
    }

    #[test]
    fn node_log_level_slider_stops_at_the_highest_level_of_monerod() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.tab = Tab::Node;
        app.state.node.simple = false;
        app.state.node.log_level = 6;
        frame(&Context::default(), &mut app, Vec::new());
        assert_eq!(app.state.node.log_level, 4);
    }
}
