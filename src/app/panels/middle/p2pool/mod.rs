use crate::app::BackupNodes;
use crate::app::panels::middle::common::console::ConsolePage;
use crate::app::panels::middle::common::console::{console, input_args_field, start_options_field};
use crate::app::panels::middle::common::fields::{
    MONERO_ADDRESS, MONERO_SUBADDRESS, wide_text_row,
};
use crate::app::panels::sections::Section;
use crate::app::submenu_enum::SubmenuP2pool;
use crate::disk::state::{P2pool, StartOptionsMode, State};
use crate::helper::crawler::Crawler;
use crate::helper::p2pool::PubP2poolApi;
use egui::Image;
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
use crate::{components::node::*, constants::*, helper::*};
use log::*;

use std::path::Path;
use std::sync::{Arc, Mutex};

use super::common::header_tab::header_tab;
use super::common::list_poolnode::PoolNode;

mod advanced;
mod crawler;
mod simple;

impl P2pool {
    #[inline(always)] // called once
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        node_vec: &mut Vec<(String, PoolNode)>,
        _og: &Arc<Mutex<State>>,
        ping: &Arc<Mutex<Ping>>,
        process: &Arc<Mutex<Process>>,
        api: &Arc<Mutex<PubP2poolApi>>,
        buffer: &mut String,
        ui: &mut egui::Ui,
        backup_nodes: BackupNodes,
        path: &Path,
        local_node_zmq_port: u16,
        local_node_rpc_port: u16,
        crawler: &Arc<Mutex<Crawler>>,
    ) {
        //---------------------------------------------------------------------------------------------------- [Simple] Console
        // debug!("P2Pool Tab | Rendering [Console]");
        // let mut prefer_local_node = api.lock().unwrap().prefer_local_node;
        let logo = Some(Image::from_bytes("bytes:/p2pool.png", BYTES_P2POOL));
        header_tab(
            ui,
            logo,
            &[("P2Pool", P2POOL_URL, "")],
            Some("Decentralized pool for Monero mining"),
            true,
        );
        ui.vertical(|ui| {
            let mut page = ConsolePage::new(ui, self.submenu != SubmenuP2pool::Simple);
            let console_height = page.console_height(&mut self.console_height);
            page.console.group(|ui| {
                console(
                    ui,
                    &api.lock().unwrap().output,
                    console_height,
                    ProcessName::P2pool,
                    self.submenu == SubmenuP2pool::Advanced,
                );
                if self.submenu == SubmenuP2pool::Advanced {
                    ui.separator();
                    input_args_field(
                        ui,
                        buffer,
                        process,
                        r#"Type a command (e.g "help" or "status") and press Enter"#,
                        P2POOL_INPUT,
                    );
                }
            });

            let page_ui = ui;
            let ui = page.settings();
            if self.submenu == SubmenuP2pool::Advanced {
                let default_args_simple = self.start_options(
                    path,
                    &backup_nodes,
                    StartOptionsMode::Simple,
                    local_node_zmq_port,
                    local_node_rpc_port,
                );
                let default_args_advanced = self.start_options(
                    path,
                    &backup_nodes,
                    StartOptionsMode::Advanced,
                    local_node_zmq_port,
                    local_node_rpc_port,
                );
                start_options_field(
                    ui,
                    &mut self.arguments,
                    &default_args_simple,
                    &default_args_advanced,
                    Self::process_name().start_options_hint(),
                    START_OPTIONS_HOVER,
                );
            }
            debug!("P2Pool Tab | Rendering [Address]");
            Section::new("Payout").show(ui, |ui| {
                wide_text_row(ui, "Monero address", MONERO_ADDRESS, &mut self.address);
                if self.submenu == SubmenuP2pool::Advanced {
                    wide_text_row(ui, "Subaddress", MONERO_SUBADDRESS, &mut self.subaddress);
                }
            });
            match self.submenu {
                SubmenuP2pool::Simple => self.simple(ui, crawler, backup_nodes),
                SubmenuP2pool::Advanced => {
                    self.advanced(ui, node_vec);
                }
                SubmenuP2pool::Crawler => self.crawler(ui, crawler, ping, api, backup_nodes),
            }
            page.end(page_ui);
        });
    }
}
