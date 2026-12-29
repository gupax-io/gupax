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

use enclose::enc;
use flate2::read::GzDecoder;
use log::{debug, error, info, warn};
use monero_crawler_lib::capability_checkers::{is_rpc_capable, is_zmq_capable};
use readable::byte::Byte;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr, ToSocketAddrs},
    path::Path,
    process::Command,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};
use sysinfo::{MemoryRefreshKind, System};

use crate::{
    disk::state::{Node, StartOptionsMode, values},
    helper::{
        ProcessName, ProcessSignal, ProcessState, check_died, check_died_process, check_user_input,
        signal_end, sleep_end_loop,
    },
    utils::constants::{
        BAN_LIST_FILE, BAN_LIST_GZ, NODE_RPC_PORT_DEFAULT, NODE_ZMQ_PORT_DEFAULT,
        SOCKET_MONERO_LOCAL_OUTSIDE,
    },
};
use std::fmt::Write;
use std::io::Read;
use std::io::Write as IoWrite;

use super::localhost_ip;
use super::{Helper, HumanNumber, HumanTime, LOOP_TIME, Process};

impl Helper {
    #[cold]
    #[inline(never)]
    fn read_pty_node(output_pub: Arc<Mutex<String>>, reader: Box<dyn std::io::Read + Send>) {
        let mut stdout = crate::helper::text_lines(reader);

        // Run a ANSI escape sequence filter.
        while let Some(Ok(line)) = stdout.next() {
            let line = strip_ansi_escapes::strip_str(line);
            if let Err(e) = writeln!(output_pub.lock().unwrap(), "{line}") {
                error!("Node PTY Pub | Output error: {e}");
            }
        }
    }
    pub fn build_node_args(
        state: &crate::disk::state::Node,
        mode: StartOptionsMode,
    ) -> Vec<String> {
        let mut args = Vec::with_capacity(500);

        // [Simple]
        match mode {
            StartOptionsMode::Simple => {
                // Build the node argument to be compatible with p2pool, prune by default
                args.push("--zmq-pub".to_string());
                args.push("tcp://127.0.0.1:18083".to_string()); // Local P2Pool (the default)
                args.push("--out-peers".to_string());
                args.push("32".to_string());
                args.push("--in-peers".to_string());
                args.push("64".to_string()); // Rig name
                args.push("--add-priority-node".to_string());
                args.push("p2pmd.xmrvsbeast.com:18080".to_string());
                args.push("--add-priority-node".to_string());
                args.push("nodes.hashvault.pro:18080".to_string());
                args.push("--disable-dns-checkpoints".to_string());
                args.push("--enable-dns-blocklist".to_string());
                args.push("--sync-pruned-blocks".to_string());
                args.push("--prune-blockchain".to_string());
                args.push("--ban-list".to_string());
                args.push(BAN_LIST_FILE.to_string());
            }
            StartOptionsMode::Advanced => {
                if !state.path_db.is_empty() {
                    args.push("--data-dir".to_string());
                    args.push(state.path_db.clone());
                }
                args.push("--zmq-pub".to_string());
                let zmq_ip = localhost_ip(&state.zmq_ip);
                args.push(format!("tcp://{zmq_ip}:{}", state.zmq_port));
                args.push("--rpc-bind-ip".to_string());
                args.push(localhost_ip(&state.api_ip).to_string());
                if state.confirmed_external_bind && external_bind(&state.api_ip) {
                    args.push("--confirm-external-bind".to_string());
                }
                args.push("--rpc-bind-port".to_string());
                args.push(state.api_port.to_string());
                args.push("--out-peers".to_string());
                args.push(state.out_peers.to_string());
                args.push("--in-peers".to_string());
                args.push(state.in_peers.to_string());
                args.push("--log-level".to_string());
                args.push(state.log_level.to_string());
                args.push("--sync-pruned-blocks".to_string());
                if state.dns_blocklist {
                    args.push("--enable-dns-blocklist".to_string());
                }
                if state.disable_dns_checkpoint {
                    args.push("--disable-dns-checkpoints".to_string());
                }
                if state.pruned {
                    args.push("--prune-blockchain".to_string());
                }
                if state.ban_list {
                    args.push("--ban-list".to_string());
                    args.push(BAN_LIST_FILE.to_string());
                }
            }
            StartOptionsMode::Custom => {
                // This parses the input
                for arg in state.arguments.split_whitespace() {
                    let arg = if arg == "localhost" { "127.0.0.1" } else { arg };
                    args.push(arg.to_string());
                }
            }
        }
        args
    }
    // The start options with their ban list option naming a written file, or else with what
    // kept the ban list out of them. [build_node_args] writes the name of the file: its options
    // also fill the custom options field, which splits at each space, and the data directory of
    // macOS has one.
    fn launch_args(
        state: &Node,
        mode: StartOptionsMode,
        binary: &Path,
        data_dir: &Path,
    ) -> (Vec<String>, Option<String>) {
        let mut args = Self::build_node_args(state, mode);
        // Custom options may hold the option and its file in one word.
        let joined = format!("--ban-list={BAN_LIST_FILE}");
        if let Some(word) = args.iter().position(|arg| *arg == joined) {
            args.splice(word..=word, ["--ban-list", BAN_LIST_FILE].map(String::from));
        }
        let ban_list = |pair: &[String]| pair[0] == "--ban-list" && pair[1] == BAN_LIST_FILE;
        let Some(option) = args.windows(2).position(ban_list) else {
            return (args, None);
        };
        match ban_list_option(binary, data_dir) {
            Ok(file) => {
                args[option + 1] = file;
                (args, None)
            }
            // monerod refuses to start with a ban list file that it cannot open.
            Err(e) => {
                error!("Node | Ban list ... FAIL ... {e}");
                args.drain(option..option + 2);
                (args, Some(e))
            }
        }
    }
    #[cold]
    #[inline(never)]
    // Just sets some signals for the watchdog thread to pick up on.
    pub fn stop_node(helper: &Arc<Mutex<Self>>) {
        info!("Node | Attempting to stop...");
        Process::raise(&helper.lock().unwrap().node, ProcessSignal::Stop);
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_node);
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_node);
        *pub_api.lock().unwrap() = PubNodeApi::new();
        *gui_api.lock().unwrap() = PubNodeApi::new();
    }
    #[cold]
    #[inline(never)]
    // The "restart frontend" to a "frontend" function.
    // Basically calls to kill the current p2pool, waits a little, then starts the below function in a a new thread, then exit.
    pub fn restart_node(
        helper: &Arc<Mutex<Self>>,
        state: &Node,
        path: &Path,
        data_dir: &Path,
    ) -> bool {
        info!("Node | Attempting to restart...");
        if !Process::request_restart(&helper.lock().unwrap().node, "Node") {
            return false;
        }

        let helper = Arc::clone(helper);
        let state = state.clone();
        let path = path.to_path_buf();
        let data_dir = data_dir.to_path_buf();
        // This thread lives to wait, start p2pool then die.
        thread::spawn(move || {
            let ready = || helper.lock().unwrap().node.lock().unwrap().restart_ready();
            let mut starts = ready();
            while starts.is_none() {
                warn!("Node | Want to restart but process is still alive, waiting...");
                thread::sleep(LOOP_TIME);
                starts = ready();
            }
            if starts == Some(false) {
                info!("Node | Restart ... cancelled");
                return;
            }
            // Ok, process is not alive, start the new one!
            info!("Node | Old process seems dead, starting new one!");
            Self::start_node(&helper, &state, &path, &data_dir);
        });
        info!("Node | Restart ... OK");
        true
    }
    #[cold]
    #[inline(never)]
    // The "frontend" function that parses the arguments, and spawns either the [Simple] or [Advanced] Node watchdog thread.
    pub fn start_node(helper: &Arc<Mutex<Self>>, state: &Node, path: &Path, data_dir: &Path) {
        let mut args = vec![];
        let mut ban_list_off = None;

        let ports_detected_local_node = *helper
            .lock()
            .unwrap()
            .ports_detected_local_node
            .lock()
            .unwrap();
        if let Some((rpc_port, zmq_port)) = ports_detected_local_node {
            // Set the ImgNode to ports of the detected Node
            *helper.lock().unwrap().img_node.lock().unwrap() = ImgNode {
                rpc_port,
                zmq_port,
                ..ImgNode::default()
            };
            crate::disk::print_dash(&format!(
                "Node | Starting the Process to watch a detected local Node with ports:\nrpc: {rpc_port}\nzmq: {zmq_port}"
            ));
            // Need to reset the detected ports value so that the next time we are here to start from Gupax it will not take the old values.
            *helper
                .lock()
                .unwrap()
                .ports_detected_local_node
                .lock()
                .unwrap() = None;
        } else {
            let mode = if state.simple {
                StartOptionsMode::Simple
            } else if !state.arguments.is_empty() {
                StartOptionsMode::Custom
            } else {
                StartOptionsMode::Advanced
            };
            // Set the ImgNode with ports that the Node started with
            *helper.lock().unwrap().img_node.lock().unwrap() = ImgNode::new(state, &mode);
            // The node counts as alive from its Middle state on, when its image gives its ports.
            helper.lock().unwrap().node.lock().unwrap().drop_commands();
            helper.lock().unwrap().node.lock().unwrap().state = ProcessState::Middle;
            (args, ban_list_off) = Self::launch_args(state, mode, path, data_dir);

            // Print arguments & user settings to console
            crate::disk::print_dash(&format!("Node | Launch arguments: {args:#?}"));
        }

        // Spawn watchdog thread
        let process = Arc::clone(&helper.lock().unwrap().node);
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_node);
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_node);
        let path = path.to_path_buf();
        let state = state.clone();
        let sys = Arc::clone(&helper.lock().unwrap().sys_info);
        let img_node = helper.lock().unwrap().img_node.lock().unwrap().clone();
        thread::spawn(move || {
            Self::spawn_node_watchdog(
                &process,
                &gui_api,
                &pub_api,
                args,
                path,
                state,
                ports_detected_local_node,
                &sys,
                img_node,
                ban_list_off,
            );
        });
    }
    #[tokio::main]
    #[allow(clippy::await_holding_lock)]
    #[allow(clippy::too_many_arguments)]
    async fn spawn_node_watchdog(
        process: &Arc<Mutex<Process>>,
        gui_api: &Arc<Mutex<PubNodeApi>>,
        pub_api: &Arc<Mutex<PubNodeApi>>,
        args: Vec<String>,
        path: std::path::PathBuf,
        state: Node,
        ports_detected_local_node: Option<(u16, u16)>,
        sys: &Arc<Mutex<System>>,
        img: ImgNode,
        ban_list_off: Option<String>,
    ) {
        process.lock().unwrap().start = Instant::now();
        process.lock().unwrap().clear_output();
        process.lock().unwrap().external = ports_detected_local_node.is_some();
        // spawn pty if we are starting it from gupax
        debug!("Node | Creating PTY...");
        let mut child_pty = None;
        let mut output_pub = None;
        let mut stdin: Option<Box<dyn IoWrite + Send>> = None;
        // A node that Gupax did not start has no output.
        let mut output_end = crate::helper::ended_output();
        if ports_detected_local_node.is_none() {
            // 4. Spawn PTY read thread
            debug!("Node | Spawning PTY read thread...");
            output_pub = Some(Arc::clone(&process.lock().unwrap().output_pub));
            // 1b. Create command
            debug!("Node | Creating command...");
            let mut cmd = Command::new(&path);
            #[cfg(target_os = "windows")]
            use std::os::windows::process::CommandExt;
            #[cfg(target_os = "windows")]
            cmd.creation_flags(0x08000000);
            cmd.args(args);
            // if in simple state and enough free memory, enable full memory env
            if state.simple {
                let mut sys = sysinfo::System::new();
                sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
                if sys.available_memory() > 4_000_000_000 {
                    cmd.env("MONERO_RANDOMX_FULL_MEM", "1");
                }
            } else if state.full_memory {
                cmd.env("MONERO_RANDOMX_FULL_MEM", "1");
            }
            crate::helper::run_in_folder_of(&mut cmd, &path);
            // 1c. Create child
            debug!("Node | Creating child...");
            let Some((child, stdin_writer, stdout_reader)) = crate::helper::started(
                crate::helper::spawn_piped(cmd),
                &mut process.lock().unwrap(),
                &mut gui_api.lock().unwrap().output,
            ) else {
                return;
            };
            child_pty = Some(child);
            let (stdout_reader, end) = crate::helper::output(Box::new(stdout_reader));
            output_end = end;
            stdin = Some(Box::new(stdin_writer));
            thread::spawn(enc!((output_pub) move || {
                Self::read_pty_node(output_pub.unwrap(), stdout_reader);
            }));
        }
        // set state
        let client = rpc_client(RPC_TIMEOUT);
        process.lock().unwrap().state = ProcessState::Syncing;
        process.lock().unwrap().reset_signal_on_start();
        // reset stats
        *pub_api.lock().unwrap() = PubNodeApi::new();
        *gui_api.lock().unwrap() = PubNodeApi::new();
        if let Some(reason) = ban_list_off {
            crate::miscs::output_console(
                &mut gui_api.lock().unwrap().output,
                &format!("Node started without the ban list: {reason}"),
                ProcessName::Node,
            );
        }
        // loop
        let start = process.lock().unwrap().start;
        // The RPC is closed while the node starts.
        let mut answered = false;
        info!("Node | Entering watchdog mode... woof!");
        loop {
            let now = Instant::now();
            debug!("Node Watchdog | ----------- Start of loop -----------");
            {
                // scope to drop locked mutex before the sleep
                // check state
                let died = match &mut child_pty {
                    Some(child) => {
                        check_died(child, &output_end, process, &start, gui_api, pub_api)
                    }
                    None => check_died_process(
                        &mut process.lock().unwrap(),
                        &start,
                        &mut gui_api.lock().unwrap().output,
                        &mut sys.lock().unwrap(),
                    ),
                };
                if died {
                    break;
                }
                // check signal
                // if needed, kill by the pid
                if signal_end(
                    process,
                    child_pty.as_mut(),
                    &output_end,
                    &start,
                    gui_api,
                    pub_api,
                ) {
                    break;
                }
                // check user input
                if let Some(stdin) = &mut stdin {
                    check_user_input(process, stdin);
                }
                // get data output/api

                // Check if logs need resetting
                debug!("Node Watchdog | Attempting GUI log reset check");
                {
                    Self::check_reset_gui_output(
                        &mut gui_api.lock().unwrap().output,
                        ProcessName::Node,
                    );
                }
                // No need to check output since monerod has a sufficient API
                // Always update from output
                debug!("Node Watchdog | Starting [update_from_output()]");
                PubNodeApi::update_from_output(pub_api, output_pub.as_ref(), start.elapsed());
                // update data from api
                debug!("Node Watchdog | Attempting HTTP API request...");
                // need to construct the socket from String and possibly domain name
                let adr = if let Some((rpc, _)) = ports_detected_local_node {
                    format!("127.0.0.1:{rpc}")
                } else {
                    format!("{}:{}", img.api_host, img.rpc_port)
                };
                if let Ok(sockets) = adr.to_socket_addrs()
                    && let Some(socket) = sockets.last()
                {
                    match PrivNodeApi::request_api(&client, &socket).await {
                        Ok(priv_api) => {
                            debug!(
                                "Node Watchdog | HTTP API request OK, attempting [update_from_priv()]"
                            );
                            answered = true;
                            let state =
                                if priv_api.result.synchronized && priv_api.result.status == "OK" {
                                    ProcessState::Alive
                                } else {
                                    ProcessState::Syncing
                                };
                            process.lock().unwrap().state.set_running(state);
                            PubNodeApi::update_from_priv(pub_api, priv_api);
                        }
                        Err(err) => {
                            if answered {
                                let unresponsive = ProcessState::Unresponsive;
                                process.lock().unwrap().state.set_running(unresponsive);
                            }
                            // if node is just starting, do not throw an error
                            match start.elapsed() {
                                x if x < Duration::from_secs(30) => {}
                                x if x >= Duration::from_secs(30)
                                    && x <= Duration::from_secs(60) =>
                                {
                                    warn!(
                                        "Node Watchdog | Could not send HTTP API request to node\n{err}\nPossibly because it is just starting"
                                    );
                                }
                                _ => {
                                    warn!(
                                        "Node Watchdog | Could not send HTTP API request to node\n{err}"
                                    );
                                }
                            }
                        }
                    }
                } else {
                    warn!(
                        "Node Watchdog | Could not send HTTP API request to node\nConversion of ip/domain and port rpc failed"
                    );
                }
            }
            // do not use more than 1 second for the loop
            sleep_end_loop(now, ProcessName::Node.log_name()).await;
        }

        // 5. If loop broke, we must be done here.
        info!("Node Watchdog | Watchdog thread exiting... Goodbye!");
        // sleep
    }
}
#[derive(Clone)]
pub struct PubNodeApi {
    pub output: String,
    pub uptime: HumanTime,
    pub blockheight: HumanNumber,
    pub difficulty: HumanNumber,
    pub database_size: String,
    pub free_space: String,
    pub nettype: String,
    pub outgoing_connections: u16,
    pub incoming_connections: u16,
    pub status: String,
    pub synchronized: bool,
}
impl Default for PubNodeApi {
    fn default() -> Self {
        Self::new()
    }
}

