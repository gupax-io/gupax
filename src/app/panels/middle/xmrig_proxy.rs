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

use crate::miscs::DisabledHover;
use egui::{TextStyle, Ui};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex};

use log::debug;

use crate::app::panels::lines::next_block;
use crate::app::panels::middle::common::console::ConsolePage;
use crate::app::panels::middle::common::console::{console, input_args_field, start_options_field};
use crate::app::panels::middle::common::fields::{
    API_IP, API_PORT, API_TOKEN, BIND_IP, BIND_PORT, POOL_IP, POOL_NAME, POOL_PORT, RIG_ID,
    text_row,
};
use crate::app::panels::middle::common::header_tab::header_tab;
use crate::app::panels::middle::common::list_poolnode::list_poolnode;
use crate::app::panels::middle::common::state_edit_field::tls_row;
use crate::app::panels::sections::{Columns, Section, row};
use crate::disk::state::{StartOptionsMode, XmrigProxy};
use crate::helper::xrig::xmrig_proxy::{ImgProxy, PubXmrigProxyApi};
use crate::helper::{Helper, Process, ProcessName};
use crate::miscs::{width_txt, wrapped};
use crate::utils::constants::{IP_NOT_FOUND, PROXY_IPV6_CHECK, PROXY_PUBLIC_IPV6};
use crate::{SPACE, START_OPTIONS_HOVER, XMRIG_PROXY_INPUT, XMRIG_PROXY_REDIRECT, XMRIG_PROXY_URL};

use super::common::list_poolnode::PoolNode;

// A line with an IP address and a note on it, or how to find the address.
fn address_line(ui: &mut Ui, label: &str, ip: Option<String>, [note, help]: [&str; 2]) {
    let note = ip.as_ref().map(|_| note).filter(|note| !note.is_empty());
    let address = ip.unwrap_or_else(|| IP_NOT_FOUND.to_string());
    let texts = [Some(address.as_str()), note];
    row(ui, label, |ui| {
        ui.horizontal_wrapped(|ui| {
            for text in texts.into_iter().flatten() {
                let text = ui.label(text);
                if !help.is_empty() {
                    text.on_hover_text(help);
                }
            }
        });
    });
}

const PORT_NOT_REACHABLE: &str = "Proxy port is not reachable from outside the local network";

