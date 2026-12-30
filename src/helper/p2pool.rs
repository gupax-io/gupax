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

use super::Helper;
use super::Process;
use crate::app::BackupNodes;
use crate::app::panels::middle::common::list_poolnode::PoolNode;
use crate::app::submenu_enum::SubmenuP2pool;
use crate::components::node::RemoteNode;
use crate::disk::node::Node as NodeString;
use crate::disk::state::Node;
use crate::disk::state::P2pool;
use crate::disk::state::P2poolChain;
use crate::disk::state::StartOptionsMode;
use crate::helper::ProcessName;
use crate::helper::ProcessSignal;
use crate::helper::ProcessState;
use crate::helper::check_died;
use crate::helper::check_user_input;
use crate::helper::crawler::Crawler;
use crate::helper::localhost_ip;
use crate::helper::payout_sync;
use crate::helper::signal_end;
use crate::helper::sleep_end_loop;
use crate::regex::P2POOL_REGEX;
use crate::regex::contains_end_status;
use crate::regex::contains_statuscommand;
use crate::regex::contains_yourhashrate;
use crate::regex::contains_yourshare;
use crate::regex::contains_zmq_failure;
use crate::regex::estimated_hr;
use crate::regex::nb_current_shares;
use crate::utils::regex::contains_node;
use crate::utils::regex::contains_window_nb_blocks;
use crate::utils::regex::on_this_machine;
use crate::utils::regex::p2pool_monero_node;
use crate::utils::regex::pplns_window_nb_blocks;
use crate::{
    constants::*, disk::gupax_p2pool_api::GupaxP2poolApi, helper::MONERO_BLOCK_TIME_IN_SECONDS,
    human::*, macros::*, xmr::*,
};
use enclose::enc;
use log::*;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::Write as IoWrite;
use std::mem;
use std::net::IpAddr;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::process::Command;
use std::{
    fmt::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::*,
};
use tokio::time::sleep;
impl Helper {
    #[cold]
    #[inline(never)]
    fn read_pty_p2pool(
        output_parse: Arc<Mutex<String>>,
        output_pub: Arc<Mutex<String>>,
        reader: Box<dyn std::io::Read + Send>,
        gupax_p2pool_api: Arc<Mutex<GupaxP2poolApi>>,
        gui_api: Arc<Mutex<PubP2poolApi>>,
    ) {
        let mut stdout = crate::helper::text_lines(reader);

        // The terminal writes escape sequences with the first lines that it shows.
        let mut shown = 0usize;
        let mut status_output = false;
        while let Some(Ok(mut line)) = stdout.next() {
            if shown < 22 {
                line = strip_ansi_escapes::strip_str(line);
            }
            if contains_node(&line) {
                if let Some(node) = p2pool_monero_node(&line) {
                    if gui_api.lock().unwrap().current_node.as_ref() != Some(&node) {
                        gui_api.lock().unwrap().current_node = Some(node);
                    }
                } else {
                    error!(
                        "P2Pool | PTY Getting data from status: Lines contains a Monero node but no value found: {line}"
                    );
                }
            }
            // if command status is sent by gupax process and not the user, forward it only to update_from_status method.
            // 25 lines after the command are the result of status, with last line finishing by update.
            if gui_api.lock().unwrap().status_command && contains_statuscommand(&line) {
                status_output = true;
                continue;
            }
            if status_output {
                if contains_yourhashrate(&line) {
                    if let Some(ehr) = estimated_hr(&line) {
                        debug!(
                            "P2Pool | PTY getting current estimated HR data from status: {ehr} KH/s"
                        );
                        // multiply by a thousand because value is given as kH/s instead H/s
                        gui_api.lock().unwrap().sidechain_ehr = ehr;
                        debug!(
                            "P2Pool | PTY getting current estimated HR data from status: {} H/s",
                            gui_api.lock().unwrap().sidechain_ehr
                        );
                    } else {
                        error!(
                            "P2Pool | PTY Getting data from status: Lines contains Your shares but no value found: {line}"
                        );
                    }
                }
                if contains_yourshare(&line) {
                    // update sidechain shares
                    if let Some(shares) = nb_current_shares(&line) {
                        debug!(
                            "P2Pool | PTY getting current shares data from status: {shares} share"
                        );
                        gui_api.lock().unwrap().sidechain_shares = shares;
                    } else {
                        error!(
                            "P2Pool | PTY Getting data from status: Lines contains Your shares but no value found: {line}"
                        );
                    }
                }
                if contains_window_nb_blocks(&line)
                    && let Some(nb_blocks) = pplns_window_nb_blocks(&line)
                {
                    gui_api.lock().unwrap().window_length_blocks = Some(nb_blocks);
                }
                if contains_end_status(&line) {
                    // end of status
                    status_output = false;
                    gui_api.lock().unwrap().status_command = false;
                }
                continue;
            }
            //			println!("{}", line); // For debugging.
            if line.contains("payout")
                && let Err(e) = gupax_p2pool_api.lock().unwrap().record_found_block(&line)
            {
                error!("P2Pool PTY GupaxP2poolApi | Write error: {e}");
            }
            if let Err(e) = writeln!(output_parse.lock().unwrap(), "{line}") {
                error!("P2Pool PTY Parse | Output error: {e}");
            }
            if let Err(e) = writeln!(output_pub.lock().unwrap(), "{line}") {
                error!("P2Pool PTY Pub | Output error: {e}");
            }
            shown += 1;
        }
    }
    //---------------------------------------------------------------------------------------------------- P2Pool specific
    #[cold]
    #[inline(never)]
    // Just sets some signals for the watchdog thread to pick up on.
    pub fn stop_p2pool(helper: &Arc<Mutex<Self>>) {
        info!("P2Pool | Attempting to stop...");
        Process::raise(&helper.lock().unwrap().p2pool, ProcessSignal::Stop);
    }

    #[cold]
    #[inline(never)]
    // The "restart frontend" to a "frontend" function.
    // Basically calls to kill the current p2pool, waits a little, then starts the below function in a a new thread, then exit.
    pub fn restart_p2pool(
        helper: &Arc<Mutex<Self>>,
        state: &P2pool,
        state_node: &Node,
        path: &Path,
        backup_hosts: BackupNodes,
        override_to_local_node: bool,
        crawler: &Arc<Mutex<Crawler>>,
    ) -> bool {
        info!("P2Pool | Attempting to restart...");
        let run = {
            let helper = helper.lock().unwrap();
            let mut process = helper.p2pool.lock().unwrap();
            process.drop_commands();
            if !Process::raise_held(&mut process, ProcessSignal::Restart) {
                info!("P2Pool | Restart ... already pending");
                return false;
            }
            process.runs
        };
        Self::start_p2pool_after(
            helper,
            run,
            state,
            state_node,
            path,
            backup_hosts,
            override_to_local_node,
            crawler,
        );
        true
    }

    // Starts P2Pool once its run [run] ended for a restart.
    #[allow(clippy::too_many_arguments)]
    fn start_p2pool_after(
        helper: &Arc<Mutex<Self>>,
        run: u32,
        state: &P2pool,
        state_node: &Node,
        path: &Path,
        backup_hosts: BackupNodes,
        override_to_local_node: bool,
        crawler: &Arc<Mutex<Crawler>>,
    ) {
        let helper = Arc::clone(helper);
        let state = state.clone();
        let state_node = state_node.clone();
        let path = path.to_path_buf();
        let crawler = crawler.clone();
        // This thread lives to wait, start p2pool then die.
        thread::spawn(move || {
            loop {
                let ready =
                    Self::restart_ready(&helper.lock().unwrap().p2pool.lock().unwrap(), run);
                match ready {
                    Some(true) => break,
                    Some(false) => {
                        info!("P2Pool | Restart ... cancelled");
                        return;
                    }
                    None => {
                        warn!("P2Pool | Want to restart but process is still alive, waiting...");
                        sleep!(1000);
                    }
                }
            }
            // Ok, process is not alive, start the new one!
            info!("P2Pool | Old process seems dead, starting new one!");
            Self::start_p2pool(
                &helper,
                &state,
                &state_node,
                &path,
                &backup_hosts,
                override_to_local_node,
                &crawler,
            );
            info!("P2Pool | Restart ... OK");
        });
    }

    // As [Process::restart_ready] for the restart of run [run], which another run replaces.
    fn restart_ready(p2pool: &Process, run: u32) -> Option<bool> {
        if p2pool.runs != run {
            Some(false)
        } else {
            p2pool.restart_ready()
        }
    }