impl PubNodeApi {
    pub fn new() -> Self {
        Self {
            output: String::new(),
            uptime: HumanTime::new(),
            blockheight: HumanNumber::unknown(),
            difficulty: HumanNumber::unknown(),
            database_size: HumanNumber::unknown().to_string(),
            free_space: HumanNumber::unknown().to_string(),
            nettype: String::from("???"),
            outgoing_connections: 0,
            incoming_connections: 0,
            status: String::from("Offline"),
            synchronized: false,
        }
    }
    pub fn combine_gui_pub_api(gui_api: &mut Self, pub_api: &mut Self) {
        let output = std::mem::take(&mut gui_api.output);
        let buf = std::mem::take(&mut pub_api.output);
        *gui_api = Self {
            output,
            ..pub_api.clone()
        };
        if !buf.is_empty() {
            gui_api.output.push_str(&buf);
        }
    }
    fn update_from_priv(public: &Arc<Mutex<Self>>, private: PrivNodeApi) {
        let mut public = public.lock().unwrap();
        *public = Self {
            blockheight: HumanNumber::from_u64(private.result.height),
            difficulty: HumanNumber::from_u64(private.result.difficulty),
            database_size: Byte::from(private.result.database_size).to_string(),
            // free space can be unavailable if the node was started with a restricted rpc.
            // In this case 18 exa will be reported.
            // If that's the case, it means the user did start the node with restricted rpc,
            // so it should be aware of what this means.
            // A noob user that doesn't know what an rpc interface is should not see
            // this message.
            free_space: if private.result.free_space >= 18_000_000_000_000_000_000 {
                "Restricted RPC".to_string()
            } else {
                Byte::from(private.result.free_space).to_string()
            },
            nettype: private.result.nettype,
            outgoing_connections: private.result.outgoing_connections_count,
            incoming_connections: private.result.incoming_connections_count,
            status: private.result.status,
            synchronized: private.result.synchronized,
            ..std::mem::take(&mut *public)
        }
    }
    pub fn update_from_output(
        public: &Arc<Mutex<Self>>,
        output_pub: Option<&Arc<Mutex<String>>>,
        elapsed: std::time::Duration,
    ) {
        // 1. Take the process's current output buffer and combine it with Pub (if not empty)
        let mut output_pub = output_pub.map(|output| output.lock().unwrap());

        {
            let mut public = public.lock().unwrap();
            if let Some(output) = output_pub.as_mut().filter(|output| !output.is_empty()) {
                public.output.push_str(&std::mem::take(&mut **output));
            }
            // Update uptime
            public.uptime = HumanTime::into_human(elapsed);
        }
    }
}
// A hung monerod takes a request and never answers. A syncing one can take seconds.
const RPC_TIMEOUT: Duration = Duration::from_secs(15);