impl XmrigProxy {
    #[inline(always)] // called once
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        process: &Arc<Mutex<Process>>,
        pool_vec: &mut Vec<(String, PoolNode)>,
        api: &Arc<Mutex<PubXmrigProxyApi>>,
        buffer: &mut String,
        ui: &mut egui::Ui,
        stratum_port: u16,
        alive: bool,
        proxy_img: &Mutex<ImgProxy>,
        local_ip: &Arc<Mutex<Option<IpAddr>>>,
        public_ip: &Arc<Mutex<Option<Ipv4Addr>>>,
        public_ip_v6: &Arc<Mutex<Option<Ipv6Addr>>>,
        port_reachable: &Arc<Mutex<bool>>,
        port_reachable_v6: &Arc<Mutex<bool>>,
        helper: &Arc<Mutex<Helper>>,
    ) {
        header_tab(
            ui,
            None,
            &[("XMRig-Proxy", XMRIG_PROXY_URL, "")],
            Some("High performant proxy for your miners"),
            true,
        );
        // console output for log
        debug!("XMRig-Proxy Tab | Rendering [Console]");
        ui.vertical(|ui| {
            let mut page = ConsolePage::new(ui, !self.simple);
            let console_height = page.console_height(&mut self.console_height);
            page.console.group(|ui| {
                console(
                    ui,
                    &api.lock().unwrap().output,
                    console_height,
                    ProcessName::XmrigProxy,
                    !self.simple,
                );
                //---------------------------------------------------------------------------------------------------- [Advanced] Console
                if !self.simple {
                    ui.separator();
                    input_args_field(
                        ui,
                        buffer,
                        process,
                        r#"Commands: [h]ashrate, [c]onnections, [v]erbose, [w]orkers"#,
                        XMRIG_PROXY_INPUT,
                    );
                }
            });
            let page_ui = ui;
            let ui = page.settings();
            if !self.simple {
                self.settings(ui, pool_vec, stratum_port);
            }
            Section::new("Connect a miner").show(ui, |ui| {
                ui.label(wrapped(ui, "To connect a miner to this proxy, start xmrig with the option '-o IP:PORT':"));
                ui.label(wrapped(ui, "If the miner is on the same local network as the proxy, use the local IP.\nIf not, use the public IP. You may have to open xmrig-proxy port in your firewall and or network router."));
                ui.add_space(SPACE);
                // The user starts the lookup: it can take some time and contacts a DNS server.
                if ui.button("refresh ip").clicked() {
                    Helper::spawn_ip_fetch(helper);
                }
                let ip = local_ip.lock().unwrap().map(|ip| ip.to_string());
                address_line(ui, "Local IP", ip, ["", ""]);
                let ip = public_ip.lock().unwrap().map(|ip| ip.to_string());
                address_line(ui, "Public IP", ip, ["", ""]);
                // The form that the option '-o' of XMRig takes.
                let ip = public_ip_v6.lock().unwrap().map(|ip| format!("[{ip}]"));
                let note = ["(can be temporary)", PROXY_PUBLIC_IPV6];
                address_line(ui, "Public IPv6", ip, note);
                let (proxy_port, _) = self.current_ports(alive, &proxy_img.lock().unwrap());
                row(ui, "Proxy port", |ui| ui.label(proxy_port.to_string()));
                ui.add_space(SPACE);
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(alive, |ui| {
                        if ui
                            .button("check if XMRig-Proxy is accessible outside of the local network")
                            .clicked()
                        {
                            Helper::spawn_proxy_port_reachable(helper, proxy_port);
                        }
                    })
                    .response
                    .on_disabled_hover_text_in_view("Start the proxy to enable this button");
                    // The result stays on its line when it changes.
                    next_block(ui, width_txt(ui, PORT_NOT_REACHABLE, &TextStyle::Body));
                    if alive && *port_reachable.lock().unwrap() {
                        ui.label("Proxy port is reachable from outside the local network");
                    } else {
                        ui.label(PORT_NOT_REACHABLE);
                    }
                });
                if public_ip_v6.lock().unwrap().is_some() {
                    let listens = if alive && *port_reachable_v6.lock().unwrap() {
                        "Proxy listens on the public IPv6 address"
                    } else {
                        "Proxy does not listen on the public IPv6 address"
                    };
                    ui.label(listens).on_hover_text(PROXY_IPV6_CHECK);
                }
            });
            page.end(page_ui);
        });
    }

    fn settings(&mut self, ui: &mut Ui, pool_vec: &mut Vec<(String, PoolNode)>, stratum_port: u16) {
        debug!("XMRig-Proxy Tab | Rendering [Arguments]");
        let default_args_simple = self.start_options(StartOptionsMode::Simple, stratum_port);
        let default_args_advanced = self.start_options(StartOptionsMode::Advanced, stratum_port);
        start_options_field(
            ui,
            &mut self.arguments,
            &default_args_simple,
            &default_args_advanced,
            Self::process_name().start_options_hint(),
            START_OPTIONS_HOVER,
        );
        let settings_used = self.arguments.is_empty();
        let subject = |title| Section::new(title).enabled(settings_used);
        let mut columns = Columns::new(ui);
        columns.section(0, Section::new("Miners"), |ui| {
            ui.checkbox(
                &mut self.redirect_local_xmrig,
                "Auto Redirect local Xmrig to Xmrig-Proxy",
            )
            .on_hover_text(XMRIG_PROXY_REDIRECT);

            // idea
            // need to warn the user if local firewall is blocking port
            // need to warn the user if NAT is blocking port
            // need to show local ip address
            // need to show public ip

            debug!("XMRig-Proxy Tab | Rendering [BIND] TextEdits");
            ui.add_enabled_ui(settings_used, |ui| {
                text_row(ui, "Bind IP", BIND_IP, &mut self.ip);
                text_row(ui, "Bind port", BIND_PORT, &mut self.port);
            });
        });
        debug!("XMRig-Proxy Tab | Rendering [Pool List] elements");
        columns.section(1, subject("Pool"), |ui| self.pool(ui, pool_vec));
        debug!("XMRig-Proxy Tab | Rendering [API] TextEdits");
        columns.section(0, subject("HTTP API"), |ui| {
            text_row(ui, "IP", API_IP, &mut self.api_ip);
            text_row(ui, "Port", API_PORT, &mut self.api_port);
            text_row(ui, "Token", API_TOKEN, &mut self.token);
        });
        columns.end(ui);
    }

    fn pool(&mut self, ui: &mut Ui, pool_vec: &mut Vec<(String, PoolNode)>) {
        // The rig ID is optional.
        let valid = POOL_NAME.is_valid(&self.name)
            && POOL_IP.is_valid(&self.p2pool_ip)
            && POOL_PORT.is_valid(&self.p2pool_port);
        let current = &mut (
            &mut self.name,
            &mut self.p2pool_ip,
            &mut self.p2pool_port,
            &mut self.rig,
        );
        let selected = &mut self.selected_pool;
        list_poolnode(ui, "Saved pools", current, selected, pool_vec, !valid);
        text_row(ui, "Name", POOL_NAME, &mut self.name);
        text_row(ui, "IP", POOL_IP, &mut self.p2pool_ip);
        text_row(ui, "Port", POOL_PORT, &mut self.p2pool_port);
        text_row(ui, "Rig ID", RIG_ID, &mut self.rig);
        debug!("XMRig-Proxy Tab | Rendering [TLS/Keepalive] buttons");
        tls_row(ui, &mut self.tls, &mut self.keepalive);
    }
}