    #[cold]
    #[inline(never)]
    // The "frontend" function that parses the arguments, and spawns either the [Simple] or [Advanced] P2Pool watchdog thread.
    pub fn start_p2pool(
        helper: &Arc<Mutex<Self>>,
        state: &P2pool,
        state_node: &Node,
        path: &Path,
        backup_hosts: &BackupNodes,
        override_to_local_node: bool,
        crawler: &Arc<Mutex<Crawler>>,
    ) {
        let path = path.to_path_buf();
        // start a spawn here directly
        thread::spawn(
            enc!((helper,  state, state_node, path, backup_hosts, crawler)  move || {
                Self::prestart_p2pool(
                    &helper,
                    &state,
                    &state_node,
                    &path,
                    &backup_hosts,
                    override_to_local_node,
                    &crawler,
                )
            }),
        );
    }
    // P2Pool counts as alive from its Middle state on, while its image gets filled after the wait
    // for the crawler.
    fn set_middle_p2pool(helper: &Arc<Mutex<Self>>, state: &P2pool, path: &Path) {
        let img = ImgP2pool {
            stratum_port: state.with_params_file(path).stratum_port(),
            ..ImgP2pool::new()
        };
        let helper = helper.lock().unwrap();
        *helper.img_p2pool.lock().unwrap() = img;
        helper.p2pool.lock().unwrap().drop_commands();
        helper.p2pool.lock().unwrap().state = ProcessState::Middle;
    }
    #[tokio::main]
    pub async fn prestart_p2pool(
        helper: &Arc<Mutex<Self>>,
        state: &P2pool,
        state_node: &Node,
        path: &Path,
        backup_hosts: &BackupNodes,
        override_to_local_node: bool,
        crawler: &Arc<Mutex<Crawler>>,
    ) {
        let run = {
            let helper = helper.lock().unwrap();
            let mut process = helper.p2pool.lock().unwrap();
            process.runs += 1;
            process.runs
        };
        Self::set_middle_p2pool(helper, state, path);

        let simple = state.submenu != SubmenuP2pool::Advanced;
        let mode = if simple {
            StartOptionsMode::Simple
        } else if !state.arguments.is_empty() {
            StartOptionsMode::Custom
        } else {
            StartOptionsMode::Advanced
        };
        // get the rpc and zmq port used when starting the node if it is alive, else use current settings of the Node.
        // If the Node is started with different ports that the one used in settings when P2Pool was started,
        // the user will need to restart p2pool
        let node_process = Arc::clone(&helper.lock().unwrap().node);
        let img_node = Arc::clone(&helper.lock().unwrap().img_node);
        // img_node must have been updated when the node process started.
        // If the node was started from gupax, it was from the state values.
        // If the node process detected a local node started without gupax, it will be from the detected nodes.
        let (local_node_rpc, local_node_zmq) = state_node.current_ports(
            node_process.lock().unwrap().is_alive(),
            &img_node.lock().unwrap(),
        );
        // With no remote node selected, P2Pool takes the first backup host given by the IP address of
        // another machine.
        // The crawler lists the nodes it found by the end of the wait, fastest first.
        let lacks_remote_node = !override_to_local_node && state.lacks_remote_node();
        if state.backup_host || lacks_remote_node {
            // we want to add backup host but the crawler is still running and did not add at least the minimum of number of fast node (including medium nodes);
            // So we wait for the crawling to either add a minimum amount of backup host or to finish.
            while crawler.lock().unwrap().crawling
                && backup_hosts.lock().unwrap().len() < state.crawl_settings.nb_nodes_fast.into()
            {
                // sleep 100ms
                sleep!(100);
            }
        }
        let mut state = state.clone();
        if lacks_remote_node {
            let crawled = (backup_hosts.lock().unwrap().iter())
                .filter_map(RemoteNode::from_host)
                .find(|node| !on_this_machine(node.ip));
            let Some(node) = crawled else {
                let helper = helper.lock().unwrap();
                crate::helper::started::<()>(
                    Err(std::io::Error::other("no remote node was found")),
                    &mut helper.p2pool.lock().unwrap(),
                    &mut helper.gui_api_p2pool.lock().unwrap().output,
                );
                return;
            };
            state.selected_remote_node = Some(node);
        }
        let state = &state;
        let mut backup_nodes = vec![];
        if state.backup_host {
            backup_nodes = backup_hosts.lock().unwrap().clone();
        }

        // Once the crawling is completed or at least a minimum remote nodes are added, we use them.
        let args = Self::build_p2pool_args(
            state,
            path,
            &backup_nodes,
            override_to_local_node,
            local_node_zmq,
            local_node_rpc,
            mode,
        );
        let read_args = Self::read_params_file(&args, path.parent().unwrap_or(path));
        let (api_path_local, api_path_network, api_path_pool, api_path_p2p) =
            Self::mutate_img_p2pool(state, helper, path, &read_args);

        // Print arguments & user settings to console
        crate::disk::print_dash(&format!(
            "P2Pool | Launch arguments: {args:#?} | Local API Path: {api_path_local:#?} | Network API Path: {api_path_network:#?} | Pool API Path: {api_path_pool:#?} | P2P API Path {api_path_p2p:#?}"
        ));

        // Spawn watchdog thread
        let process = Arc::clone(&helper.lock().unwrap().p2pool);
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_p2pool);
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_p2pool);
        let gupax_p2pool_api = Arc::clone(&helper.lock().unwrap().gupax_p2pool_api);
        let path = path.to_path_buf();
        let nodes = P2poolNodes::from_args(&read_args);
        let node_to_start_with = nodes.hosts[0].node.clone();
        gupax_p2pool_api.lock().unwrap().nodes = nodes;
        // thread to check if the button for switching to local node if it is synced to restart p2pool.
        // starting the thread even if the option is disabled allows to apply the change immediately in case it is enabled again without asking the user to restart p2pool.
        // Start this thread only if we don't already override to local node
        if !override_to_local_node {
            thread::spawn(
                enc!((helper, state, state_node, path, backup_hosts, crawler) move || {
                    Self::watch_switch_p2pool_to_local_node(
                        &helper,
                        &state,
                        &state_node,
                        &path,
                        backup_hosts,
                        &crawler,
                        run,
                    );
                }),
            );
        }

        thread::spawn(move || {
            Self::spawn_p2pool_watchdog(
                process,
                gui_api,
                pub_api,
                args,
                path,
                api_path_local,
                api_path_network,
                api_path_pool,
                api_path_p2p,
                gupax_p2pool_api,
                node_to_start_with,
            );
        });
    }
    // Takes in a 95-char Monero address, returns the first and last
    // 8 characters separated with dots like so: [4abcdefg...abcdefgh]
    pub fn head_tail_of_monero_address(address: &str) -> String {
        match (address.get(0..8), address.get(87..95)) {
            (Some(head), Some(tail)) => head.to_owned() + "..." + tail,
            _ => "???".to_string(),
        }
    }
    // [args], with the arguments of their --params-file, read from the directory of P2Pool [dir].
    pub fn read_params_file(args: &[String], dir: &Path) -> Vec<String> {
        Self::try_read_params_file(args, dir).unwrap_or_else(|e| {
            warn!("P2Pool | Reading --params-file ... FAIL ... {e}");
            args.to_vec()
        })
    }
    pub fn try_read_params_file(args: &[String], dir: &Path) -> std::io::Result<Vec<String>> {
        if let [option, file] = args
            && option == "--params-file"
        {
            return std::fs::read_to_string(dir.join(file)).map(|params| params_file_args(&params));
        }
        Ok(args.to_vec())
    }
    pub fn mutate_img_p2pool(
        state: &P2pool,
        helper: &Arc<Mutex<Self>>,
        path: &Path,
        args: &[String],
    ) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let mut api_path = path.to_path_buf();
        api_path.pop();
        let simple = state.submenu != SubmenuP2pool::Advanced;
        let (chain, address) = if simple {
            *helper.lock().unwrap().img_p2pool.lock().unwrap() = ImgP2pool {
                chain: P2poolChain::Nano.to_string(),
                address: Self::head_tail_of_monero_address(&state.address),
                out_peers: "10".to_string(),
                in_peers: "10".to_string(),
                stratum_port: P2POOL_PORT_DEFAULT,
            };
            (P2poolChain::Nano, state.address.clone())
        } else if !state.arguments.is_empty() {
            // This parses the input and attempts to fill out
            // the [ImgP2pool]... This is pretty bad code...
            let mut last = "";
            let (mut wallet, mut subaddress, mut stratum) = ("", "", None);
            let lock = helper.lock().unwrap();
            let mut p2pool_image = lock.img_p2pool.lock().unwrap();
            *p2pool_image = ImgP2pool::new();
            let mut chain = P2poolChain::Main;
            for arg in args.iter().map(String::as_str) {
                match arg {
                    "--mini" => chain = P2poolChain::Mini,
                    "--nano" => chain = P2poolChain::Nano,
                    _ => (),
                }
                match last {
                    // used for nano chain, Gupax will not recognize another custom chain
                    "--sidechain-config" => {
                        chain = P2poolChain::Nano;
                        p2pool_image.chain = chain.to_string();
                    }
                    "--wallet" => {
                        p2pool_image.address = Self::head_tail_of_monero_address(arg);
                        wallet = arg;
                    }
                    "--subaddress" => subaddress = arg,
                    "--out-peers" => p2pool_image.out_peers = arg.to_string(),
                    "--in-peers" => p2pool_image.in_peers = arg.to_string(),
                    "--data-api" => api_path = path.parent().unwrap_or(path).join(arg),
                    "--stratum" => stratum = Some(arg),
                    _ => (),
                }
                p2pool_image.chain = chain.to_string();
                let arg = if arg == "localhost" { "127.0.0.1" } else { arg };
                last = arg;
            }
            if let Some(stratum) = stratum {
                p2pool_image.stratum_port = stratum_port_of(stratum);
                if !accepts_localhost(stratum) {
                    warn!(
                        "P2Pool | No --stratum address accepts the miners started by Gupax, which connect to 127.0.0.1"
                    );
                }
            }
            // The wallet is missing when Gupax could not read the --params-file: use the address
            // set in Gupax.
            if wallet.is_empty() {
                wallet = state.address.as_str();
                p2pool_image.address = Self::head_tail_of_monero_address(wallet);
            }
            (chain, payout_sync::payout_address(wallet, subaddress))
        } else {
            *helper.lock().unwrap().img_p2pool.lock().unwrap() = ImgP2pool {
                chain: state.chain.to_string(),
                address: Self::head_tail_of_monero_address(&state.address),
                stratum_port: state.stratum_port,
                out_peers: state.out_peers.to_string(),
                in_peers: state.in_peers.to_string(),
            };
            let address = payout_sync::payout_address(&state.address, &state.subaddress);
            (state.chain.clone(), address)
        };
        // Sources of the payout sync.
        let gupax_p2pool_api = Arc::clone(&helper.lock().unwrap().gupax_p2pool_api);
        let mut api = gupax_p2pool_api.lock().unwrap();
        api.address = address;
        api.chain = chain;
        api.found_blocks = api_path.join(P2POOL_API_PATH_BLOCKS);
        let mut api_path_local = api_path.clone();
        let mut api_path_network = api_path.clone();
        let mut api_path_pool = api_path.clone();
        let mut api_path_p2p = api_path.clone();
        api_path_local.push(P2POOL_API_PATH_LOCAL);
        api_path_network.push(P2POOL_API_PATH_NETWORK);
        api_path_pool.push(P2POOL_API_PATH_POOL);
        api_path_p2p.push(P2POOL_API_PATH_P2P);
        (
            api_path_local,
            api_path_network,
            api_path_pool,
            api_path_p2p,
        )
    }
    #[cold]
    #[inline(never)]
    // Takes in some [State/P2pool] and parses it to build the actual command arguments.
    // Returns the [Vec] of actual arguments, and mutates the [ImgP2pool] for the main GUI thread
    // It returns a value... and mutates a deeply nested passed argument... this is some pretty bad code...
    pub fn build_p2pool_args(
        state: &P2pool,
        path: &Path,
        backup_hosts: &[PoolNode],
        override_to_local_node: bool,
        local_node_zmq_port: u16,
        local_node_rpc_port: u16,
        // Allows to provide a different mode without mutating the state
        mode: StartOptionsMode,
    ) -> Vec<String> {
        let mut args = Vec::with_capacity(500);
        let path = path.to_path_buf();
        let mut api_path = path;
        api_path.pop();

        // common Simple and Advanced args
        match mode {
            StartOptionsMode::Simple | StartOptionsMode::Advanced => {
                args.push("--wallet".to_string());
                args.push(state.address.clone()); // Wallet address
                args.push("--data-api".to_string());
                args.push(api_path.display().to_string()); // API Path
                args.push("--local-api".to_string()); // Enable API
                args.push("--no-color".to_string()); // Remove color escape sequences
                args.push("--light-mode".to_string()); // Assume user is not using P2Pool to mine.
            }
            StartOptionsMode::Custom => {}
        }
        // Specific args
        match mode {
            StartOptionsMode::Simple => {
                args.push("--nano".to_string());
                let local_node = state.local_node || override_to_local_node;
                if local_node {
                    // use the local node
                    // Build the p2pool argument
                    args.push("--host".to_string());
                    args.push("127.0.0.1".to_string());
                    args.push("--rpc-port".to_string());
                    args.push(local_node_rpc_port.to_string());
                    args.push("--zmq-port".to_string());
                    args.push(local_node_zmq_port.to_string());
                } else if let Some(remote_node) = &state.selected_remote_node {
                    // Do we want to show the args if there's no selected remote ?
                    args.push("--host".to_string());
                    args.push(remote_node.ip.to_canonical().to_string());
                    args.push("--rpc-port".to_string());
                    args.push(remote_node.rpc.to_string());
                    args.push("--zmq-port".to_string());
                    args.push(remote_node.zmq.to_string());
                }

                if state.backup_host {
                    let rpc = local_node_rpc_port.to_string();
                    let zmq = local_node_zmq_port.to_string();
                    let local = ("127.0.0.1".into(), rpc.as_str(), zmq.as_str());
                    for node in backup_hosts.iter() {
                        // Add the backup node only if it's not the node given above, because it would had already been added
                        let given = if local_node {
                            let host = (p2pool_host(node.ip()), node.port(), node.custom());
                            // Another node can listen on an IPv6 loopback address.
                            same_host(&local, &host)
                        } else {
                            (state.selected_remote_node.as_ref()).is_some_and(|s| s == node)
                        };
                        if !given {
                            args.push("--host".to_string());
                            args.push(p2pool_host(node.ip()).to_string());
                            args.push("--rpc-port".to_string());
                            args.push(node.port().to_string());
                            args.push("--zmq-port".to_string());
                            args.push(node.custom().to_string()); // ZMQ PORT
                        }
                    }
                }
            }
            StartOptionsMode::Advanced => {
                match state.chain {
                    P2poolChain::Main => {}
                    P2poolChain::Mini => args.push("--mini".to_string()),
                    P2poolChain::Nano => args.push("--nano".to_string()),
                }
                // build the argument
                let ip = p2pool_host(&state.ip);
                args.push("--loglevel".to_string());
                args.push(state.log_level.to_string()); // Log Level
                args.push("--out-peers".to_string());
                args.push(state.out_peers.to_string()); // Out Peers
                args.push("--in-peers".to_string());
                args.push(state.in_peers.to_string()); // In Peers            }
                // P2Pool pays the subaddress, which must belong to the wallet given with --wallet.
                if payout_sync::subaddress_ok(&state.subaddress) {
                    args.push("--subaddress".to_string());
                    args.push(state.subaddress.clone());
                }
                args.push("--host".to_string());
                args.push(ip.to_string()); // IP
                args.push("--rpc-port".to_string());
                args.push(state.rpc.to_string()); // RPC
                args.push("--zmq-port".to_string());
                args.push(state.zmq.to_string()); // ZMQ
                args.push("--stratum".to_string());
                // The addresses P2Pool listens on by default.
                let port = state.stratum_port;
                args.push(format!("[::]:{port},0.0.0.0:{port}"));

                // Add backup hosts
                if state.backup_host {
                    let mut hosts = vec![(ip, state.rpc.as_str(), state.zmq.as_str())];
                    for node in backup_hosts.iter() {
                        let host = (p2pool_host(node.ip()), node.port(), node.custom());
                        // A node written in two forms is given once.
                        if !hosts.iter().any(|given| same_host(given, &host)) {
                            args.push("--host".to_string());
                            args.push(host.0.to_string());
                            args.push("--rpc-port".to_string());
                            args.push(node.port().to_string());
                            args.push("--zmq-port".to_string());
                            args.push(node.custom().to_string());
                            hosts.push(host);
                        }
                    }
                }
            }
            StartOptionsMode::Custom => {
                for arg in state.arguments.split_whitespace() {
                    let arg = if arg == "localhost" { "127.0.0.1" } else { arg };
                    args.push(arg.to_string());
                }
            }
        }
        args
    }

    #[cold]
    #[inline(never)]
    // The P2Pool watchdog. Spawns 1 OS thread for reading a PTY (STDOUT+STDERR), and combines the [Child] with a PTY so STDIN actually works.
    // or if P2Pool simple is false and extern is true, only prints data from stratum api.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::await_holding_lock)]
    #[tokio::main]
    async fn spawn_p2pool_watchdog(
        process: Arc<Mutex<Process>>,
        gui_api: Arc<Mutex<PubP2poolApi>>,
        pub_api: Arc<Mutex<PubP2poolApi>>,
        args: Vec<String>,
        path: std::path::PathBuf,
        api_path_local: std::path::PathBuf,
        api_path_network: std::path::PathBuf,
        api_path_pool: std::path::PathBuf,
        api_path_p2p: std::path::PathBuf,
        gupax_p2pool_api: Arc<Mutex<GupaxP2poolApi>>,
        node: NodeString,
    ) {
        process.lock().unwrap().clear_output();
        // 1a. Create PTY
        let mut cmd = Command::new(&path);
        #[cfg(target_os = "windows")]
        use std::os::windows::process::CommandExt;
        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000);

        cmd.args(args);
        cmd.env("NO_COLOR", "true");
        crate::helper::run_in_folder_of(&mut cmd, &path);
        // 1c. Create child
        debug!("P2Pool | Creating child...");
        let Some((mut child_pty, stdin_writer, stdout_reader)) = crate::helper::started(
            crate::helper::spawn_piped(cmd),
            &mut process.lock().unwrap(),
            &mut gui_api.lock().unwrap().output,
        ) else {
            return;
        };
        // P2Pool runs on once its pipes are closed.
        let stdin_writer = crate::helper::end_with_gupax(&child_pty, stdin_writer);

        // 2. Set process state
        debug!("P2Pool | Setting process state...");
        let mut lock = process.lock().unwrap();
        lock.state = ProcessState::Syncing;
        lock.reset_signal_on_start();
        lock.start = Instant::now();
        let mut stdin: Box<dyn IoWrite + Send> = Box::new(stdin_writer);
        drop(lock);

        // 3. Spawn PTY read thread
        debug!("P2Pool | Spawning PTY read thread...");
        let output_parse = Arc::clone(&process.lock().unwrap().output_parse);
        let output_pub = Arc::clone(&process.lock().unwrap().output_pub);
        let gupax_p2pool_api_c = Arc::clone(&gupax_p2pool_api);
        let p2pool_api_c = Arc::clone(&gui_api);
        let (stdout, output_end) = crate::helper::output(Box::new(stdout_reader));
        thread::spawn(move || {
            Self::read_pty_p2pool(
                output_parse,
                output_pub,
                stdout,
                gupax_p2pool_api_c,
                p2pool_api_c,
            );
        });
        let output_parse = Arc::clone(&process.lock().unwrap().output_parse);
        let output_pub = Arc::clone(&process.lock().unwrap().output_pub);

        debug!("P2Pool | Cleaning old [local] API files...");
        // Attempt to remove stale API file
        match std::fs::remove_file(&api_path_local) {
            Ok(_) => info!("P2Pool | Attempting to remove stale API file ... OK"),
            Err(e) => warn!("P2Pool | Attempting to remove stale API file ... FAIL ... {e}"),
        }
        // Attempt to create a default empty one.
        use std::io::Write;
        if std::fs::File::create(&api_path_local).is_ok() {
            let text = r#"{"hashrate_15m":0,"hashrate_1h":0,"hashrate_24h":0,"shares_found":0,"average_effort":0.0,"current_effort":0.0,"connections":0}"#;
            match std::fs::write(&api_path_local, text) {
                Ok(_) => info!("P2Pool | Creating default empty API file ... OK"),
                Err(e) => warn!("P2Pool | Creating default empty API file ... FAIL ... {e}"),
            }
        }
        debug!("P2Pool | Cleaning old [p2p] API files...");
        // Attempt to remove stale API file
        match std::fs::remove_file(&api_path_p2p) {
            Ok(_) => info!("P2Pool | Attempting to remove stale API file ... OK"),
            Err(e) => warn!("P2Pool | Attempting to remove stale API file ... FAIL ... {e}"),
        }
        // Attempt to create a default empty one.
        if std::fs::File::create(&api_path_p2p).is_ok() {
            let text = r#"{"connections":0,"incoming_connections":0,"peer_list_size":0,"peers":[],"uptime":0}"#;
            match std::fs::write(&api_path_p2p, text) {
                Ok(_) => info!("P2Pool | Creating default empty API file ... OK"),
                Err(e) => warn!("P2Pool | Creating default empty API file ... FAIL ... {e}"),
            }
        }
        let start = process.lock().unwrap().start;

        // Reset stats before loop, except action parameters without a need for saving to state.
        reset_data_p2pool(&pub_api, &gui_api);

        // Set the node used so that Stats can fetch it.
        // It will be updated with the output console of P2Pool while the process is still running
        gui_api.lock().unwrap().current_node = Some(node);

        // 4. Loop as watchdog
        let mut first_loop = true;
        let mut last_p2pool_request = tokio::time::Instant::now();
        let mut last_status_request = tokio::time::Instant::now();

        info!("P2Pool | Entering watchdog mode... woof!");
        loop {
            // Set timer
            let now = Instant::now();
            debug!("P2Pool Watchdog | ----------- Start of loop -----------");
            let alive;
            {
                gui_api.lock().unwrap().tick = (last_p2pool_request.elapsed().as_secs() % 60) as u8;
                // Check if the process is secretly died without us knowing :)
                if check_died(
                    &mut child_pty,
                    &output_end,
                    &process,
                    &start,
                    &gui_api,
                    &pub_api,
                ) {
                    break;
                }

                // Check SIGNAL
                if signal_end(
                    &process,
                    Some(&mut child_pty),
                    &output_end,
                    &start,
                    &gui_api,
                    &pub_api,
                ) {
                    break;
                }
                // check that if prefer local node is true and local node is alived and p2pool was not started with local node

                // Check vector of user input
                check_user_input(&process, &mut stdin);
                // Check if logs need resetting
                debug!("P2Pool Watchdog | Attempting GUI log reset check");
                let mut lock = gui_api.lock().unwrap();
                Self::check_reset_gui_output(&mut lock.output, ProcessName::P2pool);
                drop(lock);

                // Always update from output
                debug!("P2Pool Watchdog | Starting [update_from_output()]");
                let mut process_lock = process.lock().unwrap();
                let mut pub_api_lock = pub_api.lock().unwrap();

                // if zmq fails were detected, we should increment the timer
                if let Some(timer) = &mut pub_api_lock.fails_zmq_since {
                    *timer += 1;
                }
                // after 5 seconds without being reset to 0, set to none.
                if pub_api_lock.fails_zmq_since.is_some_and(|t| t == 5) {
                    info!("P2Pool Watchdog | 5 seconds since a ZMQ failure was seen");
                    pub_api_lock.fails_zmq_since = None;
                }
                PubP2poolApi::update_from_output(
                    &mut pub_api_lock,
                    &output_parse,
                    &output_pub,
                    start.elapsed(),
                );

                // Read [local] API
                debug!("P2Pool Watchdog | Attempting [local] API file read");
                if let Ok(string) = Self::path_to_string(&api_path_local, ProcessName::P2pool) {
                    // Deserialize
                    if let Ok(local_api) = PrivP2poolLocalApi::from_str(&string) {
                        // Update the structs.
                        PubP2poolApi::update_from_local(&mut pub_api_lock, local_api);
                    }
                }
                // Read [p2p] API
                // allows to know if p2p is synced and connected to a Node.
                debug!("P2Pool Watchdog | Attempting [p2p] API file read");
                if let Ok(string) = Self::path_to_string(&api_path_p2p, ProcessName::P2pool) {
                    // Deserialize
                    if let Ok(p2p_api) = PrivP2PoolP2PApi::from_str(&string) {
                        // Update the structs.
                        PubP2poolApi::update_from_p2p(&mut pub_api_lock, p2p_api);
                    }
                }

                // check if state must be changed based on local and p2p API
                pub_api_lock.update_state(&mut process_lock);
                alive = process_lock.state == ProcessState::Alive;

                debug!("P2Pool Watchdog | Attempting [network] & [pool] API file read");
                if let (Ok(network_api), Ok(pool_api)) = (
                    Self::path_to_string(&api_path_network, ProcessName::P2pool),
                    Self::path_to_string(&api_path_pool, ProcessName::P2pool),
                ) && let (Ok(network_api), Ok(pool_api)) = (
                    PrivP2poolNetworkApi::from_str(&network_api),
                    PrivP2poolPoolApi::from_str(&pool_api),
                ) {
                    PubP2poolApi::update_from_network_pool(
                        &mut pub_api_lock,
                        network_api,
                        pool_api,
                    );
                    last_p2pool_request = tokio::time::Instant::now();
                }

                let last_status_request_expired =
                    last_status_request.elapsed() >= Duration::from_secs(60);
                if (last_status_request_expired || first_loop)
                    && process_lock.state == ProcessState::Alive
                {
                    gui_api.lock().unwrap().status_command = true;

                    debug!("P2Pool Watchdog | Reading status output of p2pool node");
                    #[cfg(target_os = "windows")]
                    if let Err(e) = write!(stdin, "status\r\n") {
                        error!("P2Pool Watchdog | STDIN error: {e}");
                    }
                    #[cfg(target_family = "unix")]
                    if let Err(e) = writeln!(stdin, "status") {
                        error!("P2Pool Watchdog | STDIN error: {e}");
                    }
                    // Flush.
                    if let Err(e) = stdin.flush() {
                        error!("P2Pool Watchdog | STDIN flush error: {e}");
                    }
                    last_status_request = tokio::time::Instant::now();
                }

                // Sleep (only if 900ms hasn't passed)
                if first_loop {
                    first_loop = false;
                }
            } // end of scope to drop lock
            // Sync the payouts while P2Pool is connected to a synced node.
            if alive {
                let mut api = gupax_p2pool_api.lock().unwrap();
                if api.next_sync.is_none_or(|next| next <= Instant::now()) {
                    payout_sync::start(&mut api, &gupax_p2pool_api);
                }
            }
            sleep_end_loop(now, ProcessName::P2pool.log_name()).await;
        }

        // 5. If loop broke, we must be done here.
        // A payout sync runs only while P2Pool runs, and resumes once P2Pool starts again.
        let mut api = gupax_p2pool_api.lock().unwrap();
        if api.syncing {
            api.next_sync = None;
        }
        api.stop_sync = true;
        drop(api);
        info!("P2Pool Watchdog | Watchdog thread exiting... Goodbye!");
    }
    #[tokio::main]
    #[allow(clippy::await_holding_lock)]
    async fn watch_switch_p2pool_to_local_node(
        helper: &Arc<Mutex<Helper>>,
        state: &P2pool,
        state_node: &Node,
        path_p2pool: &Path,
        backup_hosts: BackupNodes,
        crawler: &Arc<Mutex<Crawler>>,
        run: u32,
    ) {
        let start = Instant::now();
        // check every seconds
        loop {
            let helper_lock = helper.lock().unwrap();
            let node_process = helper_lock.node.lock().unwrap();
            let mut process = helper_lock.p2pool.lock().unwrap();
            let gui_api = helper_lock.gui_api_p2pool.lock().unwrap();
            // A later run can start between two checks.
            if process.runs != run || !process.is_alive() {
                break;
            }
            // do not try to restart immediately after a first start, or else the two start will be in conflict.
            if start.elapsed() >= Duration::from_secs(10)
                && Self::switch_to_local_node(state, &gui_api, &node_process, &mut process)
            {
                drop(gui_api);
                drop(process);
                drop(node_process);
                drop(helper_lock);
                Helper::start_p2pool_after(
                    helper,
                    run,
                    state,
                    state_node,
                    path_p2pool,
                    backup_hosts,
                    true,
                    crawler,
                );
                break;
            }
            drop(gui_api);
            drop(process);
            drop(node_process);
            drop(helper_lock);
            sleep(Duration::from_secs(1)).await;
        }
    }
    // The check and the Restart share one lock: a Restart replaces the signal raised before it.
    fn switch_to_local_node(
        state: &P2pool,
        gui_api: &PubP2poolApi,
        node: &Process,
        p2pool: &mut Process,
    ) -> bool {
        let switches = gui_api.prefer_local_node
            && state.submenu != SubmenuP2pool::Advanced
            && !state.local_node
            && node.state == ProcessState::Alive
            && p2pool.is_alive()
            // The spawn of a starting P2Pool clears its signal.
            && !p2pool.is_starting()
            // A pending Stop or Restart already ends the run.
            && p2pool.signal == ProcessSignal::None;
        if switches {
            info!("P2Pool | Attempting to restart...");
            Process::raise_held(p2pool, ProcessSignal::Restart);
        }
        switches
    }
}
//---------------------------------------------------------------------------------------------------- [P2poolNodes]
// Monero nodes in the arguments of P2Pool.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct P2poolNodes {
    pub hosts: Vec<P2poolHost>, // In the order P2Pool connects to them
    pub socks5: String,         // Proxy of P2Pool
}