fn rpc_client(timeout: Duration) -> Client {
    Client::builder().timeout(timeout).build().unwrap()
}

#[derive(Deserialize, Serialize)]
struct PrivNodeApi {
    result: ResultNodeJson,
}
#[derive(Deserialize, Serialize)]
struct ResultNodeJson {
    pub height: u64,
    pub difficulty: u64,
    pub database_size: u64,
    pub free_space: u64,
    pub nettype: String,
    pub outgoing_connections_count: u16,
    pub incoming_connections_count: u16,
    pub status: String,
    pub synchronized: bool,
}
impl PrivNodeApi {
    async fn request_api(
        client: &Client,
        socket: &SocketAddr,
    ) -> std::result::Result<Self, anyhow::Error> {
        let adr = format!("http://{socket}/json_rpc");
        let private = client
            .post(adr)
            .body(r#"{"jsonrpc":"2.0","id":"0","method":"get_info"}"#)
            .send()
            .await?
            .json::<PrivNodeApi>()
            .await?;
        Ok(private)
    }
}
#[derive(Debug, Clone)]
pub struct ImgNode {
    pub rpc_port: u16,
    pub zmq_port: u16,
    pub api_host: String,
}

impl Default for ImgNode {
    fn default() -> Self {
        Self {
            rpc_port: NODE_RPC_PORT_DEFAULT,
            zmq_port: NODE_ZMQ_PORT_DEFAULT,
            // monerod binds its RPC to 127.0.0.1 by default.
            api_host: "127.0.0.1".to_string(),
        }
    }
}

impl ImgNode {
    pub fn new(state: &crate::disk::state::Node, mode: &StartOptionsMode) -> ImgNode {
        let bind_ip = match mode {
            StartOptionsMode::Simple => return ImgNode::default(),
            StartOptionsMode::Advanced => state.api_ip.as_str(),
            StartOptionsMode::Custom => values(&state.arguments, &["--rpc-bind-ip"])
                .last()
                .unwrap_or_default(),
        };
        let (rpc_port, zmq_port) = state.ports();
        ImgNode {
            rpc_port,
            zmq_port,
            api_host: rpc_host(bind_ip),
        }
    }
}

// The folder of a system-wide Node binary is closed to writes.
fn ban_list_option(binary: &Path, data_dir: &Path) -> Result<String, String> {
    ban_list_beside(binary).or_else(|beside| {
        ban_list_in(data_dir).map_err(|in_data_dir| format!("{beside}; {in_data_dir}"))
    })
}

// monerod runs in the folder of its binary and finds the file there by its name.
fn ban_list_beside(binary: &Path) -> Result<String, String> {
    let folder = binary
        .parent()
        .ok_or_else(|| format!("[{}] has no folder", binary.display()))?;
    written(&folder.join(BAN_LIST_FILE))?;
    Ok(BAN_LIST_FILE.to_string())
}

fn ban_list_in(data_dir: &Path) -> Result<String, String> {
    let file = data_dir.join(BAN_LIST_FILE);
    let path = monerod_path(&file, cfg!(windows))
        .ok_or_else(|| format!("the path [{}] cannot be given to monerod", file.display()))?;
    written(&file)?;
    Ok(path.to_string())
}

fn written(file: &Path) -> Result<(), String> {
    write_ban_list(file).map_err(|e| format!("write of [{}] failed: {e}", file.display()))
}

// monerod of Windows opens only the files of an ASCII path.
fn monerod_path(file: &Path, windows: bool) -> Option<&str> {
    file.to_str().filter(|path| !windows || path.is_ascii())
}

fn write_ban_list(file: &Path) -> std::io::Result<()> {
    if fs::read(file).is_ok_and(|written| holds_ban_list(&written)) {
        return Ok(());
    }
    let mut list = Vec::new();
    GzDecoder::new(BAN_LIST_GZ).read_to_end(&mut list)?;
    fs::write(file, list)
}

// gzip ends with the CRC32 and the length of the list, both little-endian.
fn holds_ban_list(written: &[u8]) -> bool {
    let mut crc = flate2::Crc::new();
    crc.update(written);
    let sums = [crc.sum().to_le_bytes(), crc.amount().to_le_bytes()];
    BAN_LIST_GZ.ends_with(sums.as_flattened())
}

fn rpc_host(bind_ip: &str) -> String {
    match localhost_ip(bind_ip) {
        // On Windows, a socket bound to :: takes IPv6 connections only. Elsewhere it takes IPv4
        // ones by default, and 127.0.0.1 reaches it even with IPv6 disabled.
        "::" if cfg!(windows) => "[::1]".to_string(),
        "" | "0.0.0.0" | "::" => "127.0.0.1".to_string(),
        ip if ip.contains(':') => format!("[{ip}]"),
        ip => ip.to_string(),
    }
}

// monerod binds its RPC to an address other machines can reach only with --confirm-external-bind.
pub fn external_bind(bind_ip: &str) -> bool {
    localhost_ip(bind_ip)
        .parse::<Ipv4Addr>()
        .is_ok_and(|ip| !ip.is_loopback())
}

pub fn spawn_local_outside_checker(tx: Arc<OnceLock<CheckLocalOutsideNode>>) {
    thread::spawn(move || check_local_node_outside(tx));
}

#[tokio::main]
async fn check_local_node_outside(tx: Arc<OnceLock<CheckLocalOutsideNode>>) {
    let ports = ProcessName::Node.ports_listen_sys();
    if !ports.is_empty() {
        let timeout = Duration::from_millis(1500);
        if let Some(zmq) = is_zmq_capable(SOCKET_MONERO_LOCAL_OUTSIDE.ip(), &ports, timeout).await {
            if let Some(rpc) = is_rpc_capable(
                SOCKET_MONERO_LOCAL_OUTSIDE.ip(),
                18081,
                &ports,
                timeout,
                &Client::new(),
            )
            .await
            {
                tx.set(CheckLocalOutsideNode::Valid(rpc, zmq)).unwrap();
            } else {
                tx.set(CheckLocalOutsideNode::NonValid).unwrap();
                warn!("Node | the detected node does not have a valid zmq port/response");
            }
        } else {
            tx.set(CheckLocalOutsideNode::NonValid).unwrap();
            warn!("Node | the detected node does not have a valid rpc port/response");
        }
    } else {
        tx.set(CheckLocalOutsideNode::None).unwrap();
    }
}

#[derive(Clone, Debug)]
pub enum CheckLocalOutsideNode {
    // rpc port, zmq port
    Valid(u16, u16),
    NonValid,
    None,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::{not_alive, shell};
    use std::path::PathBuf;

