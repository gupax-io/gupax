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

use crate::app::panels::middle::common::fields::{
    BIND_PORT, NODE_IP, NODE_NAME, NODE_RPC, NODE_ZMQ, text_row,
};
use crate::app::panels::middle::common::list_poolnode::{PoolNode, list_poolnode};
use crate::app::panels::middle::common::state_edit_field::peers_and_log_rows;
use crate::app::panels::sections::{Columns, Section, row, value_buttons};
use crate::disk::state::{P2pool, P2poolChain};

use crate::constants::*;
use egui::Ui;
use log::*;

impl P2pool {
    pub(super) fn advanced(&mut self, ui: &mut Ui, node_vec: &mut Vec<(String, PoolNode)>) {
        let settings_used = self.arguments.is_empty();
        let subject = |title| Section::new(title).enabled(settings_used);
        let mut columns = Columns::new(ui);
        debug!("P2Pool Tab | Rendering [Main/Mini/Nano/Peers/Log] elements");
        columns.section(0, subject("P2Pool"), |ui| {
            self.chain_row(ui);
            self.stratum_port_row(ui);
            debug!("P2Pool Tab | Rendering Backup host button");
            row(ui, "", |ui| {
                ui.checkbox(&mut self.backup_host, "Backup host")
                    .on_hover_text(P2POOL_BACKUP_HOST_ADVANCED);
            });
        });
        debug!("P2Pool Tab | Rendering [Node List] elements");
        columns.section(1, subject("Monero node"), |ui| self.node(ui, node_vec));
        columns.section(0, subject("Peers and log"), |ui| {
            peers_and_log_rows(
                ui,
                &mut self.out_peers,
                &mut self.in_peers,
                &mut self.log_level,
                P2POOL_LOG_LEVEL_MAX,
                P2POOL_LOG,
            );
        });
        columns.end(ui);
    }

    fn chain_row(&mut self, ui: &mut Ui) {
        let chains = [
            (P2poolChain::Main, "Main", P2POOL_MAIN),
            (P2poolChain::Mini, "Mini", P2POOL_MINI),
            (P2poolChain::Nano, "Nano", P2POOL_NANO),
        ];
        row(ui, "Chain", |ui| {
            value_buttons(ui, &mut self.chain, &[&chains]);
        });
    }

    fn node(&mut self, ui: &mut Ui, node_vec: &mut Vec<(String, PoolNode)>) {
        let valid = NODE_NAME.is_valid(&self.name)
            && NODE_IP.is_valid(&self.ip)
            && NODE_RPC.is_valid(&self.rpc)
            && NODE_ZMQ.is_valid(&self.zmq);
        list_poolnode(
            ui,
            "Saved nodes",
            &mut (&mut self.name, &mut self.ip, &mut self.rpc, &mut self.zmq),
            &mut self.selected_node,
            node_vec,
            !valid,
        );
        text_row(ui, "Name", NODE_NAME, &mut self.name);
        text_row(ui, "IP", NODE_IP, &mut self.ip);
        text_row(ui, "RPC port", NODE_RPC, &mut self.rpc);
        text_row(ui, "ZMQ port", NODE_ZMQ, &mut self.zmq);
    }

    /// TODO: find a better solution to handle settings that are not String ?
    fn stratum_port_row(&mut self, ui: &mut Ui) {
        let mut port = self.stratum_port.to_string();
        text_row(ui, "Stratum port", BIND_PORT, &mut port);
        if BIND_PORT.is_valid(&port)
            && let Ok(port) = port.parse()
        {
            self.stratum_port = port;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::disk::state::P2pool;
    use egui::{Context, Event, Key, Modifiers, RawInput};

    // Types [text] over the whole field of the stratum port.
    fn type_stratum_port(p2pool: &mut P2pool, text: &str) {
        let ctx = Context::default();
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        for events in [
            vec![],
            vec![key(Key::Tab, Modifiers::NONE)],
            vec![key(Key::A, Modifiers::COMMAND)],
            vec![Event::Text(text.to_string())],
        ] {
            let input = RawInput {
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                p2pool.stratum_port_row(ui);
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn stratum_port_typed_in_advanced_mode_is_kept_only_when_valid() {
        let mut p2pool = P2pool::default();
        type_stratum_port(&mut p2pool, "3334");
        assert_eq!(p2pool.stratum_port, 3334);
        type_stratum_port(&mut p2pool, "0");
        assert_eq!(p2pool.stratum_port, 3334);
    }
}