#[derive(Debug, Clone, PartialEq)]
pub struct P2poolHost {
    pub node: NodeString,
    pub rpc_login: String, // user:password of the RPC
    pub rpc_ssl: bool,     // Does the RPC use TLS?
}

impl Default for P2poolHost {
    // Defaults of P2Pool.
    fn default() -> Self {
        Self {
            node: NodeString {
                ip: "127.0.0.1".to_string(),
                rpc: NODE_RPC_PORT_DEFAULT.to_string(),
                zmq: NODE_ZMQ_PORT_DEFAULT.to_string(),
            },
            rpc_login: String::new(),
            rpc_ssl: false,
        }
    }
}

impl P2poolNodes {
    pub fn from_args(args: &[String]) -> Self {
        let mut nodes = Self::default();
        // P2Pool applies the host options to its last host, created by the first of them.
        let mut host: Option<P2poolHost> = None;
        for (i, arg) in args.iter().enumerate() {
            let value = args.get(i + 1).filter(|value| !value.starts_with("--"));
            match (arg.as_str(), value.cloned()) {
                ("--host", Some(ip)) => {
                    // A new host keeps the ports of the previous one.
                    let node = NodeString {
                        ip,
                        ..host.clone().unwrap_or_default().node
                    };
                    let new = P2poolHost {
                        node,
                        ..Default::default()
                    };
                    nodes.hosts.extend(host.replace(new));
                }
                ("--rpc-port", Some(port)) => host.get_or_insert_default().node.rpc = port,
                ("--zmq-port", Some(port)) => host.get_or_insert_default().node.zmq = port,
                ("--rpc-login", Some(login)) => host.get_or_insert_default().rpc_login = login,
                ("--rpc-ssl", _) => host.get_or_insert_default().rpc_ssl = true,
                ("--rpc-ssl-fingerprint", Some(_)) => {
                    host.get_or_insert_default();
                }
                ("--socks5", Some(proxy)) => nodes.socks5 = proxy,
                _ => (),
            }
        }
        nodes.hosts.push(host.unwrap_or_default());
        nodes
    }
}