    // Runs the watchdog of `process` until the node ends.
    fn watch(
        process: &Arc<Mutex<Process>>,
        gui_api: &Arc<Mutex<PubNodeApi>>,
        (path, args): (PathBuf, Vec<String>),
    ) {
        let state = Node::default();
        Helper::spawn_node_watchdog(
            process,
            gui_api,
            &Arc::new(Mutex::new(PubNodeApi::new())),
            args,
            path,
            state.clone(),
            None,
            &Arc::new(Mutex::new(System::new())),
            ImgNode::new(&state, &StartOptionsMode::Simple),
            None,
        );
    }

    #[test]
    fn localhost_is_given_to_an_advanced_node_as_an_address() {
        let state = Node {
            api_ip: "localhost".to_string(),
            zmq_ip: "LocalHost".to_string(),
            zmq_port: "18083".to_string(),
            ..Node::default()
        };
        let args = Helper::build_node_args(&state, StartOptionsMode::Advanced);
        let value = |option| args.iter().skip_while(|arg| *arg != option).nth(1);
        assert_eq!(
            value("--rpc-bind-ip").map(String::as_str),
            Some("127.0.0.1")
        );
        let zmq = value("--zmq-pub").map(String::as_str);
        assert_eq!(zmq, Some("tcp://127.0.0.1:18083"));
    }

    #[test]
    fn an_rpc_bound_outside_this_machine_is_confirmed_once_the_user_acknowledged_it() {
        let confirms = |api_ip: &str, confirmed_external_bind| {
            let state = Node {
                api_ip: api_ip.to_string(),
                confirmed_external_bind,
                ..Node::default()
            };
            let args = Helper::build_node_args(&state, StartOptionsMode::Advanced);
            args.contains(&"--confirm-external-bind".to_string())
        };
        for ip in ["192.168.1.6", "0.0.0.0"] {
            assert!(confirms(ip, true), "{ip}");
            assert!(!confirms(ip, false), "{ip}");
        }
        for ip in ["127.0.0.1", "LocalHost", "::1"] {
            assert!(!confirms(ip, true), "{ip}");
        }
    }

    #[test]
    fn last_lines_of_the_node_come_before_its_exit_status() {
        let gui_api = Arc::new(Mutex::new(PubNodeApi::new()));
        watch(
            &not_alive(ProcessName::Node),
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
    fn lines_of_a_run_are_kept_for_the_console_only() {
        let process = not_alive(ProcessName::Node);
        watch(
            &process,
            &Arc::new(Mutex::new(PubNodeApi::new())),
            shell("echo line", "echo line"),
        );
        let process = process.lock().unwrap();
        assert!(process.output_parse.lock().unwrap().is_empty());
    }

    #[test]
    fn a_run_starts_without_the_output_of_the_previous_one() {
        let process = not_alive(ProcessName::Node);
        *process.lock().unwrap().output_pub.lock().unwrap() = "previous\n".to_string();
        *process.lock().unwrap().output_parse.lock().unwrap() = "previous\n".to_string();
        watch(
            &process,
            &Arc::new(Mutex::new(PubNodeApi::new())),
            (PathBuf::from("/"), Vec::new()),
        );
        let process = process.lock().unwrap();
        assert!(process.output_pub.lock().unwrap().is_empty());
        assert!(process.output_parse.lock().unwrap().is_empty());
    }

    const LIST: &[u8] = include_bytes!("../../assets/ban_list.txt");

    fn ban_list_of(args: &[String]) -> Option<&str> {
        let option = args.iter().position(|arg| arg == "--ban-list")?;
        args.get(option + 1).map(String::as_str)
    }

    fn advanced() -> Node {
        Node {
            simple: false,
            ..Node::default()
        }
    }

    fn folders() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (node, data) = (dir.path().join("node"), dir.path().join("data"));
        std::fs::create_dir(&node).unwrap();
        std::fs::create_dir(&data).unwrap();
        (dir, node, data)
    }

    fn simple(node: &Path, data: &Path) -> (Vec<String>, Option<String>) {
        let binary = node.join("monerod");
        Helper::launch_args(&Node::default(), StartOptionsMode::Simple, &binary, data)
    }

    fn ban_list_files(folders: [&Path; 2]) -> Vec<PathBuf> {
        let files = folders.map(|folder| folder.join(BAN_LIST_FILE));
        files.into_iter().filter(|file| file.exists()).collect()
    }

    #[test]
    fn node_in_simple_mode_starts_with_the_embedded_ban_list_of_its_folder() {
        let (_dir, node, data) = folders();
        let (args, off) = simple(&node, &data);
        assert_eq!(ban_list_of(&args), Some(BAN_LIST_FILE));
        assert_eq!(std::fs::read(node.join(BAN_LIST_FILE)).unwrap(), LIST);
        assert!(!data.join(BAN_LIST_FILE).exists());
        assert!(args.contains(&"--prune-blockchain".to_string()), "{args:?}");
        assert_eq!(off, None);
    }

    #[test]
    fn node_in_advanced_mode_starts_with_the_ban_list_unless_turned_off() {
        let (_dir, node, data) = folders();
        let binary = node.join("monerod");
        let mut state = advanced();
        let (args, _) = Helper::launch_args(&state, StartOptionsMode::Advanced, &binary, &data);
        assert_eq!(ban_list_of(&args), Some(BAN_LIST_FILE));
        assert_eq!(std::fs::read(node.join(BAN_LIST_FILE)).unwrap(), LIST);
        state.ban_list = false;
        let (_dir, node, data) = folders();
        let binary = node.join("monerod");
        let (args, off) = Helper::launch_args(&state, StartOptionsMode::Advanced, &binary, &data);
        assert_eq!(ban_list_of(&args), None);
        assert_eq!(ban_list_files([&node, &data]), [] as [PathBuf; 0]);
        assert_eq!(off, None);
    }

    #[test]
    fn node_with_custom_options_starts_with_these_options_only() {
        let (_dir, node, data) = folders();
        let state = Node {
            arguments: "--offline".to_string(),
            ..advanced()
        };
        let binary = node.join("monerod");
        let (args, off) = Helper::launch_args(&state, StartOptionsMode::Custom, &binary, &data);
        assert_eq!(args, ["--offline"]);
        assert_eq!(ban_list_files([&node, &data]), [] as [PathBuf; 0]);
        assert_eq!(off, None);
    }

    fn custom(options: &str, node: &Path, data: &Path) -> (Vec<String>, Option<String>) {
        let state = Node {
            arguments: options.to_string(),
            ..advanced()
        };
        let binary = node.join("monerod");
        Helper::launch_args(&state, StartOptionsMode::Custom, &binary, data)
    }

    fn custom_options_with_the_ban_list() -> [String; 2] {
        ["--ban-list ", "--ban-list="].map(|option| format!("{option}{BAN_LIST_FILE} --offline"))
    }

    #[test]
    fn custom_options_naming_the_ban_list_of_gupax_get_its_file() {
        for options in custom_options_with_the_ban_list() {
            let (_dir, node, data) = folders();
            let (args, off) = custom(&options, &node, &data);
            assert_eq!(args, ["--ban-list", BAN_LIST_FILE, "--offline"]);
            assert_eq!(std::fs::read(node.join(BAN_LIST_FILE)).unwrap(), LIST);
            assert_eq!(off, None);
        }
    }

    #[test]
    fn custom_options_naming_another_ban_list_stay_as_written() {
        let (_dir, node, data) = folders();
        let (args, off) = custom("--ban-list own.txt", &node, &data);
        assert_eq!(args, ["--ban-list", "own.txt"]);
        assert_eq!(ban_list_files([&node, &data]), [] as [PathBuf; 0]);
        assert_eq!(off, None);
    }

    #[test]
    fn ban_list_option_of_a_node_folder_closed_to_writes_names_the_file_of_the_data_directory() {
        for options in custom_options_with_the_ban_list() {
            let (_dir, node, data) = folders();
            let (args, off) = custom(&options, &node.join("missing"), &data);
            let file = data.join(BAN_LIST_FILE).display().to_string();
            assert_eq!(args, ["--ban-list", &file, "--offline"]);
            assert_eq!(off, None);
        }
    }

    #[test]
    fn ban_list_option_leaves_the_options_when_its_file_cannot_be_written() {
        for options in custom_options_with_the_ban_list() {
            let (_dir, node, data) = folders();
            let (args, off) = custom(&options, &node.join("missing"), &data.join("missing"));
            assert_eq!(args, ["--offline"]);
            assert!(off.is_some());
        }
    }

    #[test]
    fn ban_list_file_changed_on_disk_holds_the_embedded_list_at_the_next_start() {
        let (_dir, node, data) = folders();
        let file = node.join(BAN_LIST_FILE);
        let mut same_length = LIST.to_vec();
        *same_length.last_mut().unwrap() = b' ';
        for changed in [b"192.0.2.1\n".to_vec(), same_length] {
            std::fs::write(&file, changed).unwrap();
            simple(&node, &data);
            assert_eq!(std::fs::read(&file).unwrap(), LIST);
        }
    }

    #[test]
    fn ban_list_file_holding_the_embedded_list_is_left_untouched() {
        let (_dir, node, data) = folders();
        let file = node.join(BAN_LIST_FILE);
        simple(&node, &data);
        let written = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let opened = std::fs::File::options().write(true).open(&file).unwrap();
        opened.set_modified(written).unwrap();
        drop(opened);
        let (args, _) = simple(&node, &data);
        assert!(ban_list_of(&args).is_some());
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            written
        );
    }