// Arguments of the --params-file [params] of P2Pool, read like P2Pool does: each line holds a
// name and its values. Spaces, tabs or "=" come before a value, a space ends it, and "#" starts a
// comment.
fn params_file_args(params: &str) -> Vec<String> {
    #[derive(Clone, Copy)]
    enum Read {
        BeforeName,
        Name,
        AfterName,
        Value,
        QuotedValue,
        Escaped,
        Comment,
    }
    let mut args: Vec<String> = Vec::new();
    for line in params.lines() {
        let mut read = Read::BeforeName;
        for c in line.chars() {
            read = match (read, c) {
                (Read::Comment, _) => Read::Comment,
                (Read::BeforeName | Read::Name | Read::AfterName | Read::Value, '#') => {
                    Read::Comment
                }
                (Read::BeforeName, c) if c.is_ascii_alphabetic() => {
                    args.push(format!("--{c}"));
                    Read::Name
                }
                (Read::BeforeName, _) => Read::BeforeName,
                (Read::Name, c) if !c.is_ascii_alphanumeric() && c != '-' => Read::AfterName,
                (Read::AfterName, ' ' | '\t' | '=') => Read::AfterName,
                (Read::AfterName, '"') => {
                    args.push(String::new());
                    Read::QuotedValue
                }
                (Read::AfterName, c) => {
                    args.push(c.to_string());
                    Read::Value
                }
                (Read::Value, ' ') | (Read::QuotedValue, '"') => Read::AfterName,
                (Read::QuotedValue, '\\') => Read::Escaped,
                (Read::Name | Read::Value | Read::QuotedValue | Read::Escaped, c) => {
                    if let Some(arg) = args.last_mut() {
                        arg.push(c);
                    }
                    match read {
                        Read::Escaped => Read::QuotedValue,
                        read => read,
                    }
                }
            };
        }
    }
    args
}
// IPs and ports of the addresses P2Pool keeps in the --stratum list [addresses]. P2Pool reads a
// port from its leading digits after spaces and one "+", and skips an address without a port in
// 1..=65535.
fn stratum_addresses(addresses: &str) -> impl Iterator<Item = (&str, u16)> {
    addresses.split(',').filter_map(|address| {
        let (ip, port) = address.rsplit_once(':')?;
        let port = port.trim_start();
        let port = port.strip_prefix('+').unwrap_or(port);
        let end = port
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(port.len());
        let port = port[..end].parse().ok().filter(|&port| port != 0)?;
        Some((ip, port))
    })
}
// P2Pool listens on the port of the first address it keeps, and fails on another port.
pub fn stratum_port_of(addresses: &str) -> u16 {
    stratum_addresses(addresses)
        .next()
        .map_or(P2POOL_PORT_DEFAULT, |(_, port)| port)
}
// The miners Gupax starts connect to 127.0.0.1. P2Pool binds an IPv6 address for IPv6 only.
fn accepts_localhost(addresses: &str) -> bool {
    let port = stratum_port_of(addresses);
    stratum_addresses(addresses)
        .any(|address| address == ("0.0.0.0", port) || address == ("127.0.0.1", port))
}
// P2Pool takes an IPv6 address without brackets. An unspecified address becomes the one that
// [rpc_host] of the Node asks.
pub fn p2pool_host(ip: &str) -> Cow<'_, str> {
    let ip = localhost_ip(ip);
    let ip = (ip.strip_prefix('['))
        .and_then(|ip| ip.strip_suffix(']'))
        .unwrap_or(ip);
    match ip.parse().map(|addr: IpAddr| addr.to_canonical()) {
        Ok(IpAddr::V6(Ipv6Addr::UNSPECIFIED)) if cfg!(windows) => "::1".into(),
        Ok(IpAddr::V4(Ipv4Addr::UNSPECIFIED) | IpAddr::V6(Ipv6Addr::UNSPECIFIED)) => {
            "127.0.0.1".into()
        }
        Ok(ipv4 @ IpAddr::V4(_)) if ip.contains(':') => ipv4.to_string().into(),
        _ => ip.into(),
    }
}
fn same_host(a: &(Cow<str>, &str, &str), b: &(Cow<str>, &str, &str)) -> bool {
    fn same<T: PartialEq, E>(a: &str, b: &str, read: fn(&str) -> Result<T, E>) -> bool {
        match (read(a), read(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => a.eq_ignore_ascii_case(b),
        }
    }
    let ip = str::parse::<IpAddr>;
    let port = str::parse::<u16>;
    same(&a.0, &b.0, ip) && same(a.1, b.1, port) && same(a.2, b.2, port)
}
//---------------------------------------------------------------------------------------------------- [ImgP2pool]
// A static "image" of data that P2Pool started with.
// This is just a snapshot of the user data when they initially started P2Pool.
// Created by [start_p2pool()] and return to the main GUI thread where it will store it.
// No need for an [Arc<Mutex>] since the Helper thread doesn't need this information.
#[derive(Debug, Clone)]
pub struct ImgP2pool {
    pub chain: String,     // Did the user start on the mini-chain?
    pub address: String, // What address is the current p2pool paying out to? (This gets shortened to [4xxxxx...xxxxxx])
    pub out_peers: String, // How many out-peers?
    pub in_peers: String, // How many in-peers?
    pub stratum_port: u16, // on which port p2pool is listening for stratum connections
}

impl Default for ImgP2pool {
    fn default() -> Self {
        Self::new()
    }
}

impl ImgP2pool {
    pub fn new() -> Self {
        Self {
            chain: String::from("???"),
            address: String::from("???"),
            out_peers: String::from("???"),
            in_peers: String::from("???"),
            stratum_port: P2POOL_PORT_DEFAULT,
        }
    }
}

//---------------------------------------------------------------------------------------------------- Public P2Pool API
// Helper/GUI threads both have a copy of this, Helper updates
// the GUI's version on a 1-second interval from the private data.
#[derive(Debug, Clone, PartialEq)]
pub struct PubP2poolApi {
    // Output
    pub output: String,
    // Uptime
    pub uptime: HumanTime,
    // These are manually parsed from the STDOUT.
    pub payouts: u128,
    pub payouts_hour: f64,
    pub payouts_day: f64,
    pub payouts_month: f64,
    pub xmr: f64,
    pub xmr_hour: f64,
    pub xmr_day: f64,
    pub xmr_month: f64,
    // Local API
    pub hashrate: String,
    pub hashrate_15m: u64,
    pub hashrate_1h: u64,
    pub hashrate_24h: u64,
    pub shares_found: Option<u64>,
    pub average_effort: HumanNumber,
    pub current_effort: HumanNumber,
    pub connections: HumanNumber,
    // The API needs a raw ints to go off of and
    // there's not a good way to access it without doing weird
    // [Arc<Mutex>] shenanigans, so some raw ints are stored here.
    pub user_p2pool_hashrate_u64: u64,
    pub p2pool_difficulty_u64: u64,
    pub monero_difficulty_u64: u64,
    pub p2pool_hashrate_u64: u64,
    pub monero_hashrate_u64: u64,
    // Tick. Every loop this gets incremented.
    // At 60, it indicated we should read the below API files.
    pub tick: u8,
    // Network API
    pub monero_difficulty: HumanNumber, // e.g: [15,000,000]
    pub monero_hashrate: HumanNumber,   // e.g: [1.000 GH/s]
    pub hash: String,                   // Current block hash
    pub height: u32,
    pub reward: AtomicUnit,
    // Pool API
    pub p2pool_difficulty: HumanNumber,
    pub p2pool_hashrate: HumanNumber,
    pub miners: HumanNumber, // Current amount of miners on P2Pool sidechain
    // Mean (calculated in functions, not serialized)
    pub solo_block_mean: HumanTime, // Time it would take the user to find a solo block
    pub p2pool_block_mean: HumanTime, // Time it takes the P2Pool sidechain to find a block
    pub p2pool_share_mean: HumanTime, // Time it would take the user to find a P2Pool share
    // Percent
    pub p2pool_percent: HumanNumber, // Percentage of P2Pool hashrate capture of overall Monero hashrate.
    pub user_p2pool_percent: HumanNumber, // How much percent the user's hashrate accounts for in P2Pool.
    pub user_monero_percent: HumanNumber, // How much percent the user's hashrate accounts for in all of Monero hashrate.
    // from status
    pub sidechain_shares: u32,
    pub sidechain_ehr: f32,
    pub sidechain_height: u32,
    pub fails_zmq_since: Option<u32>,
    // from local/p2p
    pub p2p_connected: u32,
    pub node_connected: bool,
    pub prefer_local_node: bool,
    pub current_node: Option<NodeString>,
    pub window_length_blocks: Option<u64>,
    pub status_command: bool,
}

impl Default for PubP2poolApi {
    fn default() -> Self {
        Self::new()
    }
}

impl PubP2poolApi {
    pub fn new() -> Self {
        Self {
            output: String::new(),
            uptime: HumanTime::new(),
            payouts: 0,
            payouts_hour: 0.0,
            payouts_day: 0.0,
            payouts_month: 0.0,
            xmr: 0.0,
            xmr_hour: 0.0,
            xmr_day: 0.0,
            xmr_month: 0.0,
            hashrate: HumanNumber::from_hashrate(&[None, None, None]).to_string(),
            hashrate_15m: 0,
            hashrate_1h: 0,
            hashrate_24h: 0,
            shares_found: None,
            average_effort: HumanNumber::unknown(),
            current_effort: HumanNumber::unknown(),
            connections: HumanNumber::unknown(),
            tick: 0,
            user_p2pool_hashrate_u64: 0,
            p2pool_difficulty_u64: 0,
            monero_difficulty_u64: 0,
            p2pool_hashrate_u64: 0,
            monero_hashrate_u64: 0,
            monero_difficulty: HumanNumber::unknown(),
            monero_hashrate: HumanNumber::unknown(),
            hash: String::from("???"),
            height: 0,
            reward: AtomicUnit::new(),
            p2pool_difficulty: HumanNumber::unknown(),
            p2pool_hashrate: HumanNumber::unknown(),
            miners: HumanNumber::unknown(),
            solo_block_mean: HumanTime::new(),
            p2pool_block_mean: HumanTime::new(),
            p2pool_share_mean: HumanTime::new(),
            p2pool_percent: HumanNumber::unknown(),
            user_p2pool_percent: HumanNumber::unknown(),
            user_monero_percent: HumanNumber::unknown(),
            sidechain_shares: 0,
            sidechain_ehr: 0.0,
            sidechain_height: 0,
            p2p_connected: 0,
            node_connected: false,
            prefer_local_node: true,
            fails_zmq_since: None,
            current_node: None,
            window_length_blocks: None,
            status_command: false,
        }
    }

    #[inline]
    // The issue with just doing [gui_api = pub_api] is that values get overwritten.
    // This doesn't matter for any of the values EXCEPT for the output, so we must
    // manually append it instead of overwriting.
    // This is used in the "helper" thread.
    pub(super) fn combine_gui_pub_api(gui_api: &mut Self, pub_api: &mut Self) {
        let mut output = std::mem::take(&mut gui_api.output);
        let buf = std::mem::take(&mut pub_api.output);
        if !buf.is_empty() {
            output.push_str(&buf);
        }
        *gui_api = Self {
            output,
            tick: std::mem::take(&mut gui_api.tick),
            sidechain_shares: std::mem::take(&mut gui_api.sidechain_shares),
            sidechain_ehr: std::mem::take(&mut gui_api.sidechain_ehr),
            prefer_local_node: std::mem::take(&mut gui_api.prefer_local_node),
            current_node: std::mem::take(&mut gui_api.current_node),
            window_length_blocks: std::mem::take(&mut gui_api.window_length_blocks),
            status_command: std::mem::take(&mut gui_api.status_command),
            ..pub_api.clone()
        };
    }

    #[inline]
    // Essentially greps the output for [x.xxxxxxxxxxxx XMR] where x = a number.
    // It sums each match and counts along the way, handling an error by not adding and printing to console.
    fn calc_payouts_and_xmr(output: &str) -> (u128 /* payout count */, f64 /* total xmr */) {
        let iter = P2POOL_REGEX.payout.find_iter(output);
        let mut sum: f64 = 0.0;
        let mut count: u128 = 0;
        for i in iter {
            if let Some(word) = P2POOL_REGEX.payout_float.find(i.as_str()) {
                match word.as_str().parse::<f64>() {
                    Ok(num) => {
                        sum += num;
                        count += 1;
                    }
                    Err(e) => error!("P2Pool | Total XMR sum calculation error: [{e}]"),
                }
            }
        }
        (count, sum)
    }

    // Mutate "watchdog"'s [PubP2poolApi] with data the process output.
    pub(super) fn update_from_output(
        public: &mut Self,
        output_parse: &Arc<Mutex<String>>,
        output_pub: &Arc<Mutex<String>>,
        elapsed: std::time::Duration,
    ) {
        // 1. Take the process's current output buffer and combine it with Pub (if not empty)
        let mut output_pub = output_pub.lock().unwrap();
        if !output_pub.is_empty() {
            public.output.push_str(&std::mem::take(&mut *output_pub));
        }

        drop(output_pub);
        // 2. Parse the full STDOUT
        let mut output_parse = output_parse.lock().unwrap();
        let (payouts_new, xmr_new) = Self::calc_payouts_and_xmr(&output_parse);
        // if the node is offline, p2pool can not function properly. Requires at least p2pool log level 1
        // if log level 0, it will take 2 minutes to detect that the node is offline.
        if contains_zmq_failure(&output_parse) {
            warn!("P2Pool Watchdog | a ZMQ failure was seen, check connection to Node");
            public.fails_zmq_since = Some(0);
        }

        // 3. Throw away [output_parse]
        output_parse.clear();
        drop(output_parse);
        // 4. Add to current values
        let (payouts, xmr) = (public.payouts + payouts_new, public.xmr + xmr_new);

        // 5. Calculate hour/day/month given elapsed time
        let elapsed_as_secs_f64 = elapsed.as_secs_f64();
        // Payouts
        let per_sec = (payouts as f64) / elapsed_as_secs_f64;
        let payouts_hour = (per_sec * 60.0) * 60.0;
        let payouts_day = payouts_hour * 24.0;
        let payouts_month = payouts_day * 30.0;
        // Total XMR
        let per_sec = xmr / elapsed_as_secs_f64;
        let xmr_hour = (per_sec * 60.0) * 60.0;
        let xmr_day = xmr_hour * 24.0;
        let xmr_month = xmr_day * 30.0;

        if payouts_new != 0 {
            debug!("P2Pool Watchdog | New [Payout] found in output ... {payouts_new}");
            debug!("P2Pool Watchdog | Total [Payout] should be ... {payouts}");
            debug!(
                "P2Pool Watchdog | Correct [Payout per] should be ... [{payouts_hour}/hour, {payouts_day}/day, {payouts_month}/month]"
            );
        }
        if xmr_new != 0.0 {
            debug!("P2Pool Watchdog | New [XMR mined] found in output ... {xmr_new}");
            debug!("P2Pool Watchdog | Total [XMR mined] should be ... {xmr}");
            debug!(
                "P2Pool Watchdog | Correct [XMR mined per] should be ... [{xmr_hour}/hour, {xmr_day}/day, {xmr_month}/month]"
            );
        }

        // 6. Mutate the struct with the new info
        *public = Self {
            uptime: HumanTime::into_human(elapsed),
            payouts,
            xmr,
            payouts_hour,
            payouts_day,
            payouts_month,
            xmr_hour,
            xmr_day,
            xmr_month,
            ..std::mem::take(public)
        };
    }

    // Mutate [PubP2poolApi] with data from a [PrivP2poolLocalApi] and the process output.
    pub(super) fn update_from_local(public: &mut Self, local: PrivP2poolLocalApi) {
        *public = Self {
            hashrate: HumanNumber::from_hashrate(&[
                Some(local.hashrate_15m),
                Some(local.hashrate_1h),
                Some(local.hashrate_24h),
            ])
            .to_string(),
            hashrate_15m: local.hashrate_15m,
            hashrate_1h: local.hashrate_1h,
            hashrate_24h: local.hashrate_24h,
            shares_found: Some(local.shares_found),
            average_effort: HumanNumber::to_percent(local.average_effort),
            current_effort: HumanNumber::to_percent(local.current_effort),
            connections: HumanNumber::from_u32(local.connections),
            user_p2pool_hashrate_u64: local.hashrate_1h,
            ..std::mem::take(&mut *public)
        };
    }
    // Mutate [PubP2poolApi] with data from a [PrivP2PoolP2PApi] and the process output.
    pub(super) fn update_from_p2p(public: &mut Self, p2p: PrivP2PoolP2PApi) {
        *public = Self {
            p2p_connected: p2p.connections,
            // above 120s, the node is disconnected.
            // It will take two minutes to detect that the node is dead.
            // If the timeframe is reduced, it can have false positive.
            node_connected: p2p.zmq_last_active.is_some_and(|x| x < 120),
            ..std::mem::take(&mut *public)
        };
    }

    // Mutate [PubP2poolApi] with data from a [PrivP2pool(Network|Pool)Api].
    pub(super) fn update_from_network_pool(
        public: &mut Self,
        net: PrivP2poolNetworkApi,
        pool: PrivP2poolPoolApi,
    ) {
        let user_hashrate = public.user_p2pool_hashrate_u64; // The user's total P2Pool hashrate
        let monero_difficulty = net.difficulty;
        let monero_hashrate = monero_difficulty / MONERO_BLOCK_TIME_IN_SECONDS;
        let p2pool_hashrate = pool.pool_statistics.hashRate;
        let p2pool_difficulty = pool.pool_statistics.sidechainDifficulty;
        // These [0] checks prevent dividing by 0 (it [panic!()]s)
        let p2pool_block_mean =
            Self::calculate_share_or_block_time(p2pool_hashrate, monero_difficulty);
        let user_p2pool_percent = if p2pool_hashrate == 0 {
            HumanNumber::unknown()
        } else {
            let f = (user_hashrate as f64 / p2pool_hashrate as f64) * 100.0;
            HumanNumber::from_f64_to_percent_6_point(f)
        };
        let p2pool_percent;
        let user_monero_percent;
        if monero_hashrate == 0 {
            p2pool_percent = HumanNumber::unknown();
            user_monero_percent = HumanNumber::unknown();
        } else {
            let f = (p2pool_hashrate as f64 / monero_hashrate as f64) * 100.0;
            p2pool_percent = HumanNumber::from_f64_to_percent_6_point(f);
            let f = (user_hashrate as f64 / monero_hashrate as f64) * 100.0;
            user_monero_percent = HumanNumber::from_f64_to_percent_6_point(f);
        };
        let solo_block_mean = Self::calculate_share_or_block_time(user_hashrate, monero_difficulty);
        let p2pool_share_mean =
            Self::calculate_share_or_block_time(user_hashrate, p2pool_difficulty);
        *public = Self {
            p2pool_difficulty_u64: p2pool_difficulty,
            monero_difficulty_u64: monero_difficulty,
            p2pool_hashrate_u64: p2pool_hashrate,
            monero_hashrate_u64: monero_hashrate,
            monero_difficulty: HumanNumber::from_u64(monero_difficulty),
            monero_hashrate: HumanNumber::from_u64_to_gigahash_3_point(monero_hashrate),
            hash: net.hash,
            height: net.height,
            reward: AtomicUnit::from_u64(net.reward),
            p2pool_difficulty: HumanNumber::from_u64(p2pool_difficulty),
            p2pool_hashrate: HumanNumber::from_u64_to_megahash_3_point(p2pool_hashrate),
            miners: HumanNumber::from_u32(pool.pool_statistics.miners),
            sidechain_height: pool.pool_statistics.sidechainHeight,
            solo_block_mean,
            p2pool_block_mean,
            p2pool_share_mean,
            p2pool_percent,
            user_p2pool_percent,
            user_monero_percent,
            ..std::mem::take(&mut *public)
        };
    }
    fn update_state(&self, process: &mut Process) {
        if process.state == ProcessState::Syncing
            && self.node_connected
            && self.p2p_connected > 1
            && self.sidechain_height > 1000
            && self.fails_zmq_since.is_none()
        {
            process.state = ProcessState::Alive;
        }
        if process.state == ProcessState::Alive
            && (self.sidechain_height < 1000
                || !self.node_connected
                || self.p2p_connected == 0
                || self.fails_zmq_since.is_some())
        {
            process.state = ProcessState::Syncing;
        }
    }

    #[inline]
    pub fn calculate_share_or_block_time(hashrate: u64, difficulty: u64) -> HumanTime {
        difficulty
            .checked_div(hashrate)
            .map_or_else(HumanTime::new, HumanTime::from_u64)
    }

    #[inline]
    pub fn calculate_dominance(my_hashrate: u64, global_hashrate: u64) -> HumanNumber {
        if global_hashrate == 0 {
            HumanNumber::unknown()
        } else {
            let f = (my_hashrate as f64 / global_hashrate as f64) * 100.0;
            HumanNumber::from_f64_to_percent_6_point(f)
        }
    }
}

//---------------------------------------------------------------------------------------------------- Private P2Pool "Local" Api
// This matches directly to P2Pool's [local/stratum] JSON API file (excluding a few stats).
// P2Pool seems to initialize all stats at 0 (or 0.0), so no [Option] wrapper seems needed.
#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
pub(super) struct PrivP2poolLocalApi {
    pub hashrate_15m: u64,
    pub hashrate_1h: u64,
    pub hashrate_24h: u64,
    pub shares_found: u64,
    pub average_effort: f32,
    pub current_effort: f32,
    pub connections: u32, // This is a `uint32_t` in `p2pool`
}

impl Default for PrivP2poolLocalApi {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivP2poolLocalApi {
    fn new() -> Self {
        Self {
            hashrate_15m: 0,
            hashrate_1h: 0,
            hashrate_24h: 0,
            shares_found: 0,
            average_effort: 0.0,
            current_effort: 0.0,
            connections: 0,
        }
    }

    // Deserialize the above [String] into a [PrivP2poolApi]
    pub(super) fn from_str(string: &str) -> std::result::Result<Self, serde_json::Error> {
        match serde_json::from_str::<Self>(string) {
            Ok(a) => Ok(a),
            Err(e) => {
                warn!("P2Pool Local API | Could not deserialize API data: {e}");
                Err(e)
            }
        }
    }
}

//---------------------------------------------------------------------------------------------------- Private P2Pool "Network" API
// This matches P2Pool's [network/stats] JSON API file.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub(super) struct PrivP2poolNetworkApi {
    pub difficulty: u64,
    pub hash: String,
    pub height: u32,
    pub reward: u64,
    pub timestamp: u32,
}

impl Default for PrivP2poolNetworkApi {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivP2poolNetworkApi {
    fn new() -> Self {
        Self {
            difficulty: 0,
            hash: String::from("???"),
            height: 0,
            reward: 0,
            timestamp: 0,
        }
    }

    pub(super) fn from_str(string: &str) -> std::result::Result<Self, serde_json::Error> {
        match serde_json::from_str::<Self>(string) {
            Ok(a) => Ok(a),
            Err(e) => {
                warn!("P2Pool Network API | Could not deserialize API data: {e}");
                Err(e)
            }
        }
    }
}

//---------------------------------------------------------------------------------------------------- Private P2Pool "Pool" API
// This matches P2Pool's [pool/stats] JSON API file.
#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
pub(super) struct PrivP2poolPoolApi {
    pub pool_statistics: PoolStatistics,
}

impl Default for PrivP2poolPoolApi {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivP2poolPoolApi {
    fn new() -> Self {
        Self {
            pool_statistics: PoolStatistics::new(),
        }
    }

    pub(super) fn from_str(string: &str) -> std::result::Result<Self, serde_json::Error> {
        match serde_json::from_str::<Self>(string) {
            Ok(a) => Ok(a),
            Err(e) => {
                warn!("P2Pool Pool API | Could not deserialize API data: {e}");
                Err(e)
            }
        }
    }
}

#[allow(non_snake_case)]
#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
pub(super) struct PoolStatistics {
    pub hashRate: u64,
    pub miners: u32,
    pub sidechainHeight: u32,
    pub sidechainDifficulty: u64,
}
impl Default for PoolStatistics {
    fn default() -> Self {
        Self::new()
    }
}
impl PoolStatistics {
    fn new() -> Self {
        Self {
            hashRate: 0,
            miners: 0,
            sidechainHeight: 0,
            sidechainDifficulty: 0,
        }
    }
}
//---------------------------------------------------------------------------------------------------- Private P2Pool "Network" API
// This matches P2Pool's [local/p2p] JSON API file.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub(super) struct PrivP2PoolP2PApi {
    pub connections: u32,
    pub zmq_last_active: Option<u32>,
}

impl Default for PrivP2PoolP2PApi {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivP2PoolP2PApi {
    fn new() -> Self {
        Self {
            connections: 0,
            zmq_last_active: None,
        }
    }

    pub(super) fn from_str(string: &str) -> std::result::Result<Self, serde_json::Error> {
        match serde_json::from_str::<Self>(string) {
            Ok(a) => Ok(a),
            Err(e) => {
                warn!("P2Pool Network API | Could not deserialize API data: {e}");
                Err(e)
            }
        }
    }
}
fn reset_data_p2pool(pub_api: &Arc<Mutex<PubP2poolApi>>, gui_api: &Arc<Mutex<PubP2poolApi>>) {
    let current_pref = mem::take(&mut pub_api.lock().unwrap().prefer_local_node);
    // even if it is a restart, we want to keep set values by the user without the need from him to click on save button.

    *pub_api.lock().unwrap() = PubP2poolApi::new();
    *gui_api.lock().unwrap() = PubP2poolApi::new();
    // to keep the value modified by xmrig even if xvb is dead.
    pub_api.lock().unwrap().prefer_local_node = current_pref;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::{ends_with_gupax, helper_with, not_alive, play_gupax, shell};

    // Runs the watchdog of `process` until P2Pool ends.
    fn watch(
        process: Arc<Mutex<Process>>,
        gui_api: &Arc<Mutex<PubP2poolApi>>,
        (path, args): (std::path::PathBuf, Vec<String>),
    ) {
        // Its API files are in a temporary folder.
        let dir = tempfile::tempdir().unwrap();
        Helper::spawn_p2pool_watchdog(
            process,
            Arc::clone(gui_api),
            Arc::new(Mutex::new(PubP2poolApi::new())),
            args,
            path,
            dir.path().join("local"),
            dir.path().join("network"),
            dir.path().join("pool"),
            dir.path().join("p2p"),
            Arc::new(Mutex::new(GupaxP2poolApi::new())),
            NodeString {
                ip: String::new(),
                rpc: String::new(),
                zmq: String::new(),
            },
        );
    }

    #[test]
    fn last_lines_of_p2pool_come_before_its_exit_status() {
        let gui_api = Arc::new(Mutex::new(PubP2poolApi::new()));
        watch(
            not_alive(ProcessName::P2pool),
            &gui_api,
            shell(
                "echo first& <nul set /p =last& exit 1",
                "echo first; printf last; exit 1",
            ),
        );
        let output = &gui_api.lock().unwrap().output;
        let last = output.find("last").expect(output);
        assert!(output[last..].contains("Exit status: [Failed]"), "{output}");
    }

    #[test]
    fn a_start_request_of_p2pool_keeps_only_the_commands_typed_since_a_restart_request() {
        for (state, kept) in [(ProcessState::Dead, 0), (ProcessState::Waiting, 1)] {
            let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
                ImgP2pool::new(),
            )))));
            let process = Arc::clone(&helper.lock().unwrap().p2pool);
            process.lock().unwrap().state = state;
            process.lock().unwrap().input = vec!["status".to_string()];
            Helper::set_middle_p2pool(&helper, &P2pool::default(), Path::new("/"));
            assert_eq!(process.lock().unwrap().input.len(), kept, "{state:?}");
        }
    }

    #[test]
    fn a_stop_ends_a_running_p2pool() {
        // Runs until it is stopped.
        let p2pool = shell("ping -n 30 127.0.0.1 >nul", "exec sleep 30");
        let process = not_alive(ProcessName::P2pool);
        let stopped = crate::helper::within(move || {
            let watchdog = thread::spawn({
                let process = Arc::clone(&process);
                move || watch(process, &Arc::new(Mutex::new(PubP2poolApi::new())), p2pool)
            });
            let wait_for = |reached: fn(&Process) -> bool| {
                while !reached(&process.lock().unwrap()) {
                    thread::sleep(Duration::from_millis(1));
                }
            };
            wait_for(Process::is_alive);
            process.lock().unwrap().input.push(String::new());
            // The watchdog takes the input in each pass, after its check of the signal.
            wait_for(|process| process.input.is_empty());
            assert!(Process::raise(&process, ProcessSignal::Stop));
            watchdog.join().unwrap();
            process.lock().unwrap().state
        });
        assert_eq!(stopped, ProcessState::Dead);
    }

    #[test]
    fn p2pool_ends_once_gupax_is_gone() {
        let process = not_alive(ProcessName::P2pool);
        play_gupax(&process, {
            let process = Arc::clone(&process);
            move |p2pool| watch(process, &Arc::new(Mutex::new(PubP2poolApi::new())), p2pool)
        });
        assert!(
            ends_with_gupax("helper::p2pool::tests::p2pool_ends_once_gupax_is_gone"),
            "P2Pool kept running"
        );
    }

    #[test]
    fn p2pool_started_with_custom_arguments_keeps_none_of_the_values_of_its_previous_run() {
        let img = Arc::new(Mutex::new(ImgP2pool {
            out_peers: "50".to_string(),
            stratum_port: 3334,
            ..ImgP2pool::new()
        }));
        let helper = Arc::new(Mutex::new(helper_with(Arc::clone(&img))));
        let state = P2pool {
            submenu: SubmenuP2pool::Advanced,
            arguments: "--mini".to_string(),
            ..P2pool::default()
        };
        let args = ["--mini".to_string()];
        Helper::mutate_img_p2pool(&state, &helper, Path::new("p2pool/p2pool"), &args);
        let img = img.lock().unwrap();
        assert_eq!(img.stratum_port, P2POOL_PORT_DEFAULT);
        assert_eq!(img.out_peers, ImgP2pool::new().out_peers);
    }

    #[test]
    fn p2pool_started_with_an_unread_params_file_shows_the_address_set_in_gupax() {
        let img = Arc::new(Mutex::new(ImgP2pool::new()));
        let helper = Arc::new(Mutex::new(helper_with(Arc::clone(&img))));
        let state = P2pool {
            submenu: SubmenuP2pool::Advanced,
            arguments: "--params-file p2pool.conf".to_string(),
            address: "4".repeat(95),
            ..P2pool::default()
        };
        let args = ["--params-file".to_string(), "p2pool.conf".to_string()];
        Helper::mutate_img_p2pool(&state, &helper, Path::new("p2pool/p2pool"), &args);
        assert_eq!(
            img.lock().unwrap().address,
            Helper::head_tail_of_monero_address(&state.address)
        );
    }

    #[test]
    fn p2pool_started_with_a_multi_byte_character_in_its_wallet_shows_no_address() {
        let img = Arc::new(Mutex::new(ImgP2pool::new()));
        let helper = Arc::new(Mutex::new(helper_with(Arc::clone(&img))));
        let wallet = format!("{}é{}", "4".repeat(86), "4".repeat(7));
        let state = P2pool {
            submenu: SubmenuP2pool::Advanced,
            arguments: format!("--wallet {wallet}"),
            ..P2pool::default()
        };
        let args = ["--wallet".to_string(), wallet];
        Helper::mutate_img_p2pool(&state, &helper, Path::new("p2pool/p2pool"), &args);
        assert_eq!(img.lock().unwrap().address, "???");
    }

    #[test]
    fn stratum_port_followed_by_a_tab_in_the_params_file_of_p2pool() {
        let img = Arc::new(Mutex::new(ImgP2pool::new()));
        let helper = Arc::new(Mutex::new(helper_with(Arc::clone(&img))));
        let state = P2pool {
            submenu: SubmenuP2pool::Advanced,
            arguments: "--params-file p2pool.conf".to_string(),
            ..P2pool::default()
        };
        let args = ["--stratum".to_string(), "0.0.0.0:3334\t".to_string()];
        Helper::mutate_img_p2pool(&state, &helper, Path::new("p2pool/p2pool"), &args);
        assert_eq!(img.lock().unwrap().stratum_port, 3334);
    }

    #[test]
    fn stratum_port_of_the_first_address_p2pool_keeps() {
        assert_eq!(stratum_port_of("[::],0.0.0.0:3334"), 3334);
        assert_eq!(stratum_port_of("[::]:0,0.0.0.0:3334"), 3334);
        assert_eq!(stratum_port_of("[::]:65536,0.0.0.0:3334"), 3334);
        assert_eq!(stratum_port_of("0.0.0.0:3334,0.0.0.0:3335"), 3334);
        assert_eq!(stratum_port_of("0.0.0.0:+3334"), 3334);
        assert_eq!(stratum_port_of("[::]:0"), P2POOL_PORT_DEFAULT);
    }

    #[test]
    fn stratum_addresses_that_accept_the_miners_started_by_gupax() {
        assert!(accepts_localhost("[::]:3334,0.0.0.0:3334"));
        assert!(accepts_localhost("127.0.0.1:3334"));
        assert!(!accepts_localhost("192.168.1.10:3334"));
        assert!(!accepts_localhost("[::]:3334,[::1]:3334"));
        assert!(!accepts_localhost("0.0.0.0:0,[::]:3334"));
        assert!(!accepts_localhost("[::]:3334,0.0.0.0:3335"));
    }

    #[test]
    fn p2pool_starting_shows_the_stratum_port_of_its_params_file() {
        let img = Arc::new(Mutex::new(ImgP2pool::new()));
        let helper = Arc::new(Mutex::new(helper_with(Arc::clone(&img))));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p2pool.conf"), "stratum 0.0.0.0:3334\n").unwrap();
        let state = P2pool {
            submenu: SubmenuP2pool::Advanced,
            arguments: "--params-file p2pool.conf".to_string(),
            ..P2pool::default()
        };
        Helper::set_middle_p2pool(&helper, &state, &dir.path().join("p2pool"));
        assert_eq!(img.lock().unwrap().stratum_port, 3334);
    }

    #[test]
    fn each_start_of_p2pool_begins_a_run() {
        let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
            ImgP2pool::new(),
        )))));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p2pool");
        for _ in 0..2 {
            Helper::prestart_p2pool(
                &helper,
                &P2pool::default(),
                &Node::default(),
                &path,
                &Arc::new(Mutex::new(vec![])),
                true,
                &Crawler::new(),
            );
        }
        assert_eq!(helper.lock().unwrap().p2pool.lock().unwrap().runs, 2);
    }

    #[test]
    fn local_node_watcher_of_an_ended_p2pool_run_ends_at_once() {
        let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
            ImgP2pool::new(),
        )))));
        let process = Arc::clone(&helper.lock().unwrap().p2pool);
        helper.lock().unwrap().node.lock().unwrap().state = ProcessState::Alive;
        helper
            .lock()
            .unwrap()
            .gui_api_p2pool
            .lock()
            .unwrap()
            .prefer_local_node = true;
        let state = P2pool {
            submenu: SubmenuP2pool::Simple,
            local_node: false,
            ..P2pool::default()
        };
        let watch = || {
            let start = std::time::Instant::now();
            Helper::watch_switch_p2pool_to_local_node(
                &helper,
                &state,
                &Node::default(),
                Path::new("p2pool"),
                Arc::new(Mutex::new(vec![])),
                &Crawler::new(),
                1,
            );
            start.elapsed()
        };
        // A later run is alive.
        process.lock().unwrap().runs = 2;
        process.lock().unwrap().state = ProcessState::Alive;
        assert!(watch() < Duration::from_secs(5));
        assert_eq!(process.lock().unwrap().signal, ProcessSignal::None);
        // The run is over.
        process.lock().unwrap().runs = 1;
        process.lock().unwrap().state = ProcessState::Dead;
        assert!(watch() < Duration::from_secs(5));
    }

    #[test]
    fn p2pool_starting_or_with_a_pending_stop_or_restart_is_not_switched_to_the_local_node() {
        let state = P2pool {
            submenu: SubmenuP2pool::Simple,
            local_node: false,
            ..P2pool::default()
        };
        let mut gui_api = PubP2poolApi::new();
        gui_api.prefer_local_node = true;
        let mut node = Process::new(ProcessName::Node, String::new(), PathBuf::new());
        node.state = ProcessState::Alive;
        let mut p2pool = Process::new(ProcessName::P2pool, String::new(), PathBuf::new());
        p2pool.set_starting();
        assert!(!Helper::switch_to_local_node(
            &state,
            &gui_api,
            &node,
            &mut p2pool
        ));
        assert_eq!(p2pool.signal, ProcessSignal::None);
        p2pool.state = ProcessState::Alive;
        assert!(Helper::switch_to_local_node(
            &state,
            &gui_api,
            &node,
            &mut p2pool
        ));
        assert_eq!(p2pool.signal, ProcessSignal::Restart);
        for signal in [ProcessSignal::Stop, ProcessSignal::Restart] {
            p2pool.signal = signal.clone();
            assert!(!Helper::switch_to_local_node(
                &state,
                &gui_api,
                &node,
                &mut p2pool
            ));
            assert_eq!(p2pool.signal, signal);
        }
    }

    #[test]
    fn a_switch_of_p2pool_to_the_local_node_keeps_the_commands_typed_before_it() {
        let state = P2pool {
            submenu: SubmenuP2pool::Simple,
            local_node: false,
            ..P2pool::default()
        };
        let mut gui_api = PubP2poolApi::new();
        gui_api.prefer_local_node = true;
        let mut node = Process::new(ProcessName::Node, String::new(), PathBuf::new());
        node.state = ProcessState::Alive;
        let mut p2pool = Process::new(ProcessName::P2pool, String::new(), PathBuf::new());
        p2pool.state = ProcessState::Alive;
        p2pool.input = vec!["status".to_string()];
        assert!(Helper::switch_to_local_node(
            &state,
            &gui_api,
            &node,
            &mut p2pool
        ));
        assert_eq!(p2pool.input, ["status"]);
    }

    #[test]
    fn restart_of_p2pool_starts_it_once_its_run_ended_unless_a_stop_or_another_run_replaced_it() {
        let mut p2pool = Process::new(ProcessName::P2pool, String::new(), PathBuf::new());
        p2pool.runs = 1;
        p2pool.state = ProcessState::Middle;
        p2pool.signal = ProcessSignal::Restart;
        assert_eq!(Helper::restart_ready(&p2pool, 1), None);
        p2pool.state = ProcessState::Waiting;
        assert_eq!(Helper::restart_ready(&p2pool, 1), Some(true));
        // The state alone tells that the run ended.
        p2pool.signal = ProcessSignal::None;
        assert_eq!(Helper::restart_ready(&p2pool, 1), Some(true));
        p2pool.state = ProcessState::Middle;
        p2pool.signal = ProcessSignal::Stop;
        assert_eq!(Helper::restart_ready(&p2pool, 1), Some(false));
        p2pool.state = ProcessState::Dead;
        p2pool.signal = ProcessSignal::None;
        assert_eq!(Helper::restart_ready(&p2pool, 1), Some(false));
        p2pool.runs = 2;
        p2pool.state = ProcessState::Middle;
        p2pool.signal = ProcessSignal::Restart;
        assert_eq!(Helper::restart_ready(&p2pool, 1), Some(false));
    }

    #[test]
    fn p2pool_waiting_for_the_crawler_shows_none_of_the_values_of_its_previous_run() {
        let img = Arc::new(Mutex::new(ImgP2pool {
            chain: P2poolChain::Mini.to_string(),
            address: "4AAAAAAA...AAAAAAAA".to_string(),
            out_peers: "50".to_string(),
            in_peers: "50".to_string(),
            stratum_port: 3335,
        }));
        let helper = Arc::new(Mutex::new(helper_with(Arc::clone(&img))));
        let crawler = Crawler::new();
        crawler.lock().unwrap().crawling = true;
        let state = P2pool {
            submenu: SubmenuP2pool::Advanced,
            stratum_port: 3334,
            backup_host: true,
            ..P2pool::default()
        };
        // The P2Pool binary is missing: its start fails once the crawler ends.
        let dir = tempfile::tempdir().unwrap();
        let start = thread::spawn(enc!((helper, crawler) move || {
            let path = dir.path().join("p2pool");
            Helper::prestart_p2pool(&helper, &state, &Node::default(), &path, &Arc::new(Mutex::new(vec![])), true, &crawler);
        }));
        let process = Arc::clone(&helper.lock().unwrap().p2pool);
        let waiting = (0..500).any(|_| {
            thread::sleep(Duration::from_millis(10));
            process.lock().unwrap().state == ProcessState::Middle
        });
        let shown = format!("{:?}", img.lock().unwrap());
        crawler.lock().unwrap().crawling = false;
        start.join().unwrap();
        assert!(waiting, "P2Pool did not wait for the crawler");
        let expected = ImgP2pool {
            stratum_port: 3334,
            ..ImgP2pool::new()
        };
        assert_eq!(shown, format!("{expected:?}"));
    }

    #[test]
    fn p2pool_with_no_remote_node_selected_takes_the_fastest_one_the_crawler_found() {
        let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
            ImgP2pool::new(),
        )))));
        let crawler = Crawler::new();
        crawler.lock().unwrap().crawling = true;
        let hosts = Arc::new(Mutex::new(vec![]));
        let state = P2pool {
            submenu: SubmenuP2pool::Simple,
            local_node: false,
            selected_remote_node: None,
            backup_host: false,
            ..P2pool::default()
        };
        // The P2Pool binary is missing: its start fails once it has a node.
        let dir = tempfile::tempdir().unwrap();
        let start = thread::spawn(enc!((helper, crawler, hosts) move || {
            let path = dir.path().join("p2pool");
            Helper::prestart_p2pool(&helper, &state, &Node::default(), &path, &hosts, false, &crawler);
        }));
        let process = Arc::clone(&helper.lock().unwrap().p2pool);
        let waiting = (0..500).any(|_| {
            thread::sleep(Duration::from_millis(10));
            process.lock().unwrap().state == ProcessState::Middle
        });
        let fastest = NodeString {
            ip: "2001:db8::7".to_string(),
            rpc: "18089".to_string(),
            zmq: "18084".to_string(),
        };
        let slower = NodeString {
            ip: "198.51.100.7".to_string(),
            rpc: "18081".to_string(),
            zmq: "18083".to_string(),
        };
        *hosts.lock().unwrap() = vec![PoolNode::Node(fastest.clone()), PoolNode::Node(slower)];
        crawler.lock().unwrap().crawling = false;
        start.join().unwrap();
        assert!(waiting, "P2Pool did not wait for the crawler");
        let helper = helper.lock().unwrap();
        let nodes = &helper.gupax_p2pool_api.lock().unwrap().nodes;
        let used: Vec<_> = nodes.hosts.iter().map(|host| &host.node).collect();
        assert_eq!(used, [&fastest]);
    }

    #[test]
    fn p2pool_with_no_remote_node_selected_fails_to_start_when_the_crawler_found_none() {
        let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
            ImgP2pool::new(),
        )))));
        let state = P2pool {
            submenu: SubmenuP2pool::Simple,
            local_node: false,
            selected_remote_node: None,
            ..P2pool::default()
        };
        let dir = tempfile::tempdir().unwrap();
        Helper::prestart_p2pool(
            &helper,
            &state,
            &Node::default(),
            &dir.path().join("p2pool"),
            &Arc::new(Mutex::new(vec![])),
            false,
            &Crawler::new(),
        );
        let helper = helper.lock().unwrap();
        assert_eq!(helper.p2pool.lock().unwrap().state, ProcessState::Failed);
        let output = &helper.gui_api_p2pool.lock().unwrap().output;
        assert!(output.contains("no remote node was found"), "{output}");
    }

    #[test]
    fn p2pool_with_no_remote_node_selected_takes_the_first_backup_host_of_another_machine() {
        let state = P2pool {
            submenu: SubmenuP2pool::Simple,
            local_node: false,
            selected_remote_node: None,
            ..P2pool::default()
        };
        let node = |ip: &str| NodeString {
            ip: ip.to_string(),
            rpc: "18089".to_string(),
            zmq: "18084".to_string(),
        };
        for (other, picked) in [
            ("[2001:db8::7]", "2001:db8::7"),
            ("[::ffff:198.51.100.9]", "198.51.100.9"),
        ] {
            let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
                ImgP2pool::new(),
            )))));
            let ips = [
                "node.example.org",
                "localhost",
                "127.0.0.1",
                "[::1]",
                "[::ffff:127.0.0.1]",
                "0.0.0.0",
                "[::]",
                other,
            ];
            let hosts: Vec<_> = ips.into_iter().map(|ip| PoolNode::Node(node(ip))).collect();
            let dir = tempfile::tempdir().unwrap();
            Helper::prestart_p2pool(
                &helper,
                &state,
                &Node::default(),
                &dir.path().join("p2pool"),
                &Arc::new(Mutex::new(hosts)),
                false,
                &Crawler::new(),
            );
            let helper = helper.lock().unwrap();
            let nodes = &helper.gupax_p2pool_api.lock().unwrap().nodes;
            let first = nodes.hosts.first().map(|host| &host.node);
            assert_eq!(first, Some(&node(picked)));
        }
    }

    #[test]
    fn p2pool_is_given_its_selected_node_once_whatever_the_form_of_its_backup_host() {
        let host = |ip: &str, rpc: &str| {
            PoolNode::Node(NodeString {
                ip: ip.to_string(),
                rpc: rpc.to_string(),
                zmq: "18083".to_string(),
            })
        };
        for (selected, form, given) in [
            ("2001:db8::1", "[2001:DB8::1]", "2001:db8::1"),
            ("198.51.100.5", "::ffff:198.51.100.5", "198.51.100.5"),
            ("::ffff:198.51.100.6", "198.51.100.6", "198.51.100.6"),
        ] {
            let state = P2pool {
                submenu: SubmenuP2pool::Simple,
                local_node: false,
                backup_host: true,
                selected_remote_node: Some(RemoteNode {
                    ip: selected.parse().unwrap(),
                    rpc: 18081,
                    zmq: 18083,
                    ms: 0,
                }),
                ..P2pool::default()
            };
            let hosts = [host(form, "018081"), host("198.51.100.7", "18081")];
            let mode = StartOptionsMode::Simple;
            let args =
                Helper::build_p2pool_args(&state, Path::new("p2pool"), &hosts, false, 0, 0, mode);
            let nodes = P2poolNodes::from_args(&args);
            let ips: Vec<_> = nodes
                .hosts
                .iter()
                .map(|host| host.node.ip.as_str())
                .collect();
            assert_eq!(ips, [given, "198.51.100.7"]);
        }
    }

    #[test]
    fn p2pool_on_the_local_node_gets_every_backup_host_except_the_local_node() {
        let host = |ip: &str, rpc: &str| {
            PoolNode::Node(NodeString {
                ip: ip.to_string(),
                rpc: rpc.to_string(),
                zmq: "18083".to_string(),
            })
        };
        let hosts = [
            host("198.51.100.7", "18081"),
            host("LocalHost", "18081"),
            host("[::ffff:127.0.0.1]", "18081"),
            host("[::1]", "18081"),
            host("0.0.0.0", "18081"),
            host("127.0.0.1", "18089"),
        ];
        for (local_node, override_to_local_node) in [(true, false), (false, true)] {
            let state = P2pool {
                submenu: SubmenuP2pool::Simple,
                local_node,
                backup_host: true,
                selected_remote_node: RemoteNode::from_host(&hosts[0]),
                ..P2pool::default()
            };
            let path = Path::new("p2pool");
            let mode = StartOptionsMode::Simple;
            let args = Helper::build_p2pool_args(
                &state,
                path,
                &hosts,
                override_to_local_node,
                18083,
                18081,
                mode,
            );
            let nodes = P2poolNodes::from_args(&args);
            let hosts: Vec<_> = (nodes.hosts.iter())
                .map(|host| (host.node.ip.as_str(), host.node.rpc.as_str()))
                .collect();
            let given = [
                ("127.0.0.1", "18081"),
                ("198.51.100.7", "18081"),
                ("::1", "18081"),
                ("127.0.0.1", "18089"),
            ];
            assert_eq!(hosts, given);
        }
    }

    #[test]
    fn p2pool_is_given_its_lone_backup_host() {
        let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
            ImgP2pool::new(),
        )))));
        let state = P2pool {
            submenu: SubmenuP2pool::Simple,
            local_node: true,
            backup_host: true,
            ..P2pool::default()
        };
        let backup = PoolNode::Node(NodeString {
            ip: "198.51.100.7".to_string(),
            rpc: "18081".to_string(),
            zmq: "18083".to_string(),
        });
        let dir = tempfile::tempdir().unwrap();
        Helper::prestart_p2pool(
            &helper,
            &state,
            &Node::default(),
            &dir.path().join("p2pool"),
            &Arc::new(Mutex::new(vec![backup])),
            false,
            &Crawler::new(),
        );
        let helper = helper.lock().unwrap();
        let nodes = &helper.gupax_p2pool_api.lock().unwrap().nodes;
        let ips: Vec<_> = nodes
            .hosts
            .iter()
            .map(|host| host.node.ip.as_str())
            .collect();
        assert_eq!(ips, ["127.0.0.1", "198.51.100.7"]);
    }

    #[test]
    fn a_status_answer_among_the_first_lines_of_p2pool_is_read() {
        let output = "\
\u{1b}[0m2024-03-25 21:31:20.0000 Log started
2024-03-25 21:31:21.7919 SideChain status
Monero node               = node2.monerodevs.org:RPC 18089:ZMQ 18084 (37.187.74.171)
PPLNS window              = 2160 blocks (+79 uncles, 0 orphans)
Your hashrate (pool-side) = 1.500 KH/s
Your shares               = 3 blocks (+0 uncles, 0 orphans)
2024-03-25 21:31:21.7920 P2PServer status
Uptime         = 0h 2m 4s
";
        let gui_api = Arc::new(Mutex::new(PubP2poolApi::new()));
        gui_api.lock().unwrap().status_command = true;
        let shown = Arc::new(Mutex::new(String::new()));
        Helper::read_pty_p2pool(
            Arc::new(Mutex::new(String::new())),
            Arc::clone(&shown),
            Box::new(output.as_bytes()),
            Arc::new(Mutex::new(GupaxP2poolApi::new())),
            Arc::clone(&gui_api),
        );
        let gui_api = gui_api.lock().unwrap();
        assert_eq!(gui_api.sidechain_shares, 3);
        assert_eq!(gui_api.sidechain_ehr, 1500.0);
        assert!(!gui_api.status_command);
        let node = gui_api.current_node.as_ref().unwrap();
        assert_eq!(node.ip, "node2.monerodevs.org");
        let shown = shown.lock().unwrap();
        assert_eq!(*shown, "2024-03-25 21:31:20.0000 Log started\n");
    }
}