    #[test]
    fn ban_list_that_the_user_keeps_beside_the_node_is_left_as_is() {
        let (_dir, node, data) = folders();
        // The name of the list in its repository.
        let own = node.join("ban_list.txt");
        std::fs::write(&own, "192.0.2.1\n").unwrap();
        simple(&node, &data);
        assert_eq!(std::fs::read_to_string(own).unwrap(), "192.0.2.1\n");
    }

    #[test]
    fn node_in_a_folder_closed_to_writes_starts_with_the_ban_list_of_the_data_directory() {
        let (_dir, node, data) = folders();
        let (args, off) = simple(&node.join("missing"), &data);
        let file = data.join(BAN_LIST_FILE);
        assert_eq!(ban_list_of(&args).map(Path::new), Some(file.as_path()));
        assert_eq!(std::fs::read(file).unwrap(), LIST);
        assert_eq!(off, None);
    }

    #[test]
    fn node_starts_without_the_ban_list_when_its_file_cannot_be_written() {
        let (_dir, node, data) = folders();
        let (node, data) = (node.join("missing"), data.join("missing"));
        let (args, off) = simple(&node, &data);
        assert_eq!(ban_list_of(&args), None);
        assert!(args.contains(&"--prune-blockchain".to_string()), "{args:?}");
        let off = off.expect("no reason");
        for folder in [node, data] {
            let file = folder.join(BAN_LIST_FILE).display().to_string();
            assert!(off.contains(&file), "{off}");
        }
    }

    #[test]
    fn monerod_of_windows_gets_an_ascii_path_only() {
        let accented = Path::new(r"C:\Users\Jürgen\AppData\Roaming\Gupax\ban_list.txt");
        assert_eq!(monerod_path(accented, true), None);
        assert_eq!(monerod_path(accented, false), accented.to_str());
        let spaced = Path::new(r"C:\Users\John Doe\AppData\Roaming\Gupax\ban_list.txt");
        assert_eq!(monerod_path(spaced, true), spaced.to_str());
    }

    #[cfg(unix)]
    #[test]
    fn monerod_gets_no_path_that_is_not_unicode() {
        use std::os::unix::ffi::OsStrExt;
        let file = std::ffi::OsStr::from_bytes(b"/home/\xff/gupax/ban_list.txt");
        assert_eq!(monerod_path(Path::new(file), false), None);
    }

    #[test]
    fn node_in_an_accented_folder_starts_with_the_ban_list() {
        let (_dir, node, data) = folders();
        let node = node.join("données");
        std::fs::create_dir(&node).unwrap();
        let (args, off) = simple(&node, &data);
        assert_eq!(ban_list_of(&args), Some(BAN_LIST_FILE));
        assert_eq!(off, None);
    }

    #[test]
    fn ban_list_of_an_accented_data_directory_is_used_except_on_windows() {
        let (_dir, node, data) = folders();
        let data = data.join("données");
        std::fs::create_dir(&data).unwrap();
        let (args, off) = simple(&node.join("missing"), &data);
        assert_eq!(ban_list_of(&args).is_none(), cfg!(windows), "{args:?}");
        assert_eq!(off.is_some(), cfg!(windows), "{off:?}");
        assert_eq!(data.join(BAN_LIST_FILE).exists(), !cfg!(windows));
    }

    #[cfg(unix)]
    fn helper() -> Arc<Mutex<Helper>> {
        use crate::disk::gupax_p2pool_api::GupaxP2poolApi;
        use crate::helper::p2pool::{ImgP2pool, PubP2poolApi};
        use crate::helper::xrig::xmrig::{ImgXmrig, PubXmrigApi};
        use crate::helper::xrig::xmrig_proxy::{ImgProxy, PubXmrigProxyApi};
        Arc::new(Mutex::new(Helper::new(
            Instant::now(),
            Arc::new(Mutex::new(crate::helper::sys_info::Sys::new())),
            not_alive(ProcessName::P2pool),
            not_alive(ProcessName::Xmrig),
            not_alive(ProcessName::XmrigProxy),
            not_alive(ProcessName::Xvb),
            not_alive(ProcessName::Node),
            Arc::new(Mutex::new(PubP2poolApi::new())),
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(crate::helper::xvb::PubXvbApi::new())),
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(PubNodeApi::new())),
            Arc::new(Mutex::new(ImgNode::default())),
            Arc::new(Mutex::new(ImgP2pool::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            Arc::new(Mutex::new(ImgProxy::new())),
            Arc::new(Mutex::new(GupaxP2poolApi::new())),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(false)),
            Arc::new(Mutex::new(false)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(System::new())),
            Arc::new(Mutex::new(crate::helper::notification::NotificationApi {
                notifications: vec![],
            })),
        )))
    }

    #[cfg(unix)]
    fn console_of_started_node(node: &Path, data: &Path) -> String {
        let binary = node.join("monerod");
        // The script prints its start options, then the file of its ban list option. One written
        // here may still be open in a forked test process, which fails its start.
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/node/monerod");
        std::os::unix::fs::symlink(script, &binary).unwrap();
        let helper = helper();
        Helper::start_node(&helper, &Node::default(), &binary, data);
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_node);
        let started = Instant::now();
        loop {
            let console = gui_api.lock().unwrap().output.clone();
            if console.contains("Node stopped") {
                return console;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "{console}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    #[test]
    fn started_node_reads_the_ban_list_of_its_folder_by_its_name() {
        let (_dir, node, data) = folders();
        let console = console_of_started_node(&node, &data);
        let option = format!("--ban-list {BAN_LIST_FILE}\n");
        assert!(console.contains(&option), "{console}");
        let list = std::str::from_utf8(LIST).unwrap();
        assert!(console.contains(list), "{console}");
    }

    #[cfg(unix)]
    #[test]
    fn console_of_a_node_started_without_its_ban_list_tells_why() {
        let (_dir, node, data) = folders();
        // A folder under the name of the file refuses the write, whoever runs the test.
        std::fs::create_dir(node.join(BAN_LIST_FILE)).unwrap();
        let data = data.join("missing");
        let console = console_of_started_node(&node, &data);
        assert!(!console.contains("--ban-list"), "{console}");
        let told = console.find("without the ban list").expect(&console);
        for folder in [node, data] {
            let file = folder.join(BAN_LIST_FILE).display().to_string();
            assert!(console[told..].contains(&file), "{console}");
        }
    }

    #[test]
    fn ban_list_is_embedded_compressed() {
        assert!(BAN_LIST_GZ.len() < LIST.len());
    }

    #[test]
    fn ban_list_holds_only_lines_that_monerod_reads() {
        let list = std::str::from_utf8(LIST).unwrap();
        let mut banned = 0;
        for line in list.lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let subnet = line.split_once('/').is_some_and(|(ip, bits)| {
                ip.parse::<std::net::Ipv4Addr>().is_ok() && bits.parse().is_ok_and(|b: u8| b <= 32)
            });
            assert!(subnet || line.parse::<std::net::IpAddr>().is_ok(), "{line}");
            banned += 1;
        }
        assert_ne!(banned, 0);
    }

    #[test]
    fn the_rpc_of_the_node_is_asked_where_its_options_bind_it() {
        let state = Node {
            api_ip: "192.168.1.5".to_string(),
            arguments: "--rpc-bind-ip 192.168.1.6".to_string(),
            ..Node::default()
        };
        let host = |state: &Node, mode| ImgNode::new(state, &mode).api_host;
        assert_eq!(host(&state, StartOptionsMode::Simple), "127.0.0.1");
        assert_eq!(host(&state, StartOptionsMode::Advanced), "192.168.1.5");
        assert_eq!(host(&state, StartOptionsMode::Custom), "192.168.1.6");
        let state = Node {
            api_ip: "0.0.0.0".to_string(),
            arguments: "--rpc-bind-ip localhost".to_string(),
            ..Node::default()
        };
        assert_eq!(host(&state, StartOptionsMode::Advanced), "127.0.0.1");
        assert_eq!(host(&state, StartOptionsMode::Custom), "127.0.0.1");
        let state = Node {
            arguments: "--rpc-bind-port 18089".to_string(),
            ..state
        };
        assert_eq!(host(&state, StartOptionsMode::Custom), "127.0.0.1");
        let state = Node {
            arguments: "--rpc-bind-ip ::".to_string(),
            ..Node::default()
        };
        let any = if cfg!(windows) { "[::1]" } else { "127.0.0.1" };
        assert_eq!(host(&state, StartOptionsMode::Custom), any);
        let state = Node {
            api_ip: "::1".to_string(),
            arguments: "--rpc-bind-ip ::1".to_string(),
            ..Node::default()
        };
        assert_eq!(host(&state, StartOptionsMode::Advanced), "[::1]");
        assert_eq!(host(&state, StartOptionsMode::Custom), "[::1]");
    }

    #[test]
    fn the_rpc_of_the_node_is_asked_where_its_options_written_with_equals_signs_bind_it() {
        let state = Node {
            simple: false,
            arguments:
                "--rpc-bind-ip=192.168.1.7 --rpc-bind-port=18089 --zmq-pub=tcp://192.168.1.7:18084"
                    .to_string(),
            ..Node::default()
        };
        let img = ImgNode::new(&state, &StartOptionsMode::Custom);
        let address = (img.api_host.as_str(), img.rpc_port, img.zmq_port);
        assert_eq!(address, ("192.168.1.7", 18089, 18084));
        assert_eq!(state.ports(), (18089, 18084));
    }

    #[test]
    fn the_rpc_of_a_node_on_a_test_network_is_asked_at_the_port_of_that_network() {
        for (arguments, port) in [
            ("--testnet", 28081),
            ("--stagenet --zmq-pub tcp://127.0.0.1:38083", 38081),
            ("--rpc-bind-port 18089 --stagenet", 18089),
            ("--testnet --rpc-bind-port=18089", 18089),
        ] {
            let state = Node {
                simple: false,
                arguments: arguments.to_string(),
                ..Node::default()
            };
            let img = ImgNode::new(&state, &StartOptionsMode::Custom);
            assert_eq!((img.rpc_port, state.ports().0), (port, port), "{arguments}");
        }
    }

    #[test]
    fn the_zmq_port_of_a_node_also_publishing_on_ipc_is_its_tcp_port() {
        let state = Node {
            simple: false,
            arguments: "--zmq-pub tcp://127.0.0.1:18084 --zmq-pub ipc:///run/monerod/zmq.sock"
                .to_string(),
            ..Node::default()
        };
        let img = ImgNode::new(&state, &StartOptionsMode::Custom);
        assert_eq!((img.zmq_port, state.ports().1), (18084, 18084));
    }

    #[test]
    fn the_rpc_is_asked_at_the_host_of_the_image() {
        let rpc = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let img = ImgNode {
            rpc_port: rpc.local_addr().unwrap().port(),
            ..ImgNode::default()
        };
        let (asked, ask) = std::sync::mpsc::channel();
        thread::spawn(move || asked.send(rpc.accept().is_ok()));
        // An RPC bind IP the node did not start with.
        let state = Node {
            api_ip: String::new(),
            ..Node::default()
        };
        // Runs until it is stopped.
        let (path, args) = shell("ping -n 30 127.0.0.1 >nul", "exec sleep 30");
        let process = not_alive(ProcessName::Node);
        let watchdog = thread::spawn({
            let process = Arc::clone(&process);
            move || {
                Helper::spawn_node_watchdog(
                    &process,
                    &Arc::new(Mutex::new(PubNodeApi::new())),
                    &Arc::new(Mutex::new(PubNodeApi::new())),
                    args,
                    path,
                    state,
                    None,
                    &Arc::new(Mutex::new(System::new())),
                    img,
                    None,
                )
            }
        });
        let asked = ask.recv_timeout(Duration::from_secs(10));
        Process::raise(&process, ProcessSignal::Stop);
        watchdog.join().unwrap();
        assert_eq!(asked, Ok(true));
    }

    #[test]
    fn a_starting_node_counts_as_alive_only_once_its_image_is_written() {
        let img_p2pool = Arc::new(Mutex::new(crate::helper::p2pool::ImgP2pool::new()));
        let helper = Arc::new(Mutex::new(crate::helper::helper_with(img_p2pool)));
        let img = Arc::clone(&helper.lock().unwrap().img_node);
        let process = Arc::clone(&helper.lock().unwrap().node);
        let state = Node {
            simple: false,
            api_port: "18089".to_string(),
            ..Node::default()
        };
        // The start waits on the process held here to set it Middle.
        let held = process.lock().unwrap();
        let data_dir = tempfile::tempdir().unwrap();
        let start = thread::spawn(move || {
            Helper::start_node(&helper, &state, Path::new("/"), data_dir.path())
        });
        crate::helper::within(move || {
            while img.lock().unwrap().rpc_port != 18089 {
                thread::sleep(Duration::from_millis(10));
            }
        });
        drop(held);
        start.join().unwrap();
    }

    #[test]
    fn a_start_request_of_the_node_keeps_only_the_commands_typed_since_a_restart_request() {
        for (state, kept) in [(ProcessState::Dead, 0), (ProcessState::Waiting, 1)] {
            let img_p2pool = Arc::new(Mutex::new(crate::helper::p2pool::ImgP2pool::new()));
            let helper = Arc::new(Mutex::new(crate::helper::helper_with(img_p2pool)));
            let process = Arc::clone(&helper.lock().unwrap().node);
            process.lock().unwrap().state = state;
            process.lock().unwrap().input = vec!["status".to_string()];
            let path = Path::new(crate::helper::NOT_A_BINARY);
            let data_dir = tempfile::tempdir().unwrap();
            Helper::start_node(&helper, &Node::default(), path, data_dir.path());
            assert_eq!(process.lock().unwrap().input.len(), kept, "{state:?}");
        }
    }

    #[test]
    fn a_node_that_gupax_did_not_start_gets_its_uptime() {
        let public = Arc::new(Mutex::new(PubNodeApi::new()));
        let elapsed = Duration::from_secs(90);
        PubNodeApi::update_from_output(&public, None, elapsed);
        let uptime = public.lock().unwrap().uptime.clone();
        assert_eq!(uptime, HumanTime::into_human(elapsed));
    }

    #[tokio::test]
    async fn an_rpc_request_fails_once_the_node_took_too_long_to_answer() {
        // Takes the request and never answers.
        let rpc = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let socket = rpc.local_addr().unwrap();
        let client = rpc_client(Duration::from_millis(50));
        let request = PrivNodeApi::request_api(&client, &socket);
        let late = tokio::time::timeout(Duration::from_secs(2), request).await;
        let late = late.expect("the request has no time limit").err().unwrap();
        let late = late.downcast_ref::<reqwest::Error>().unwrap();
        assert!(late.is_timeout(), "{late}");
    }

    #[tokio::test]
    async fn the_rpc_of_a_node_on_an_ipv6_address_is_asked_at_a_valid_url() {
        let socket = "[::1]:9".parse().unwrap();
        // Port 9 refuses the request or never answers it: either way it left the URL builder.
        let client = Client::builder()
            .timeout(Duration::from_secs(1))
            .build()
            .unwrap();
        let err = PrivNodeApi::request_api(&client, &socket).await;
        let err = err.err().unwrap();
        let err = err.downcast_ref::<reqwest::Error>().unwrap();
        assert!(!err.is_builder(), "{err}");
    }

    // Runs the watchdog of a node whose RPC is `rpc` until the node is stopped.
    fn watched(rpc: &mockito::ServerGuard) -> (Arc<Mutex<Process>>, thread::JoinHandle<()>) {
        let img = ImgNode {
            rpc_port: rpc.socket_address().port(),
            ..ImgNode::default()
        };
        let (path, args) = shell("ping -n 30 127.0.0.1 >nul", "exec sleep 30");
        let process = not_alive(ProcessName::Node);
        let watchdog = thread::spawn({
            let process = Arc::clone(&process);
            move || {
                Helper::spawn_node_watchdog(
                    &process,
                    &Arc::new(Mutex::new(PubNodeApi::new())),
                    &Arc::new(Mutex::new(PubNodeApi::new())),
                    args,
                    path,
                    Node::default(),
                    None,
                    &Arc::new(Mutex::new(System::new())),
                    img,
                    None,
                )
            }
        });
        (process, watchdog)
    }

    fn info(rpc: &mut mockito::ServerGuard, synchronized: bool) -> mockito::Mock {
        let result = ResultNodeJson {
            height: 1,
            difficulty: 1,
            database_size: 1,
            free_space: 1,
            nettype: "mainnet".to_string(),
            outgoing_connections_count: 1,
            incoming_connections_count: 0,
            status: "OK".to_string(),
            synchronized,
        };
        let info = serde_json::to_string(&PrivNodeApi { result }).unwrap();
        rpc.mock("POST", "/json_rpc").with_body(info).create()
    }

    fn wait_for(process: &Arc<Mutex<Process>>, state: ProcessState) {
        let process = Arc::clone(process);
        crate::helper::within(move || {
            while process.lock().unwrap().state != state {
                thread::sleep(Duration::from_millis(10));
            }
        });
    }

    #[test]
    fn the_state_of_a_running_node_follows_the_answers_of_its_rpc() {
        let mut rpc = mockito::Server::new();
        let synchronized = info(&mut rpc, true);
        let (process, watchdog) = watched(&rpc);
        wait_for(&process, ProcessState::Alive);
        synchronized.remove();
        wait_for(&process, ProcessState::Unresponsive);
        // Its buttons stay those of a running node.
        assert!(process.lock().unwrap().is_alive());
        info(&mut rpc, false);
        wait_for(&process, ProcessState::Syncing);
        Process::raise(&process, ProcessSignal::Stop);
        watchdog.join().unwrap();
    }

    #[test]
    fn a_starting_node_keeps_its_state_while_its_rpc_is_closed() {
        let mut rpc = mockito::Server::new();
        let closed = rpc.mock("POST", "/json_rpc").with_status(500);
        let closed = closed.expect_at_least(2).create();
        let (process, watchdog) = watched(&rpc);
        // The second request follows the pass that read the first answer.
        crate::helper::within(move || {
            while !closed.matched() {
                thread::sleep(Duration::from_millis(10));
            }
        });
        assert_eq!(process.lock().unwrap().state, ProcessState::Syncing);
        Process::raise(&process, ProcessSignal::Stop);
        watchdog.join().unwrap();
    }
}
