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

// This file represents the "helper" thread, which is the full separate thread
// that runs alongside the main [App] GUI thread. It exists for the entire duration
// of Gupax so that things can be handled without locking up the GUI thread.
//
// This thread is a continual 1 second loop, collecting available jobs on the
// way down and (if possible) asynchronously executing them at the very end.
//
// The main GUI thread will interface with this thread by mutating the Arc<Mutex>'s
// found here, e.g: User clicks [Stop P2Pool] -> Arc<Mutex<ProcessSignal> is set
// indicating to this thread during its loop: "I should stop P2Pool!", e.g:
//
//     if p2pool.lock().unwrap().signal == ProcessSignal::Stop {
//         stop_p2pool(),
//     }
//
// This also includes all things related to handling the child processes (P2Pool/XMRig):
// piping their stdout/stderr/stdin, accessing their APIs (HTTP + disk files), etc.

use crate::components::gupax::FileType;
use crate::components::update::{NODE_BINARY, P2POOL_BINARY, XMRIG_BINARY, XMRIG_PROXY_BINARY};
use crate::helper::notification::NotificationApi;
use crate::helper::sys_info::Sys;
//---------------------------------------------------------------------------------------------------- Import
use crate::helper::xrig::xmrig_proxy::PubXmrigProxyApi;
use crate::helper::{
    p2pool::{ImgP2pool, PubP2poolApi},
    xrig::{xmrig::ImgXmrig, xmrig::PubXmrigApi},
};
// use crate::utils::errors::process_running;
use crate::{constants::*, disk::gupax_p2pool_api::GupaxP2poolApi, human::*, macros::*};
use derive_more::derive::Display;
use enclose::enc;
use log::*;
use node::{ImgNode, PubNodeApi};
use port_check::is_port_reachable_with_timeout;
use readable::up::Uptime;
use serde::{Deserialize, Serialize};
use std::fmt::{Display, Write};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::process::{Child, ExitStatus};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::*,
};
use strum::{EnumCount, EnumIter};
use sysinfo::{Pid, ProcessRefreshKind, System};
use xrig::xmrig_proxy::ImgProxy;

use self::xvb::{PubXvbApi, nodes::Pool};
pub mod crawler;
pub mod node;
pub mod notification;
pub mod p2pool;
pub mod payout_sync;
pub mod sys_info;
pub mod tests;
pub mod xrig;
pub mod xvb;

//---------------------------------------------------------------------------------------------------- Constants
// The max amount of bytes of process output we are willing to
// hold in memory before it's too much and we need to reset.
const MAX_GUI_OUTPUT_BYTES: usize = 500_000;
// Just a little leeway so a reset will go off before the [String] allocates more memory.
const GUI_OUTPUT_LEEWAY: usize = MAX_GUI_OUTPUT_BYTES - 1000;

// Some constants for generating hashrate/difficulty.
const MONERO_BLOCK_TIME_IN_SECONDS: u64 = 120;

// Length of one pass of a loop that watches a process or a state.
const LOOP_TIME: Duration = if cfg!(test) {
    Duration::from_millis(1)
} else {
    SECOND
};

// Time between two looks at what a start waits for.
const START_POLL: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 100 });

//---------------------------------------------------------------------------------------------------- [Helper] Struct
// A meta struct holding all the data that gets processed in this thread
pub struct Helper {
    pub instant: Instant,                             // Gupax start as an [Instant]
    pub uptime: HumanTime,                            // Gupax uptime formatting for humans
    pub pub_sys: Arc<Mutex<Sys>>, // The public API for [sysinfo] that the [Status] tab reads from
    pub p2pool: Arc<Mutex<Process>>, // P2Pool process state
    pub node: Arc<Mutex<Process>>, // P2Pool process state
    pub xmrig: Arc<Mutex<Process>>, // XMRig process state
    pub xmrig_proxy: Arc<Mutex<Process>>, // XMRig process state
    pub xvb: Arc<Mutex<Process>>, // XvB process state
    pub gui_api_p2pool: Arc<Mutex<PubP2poolApi>>, // P2Pool API state (for GUI thread)
    pub gui_api_xmrig: Arc<Mutex<PubXmrigApi>>, // XMRig API state (for GUI thread)
    pub gui_api_xp: Arc<Mutex<PubXmrigProxyApi>>, // XMRig-Proxy API state (for GUI thread)
    pub gui_api_xvb: Arc<Mutex<PubXvbApi>>, // XMRig API state (for GUI thread)
    pub gui_api_node: Arc<Mutex<PubNodeApi>>, // Node API state (for GUI thread)
    pub img_node: Arc<Mutex<ImgNode>>, // A static "image" of the data the Node started with
    pub img_p2pool: Arc<Mutex<ImgP2pool>>, // A static "image" of the data P2Pool started with
    pub img_xmrig: Arc<Mutex<ImgXmrig>>, // The data XMRig started with and its thread count
    pub img_proxy: Arc<Mutex<ImgProxy>>, // The data XMRig-Proxy started with and the config changes sent to it
    pub_api_p2pool: Arc<Mutex<PubP2poolApi>>, // P2Pool API state (for Helper/P2Pool thread)
    pub_api_xmrig: Arc<Mutex<PubXmrigApi>>, // XMRig API state (for Helper/XMRig thread)
    pub_api_xp: Arc<Mutex<PubXmrigProxyApi>>, // XMRig-Proxy API state (for Helper/XMRig-Proxy thread)
    pub_api_node: Arc<Mutex<PubNodeApi>>,     // Node API state (for Helper/Node thread)
    pub_api_xvb: Arc<Mutex<PubXvbApi>>,       // XvB API state (for Helper/XvB thread)
    pub gupax_p2pool_api: Arc<Mutex<GupaxP2poolApi>>, //
    pub ip_public: Arc<Mutex<Option<Ipv4Addr>>>,
    pub ip_public_v6: Arc<Mutex<Option<Ipv6Addr>>>,
    pub ip_local: Arc<Mutex<Option<IpAddr>>>,
    pub proxy_port_reachable: Arc<Mutex<bool>>,
    pub proxy_port_reachable_v6: Arc<Mutex<bool>>,
    // consider it true if it is Some
    pub ports_detected_local_node: Arc<Mutex<Option<(u16, u16)>>>,
    pub sys_info: Arc<Mutex<System>>,
    pub notifications_api: Arc<Mutex<NotificationApi>>,
}

// The communication between the data here and the GUI thread goes as follows:
// [GUI] <---> [Helper] <---> [Watchdog] <---> [Private Data only available here]
//
// Both [GUI] and [Helper] own their separate [Pub*Api] structs.
// Since P2Pool & XMRig will be updating their information out of sync,
// it's the helpers job to lock everything, and move the watchdog [Pub*Api]s
// on a 1-second interval into the [GUI]'s [Pub*Api] struct, atomically.

//---------------------------------------------------------------------------------------------------- [Process] Struct
// This holds all the state of a (child) process.
// The main GUI thread will use this to display console text, online state, etc.
#[allow(dead_code)]
#[derive(Debug)]
pub struct Process {
    pub name: ProcessName,     // P2Pool or XMRig?
    pub state: ProcessState,   // The state of the process (alive, dead, etc)
    pub signal: ProcessSignal, // Did the user click [Start/Stop/Restart]?
    pub external: bool,        // A detected Node that Gupax did not start
    pub threads: Option<u16>,  // A Threads slider change not yet sent to XMRig
    // STDIN Problem:
    //     - User can input many many commands in 1 second
    //     - The process loop only processes every 1 second
    //     - If there is only 1 [String] holding the user input,
    //       the user could overwrite their last input before
    //       the loop even has a chance to process their last command
    // STDIN Solution:
    //     - When the user inputs something, push it to a [Vec]
    //     - In the process loop, loop over every [Vec] element and
    //       send each one individually to the process stdin
    //
    pub input: Vec<String>,

    // The below are the handles to the actual child process.
    // [Simple] has no STDIN, but [Advanced] does. A PTY (pseudo-terminal) is
    // required for P2Pool/XMRig to open their STDIN pipe.
    //	child: Option<Arc<Mutex<Box<dyn portable_pty::Child + Send + std::marker::Sync>>>>, // STDOUT/STDERR is combined automatically thanks to this PTY, nice
    //	stdin: Option<Box<dyn portable_pty::MasterPty + Send>>, // A handle to the process's MasterPTY/STDIN

    // This is the process's private output [String], used by both [Simple] and [Advanced].
    // "parse" contains the output that will be parsed, then tossed out. "pub" will be written to
    // the same as parse, but it will be [swap()]'d by the "helper" thread into the GUIs [String].
    // The "helper" thread synchronizes this swap so that the data in here is moved there
    // roughly once a second. GUI thread never touches this.
    output_parse: Arc<Mutex<String>>,
    output_pub: Arc<Mutex<String>>,

    // Start time of process.
    start: std::time::Instant,

    // Pid of process if needed
    // Only used for Node for now to check if it still exist without an expensive operation, but can allow a lot more in the future by getting data about the process.
    pid: Option<Pid>,

    // Starts of P2Pool: the count identifies its current run.
    runs: u32,
}

//---------------------------------------------------------------------------------------------------- [Process] Impl
impl Process {
    pub fn new(name: ProcessName, _args: String, _path: PathBuf) -> Self {
        Self {
            name,
            state: ProcessState::Dead,
            signal: ProcessSignal::None,
            external: false,
            threads: None,
            start: Instant::now(),
            //			stdin: Option::None,
            //			child: Option::None,
            output_parse: Arc::new(Mutex::new(String::with_capacity(500))),
            output_pub: Arc::new(Mutex::new(String::with_capacity(500))),
            input: vec![String::new()],
            pid: None,
            runs: 0,
        }
    }

    #[inline]
    // Convenience functions
    pub fn is_alive(&self) -> bool {
        self.state == ProcessState::Alive
            || self.state == ProcessState::Middle
            || self.state == ProcessState::Syncing
            || self.state == ProcessState::NotMining
            || self.state == ProcessState::Unresponsive
    }

    #[inline]
    pub fn is_waiting(&self) -> bool {
        self.state == ProcessState::Middle || self.state == ProcessState::Waiting
    }

    // Whether a restart starts the process, None while its run ends. A Stop replaces the restart.
    pub fn restart_ready(&self) -> Option<bool> {
        if self.state == ProcessState::Waiting {
            Some(true)
        } else if self.signal == ProcessSignal::Restart {
            None
        } else {
            Some(false)
        }
    }

    // A signal reaches a watchdog only while the process runs, so the check and the writes share
    // one lock. Tells whether the signal will be carried out.
    pub fn raise(process: &Mutex<Process>, signal: ProcessSignal) -> bool {
        Self::raise_held(&mut process.lock().unwrap(), signal)
    }

    pub fn raise_held(process: &mut Process, signal: ProcessSignal) -> bool {
        let restart = signal == ProcessSignal::Restart;
        // The XvB loop keeps running while its requests fail.
        let exited = process.state == ProcessState::Dead
            || process.state == ProcessState::Failed && process.name != ProcessName::Xvb;
        // The thread of a pending restart starts the process. XvB also waits, with another
        // signal, while its loop checks its pool.
        let restarting =
            process.state == ProcessState::Waiting && process.signal == ProcessSignal::Restart;
        if exited {
            if restart {
                process.state = ProcessState::Waiting;
                process.signal = signal;
            }
            restart
        } else if restarting {
            // A second restart request is left to the pending one, which a Stop ends.
            if !restart {
                process.cancel_start();
            }
            !restart
        } else if restart && process.external {
            // Only its owner restarts a node that Gupax did not start.
            false
        } else {
            process.signal = signal;
            process.state = ProcessState::Middle;
            true
        }
    }

    // A restart request of the user. Tells whether its caller starts the process once the run
    // ended.
    pub fn request_restart(process: &Mutex<Process>, name: &str) -> bool {
        let mut process = process.lock().unwrap();
        process.drop_commands();
        let raised = Self::raise_held(&mut process, ProcessSignal::Restart);
        if !raised && process.state == ProcessState::Waiting {
            info!("{name} | Restart ... already pending");
        }
        raised
    }

    pub fn is_starting(&self) -> bool {
        self.state == ProcessState::Middle && self.signal == ProcessSignal::None
    }

    pub fn set_starting(&mut self) {
        self.drop_commands();
        self.state = ProcessState::Middle;
        self.reset_signal_on_start();
    }

    // The commands still queued were typed for the previous run. A restart request of the user
    // begins the queue of the next run, whose start request finds the process waiting.
    pub fn drop_commands(&mut self) {
        if self.state != ProcessState::Waiting {
            self.input.clear();
        }
    }

    // A Stop cancelled the start, which leaves no watchdog.
    pub fn cancel_start(&mut self) {
        self.state = ProcessState::Dead;
        self.signal = ProcessSignal::None;
    }

    /// Clear the signal once the child is spawned: a Restart is done by
    /// then, and a Stop raised while starting still has to be carried out.
    pub fn reset_signal_on_start(&mut self) {
        if self.signal != ProcessSignal::Stop {
            self.signal = ProcessSignal::None;
        }
    }

    // Lines left by the previous run would show in the console and state of the next one.
    pub fn clear_output(&self) {
        self.output_parse.lock().unwrap().clear();
        self.output_pub.lock().unwrap().clear();
    }
    pub fn _initialize_process_pid(&mut self, sys: Arc<Mutex<System>>) -> bool {
        if let Some(process) = sys
            .lock()
            .unwrap()
            .processes_by_exact_name(self.name.binary_name().as_ref())
            .next()
        {
            self.pid = Some(process.pid());
            return true;
        }
        false
    }
}

//---------------------------------------------------------------------------------------------------- [Process*] Enum
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub enum ProcessState {
    Alive, // Process is online, GREEN!
    #[default]
    Dead, // Process is dead, BLACK!
    Failed, // Process is dead AND exited with a bad code, RED!
    Middle, // Process is in the middle of something ([re]starting/stopping), YELLOW!
    Waiting, // Process was successfully killed by a restart, and is ready to be started again, YELLOW!

    // Only for P2Pool and XvB, ORANGE.
    // XvB: Xmrig or P2pool are not alive
    Syncing,

    // Only for XMRig and XvB, ORANGE.
    // XvB: token or address are invalid even if syntax correct
    NotMining,
    // XvB: if pool of XvB become unusable (ex: offline).
    // Node, RED: its process runs while its RPC stopped answering.
    Unresponsive,
}

impl ProcessState {
    // The state that a running process reports. A stop or restart in progress keeps its own.
    pub fn set_running(&mut self, state: ProcessState) {
        if *self != ProcessState::Middle {
            *self = state;
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum ProcessSignal {
    #[default]
    None,
    Stop,
    Restart,
    UpdatePools(Pool),
}

#[derive(
    Copy,
    Clone,
    Eq,
    PartialEq,
    Debug,
    Display,
    EnumIter,
    EnumCount,
    Serialize,
    Deserialize,
    Default,
    PartialOrd,
    Ord,
)]
pub enum ProcessName {
    Node,
    P2pool,
    // Its own spelling.
    #[display("XMRig")]
    Xmrig,
    #[display("Proxy")]
    XmrigProxy,
    #[default]
    Xvb,
}

/// Raises a process's stop flag; its watchdog kills the process.
pub type StopFn = fn(&Arc<Mutex<Helper>>);

impl ProcessName {
    pub const fn stop_fn(&self) -> StopFn {
        match self {
            ProcessName::Node => Helper::stop_node,
            ProcessName::P2pool => Helper::stop_p2pool,
            ProcessName::Xmrig => Helper::stop_xmrig,
            ProcessName::XmrigProxy => Helper::stop_xp,
            ProcessName::Xvb => Helper::stop_xvb,
        }
    }
    // The name that begins the log lines of the process.
    pub const fn log_name(&self) -> &'static str {
        match self {
            ProcessName::Node => "Node",
            ProcessName::P2pool => "P2Pool",
            ProcessName::Xmrig => "XMRig",
            ProcessName::XmrigProxy => "XMRig-Proxy",
            ProcessName::Xvb => "XvB",
        }
    }
    pub const fn binary_name(&self) -> &str {
        match self {
            ProcessName::Node => NODE_BINARY,
            ProcessName::P2pool => P2POOL_BINARY,
            ProcessName::Xmrig => XMRIG_BINARY,
            ProcessName::XmrigProxy => XMRIG_PROXY_BINARY,
            ProcessName::Xvb => "",
        }
    }
    pub const fn msg_binary_path_empty(&self) -> &str {
        match self {
            ProcessName::Node => NODE_PATH_EMPTY,
            ProcessName::P2pool => P2POOL_PATH_EMPTY,
            ProcessName::Xmrig => XMRIG_PATH_EMPTY,
            ProcessName::XmrigProxy => XMRIG_PROXY_PATH_EMPTY,
            ProcessName::Xvb => "",
        }
    }
    pub const fn msg_binary_path_not_file(&self) -> &str {
        match self {
            ProcessName::Node => NODE_PATH_NOT_FILE,
            ProcessName::P2pool => P2POOL_PATH_NOT_FILE,
            ProcessName::Xmrig => XMRIG_PATH_NOT_FILE,
            ProcessName::XmrigProxy => XMRIG_PROXY_PATH_NOT_FILE,
            ProcessName::Xvb => "",
        }
    }
    pub const fn msg_binary_path_invalid(&self) -> &str {
        match self {
            ProcessName::Node => NODE_PATH_NOT_VALID,
            ProcessName::P2pool => P2POOL_PATH_NOT_VALID,
            ProcessName::Xmrig => XMRIG_PATH_NOT_VALID,
            ProcessName::XmrigProxy => XMRIG_PROXY_PATH_NOT_VALID,
            ProcessName::Xvb => "",
        }
    }
    pub const fn msg_binary_path_not_executable(&self) -> &str {
        match self {
            ProcessName::Node => NODE_PATH_NOT_EXECUTABLE,
            ProcessName::P2pool => P2POOL_PATH_NOT_EXECUTABLE,
            ProcessName::Xmrig => XMRIG_PATH_NOT_EXECUTABLE,
            ProcessName::XmrigProxy => XMRIG_PROXY_PATH_NOT_EXECUTABLE,
            ProcessName::Xvb => "",
        }
    }
    pub const fn msg_binary_path_ok(&self) -> &str {
        match self {
            ProcessName::Node => NODE_PATH_OK,
            ProcessName::P2pool => P2POOL_PATH_OK,
            ProcessName::Xmrig => XMRIG_PATH_OK,
            ProcessName::XmrigProxy => XMRIG_PROXY_PATH_OK,
            ProcessName::Xvb => "",
        }
    }
    pub const fn msg_path_edit(&self) -> &str {
        match self {
            ProcessName::Node => GUPAX_PATH_NODE,
            ProcessName::P2pool => GUPAX_PATH_P2POOL,
            ProcessName::Xmrig => GUPAX_PATH_XMRIG,
            ProcessName::XmrigProxy => GUPAX_PATH_XMRIG_PROXY,
            ProcessName::Xvb => "",
        }
    }
    pub const fn msg_auto_help(&self) -> &str {
        match self {
            ProcessName::Node => GUPAX_AUTO_NODE,
            ProcessName::P2pool => GUPAX_AUTO_P2POOL,
            ProcessName::Xmrig => GUPAX_AUTO_XMRIG,
            ProcessName::XmrigProxy => GUPAX_AUTO_XMRIG_PROXY,
            ProcessName::Xvb => GUPAX_AUTO_XVB,
        }
    }
    pub const fn file_type(&self) -> Option<FileType> {
        match self {
            ProcessName::Node => Some(FileType::Node),
            ProcessName::P2pool => Some(FileType::P2pool),
            ProcessName::Xmrig => Some(FileType::Xmrig),
            ProcessName::XmrigProxy => Some(FileType::XmrigProxy),
            ProcessName::Xvb => None,
        }
    }
    pub const fn start_options_hint(&self) -> &str {
        match self {
            ProcessName::Node => NODE_START_OPTIONS_HINT,
            ProcessName::P2pool => P2POOL_START_OPTIONS_HINT,
            ProcessName::Xmrig | ProcessName::XmrigProxy => XMRIG_START_OPTIONS_HINT,
            ProcessName::Xvb => "",
        }
    }
    pub fn ports_listen_sys(&self) -> Vec<u16> {
        let mut ports = vec![];
        if let Ok(set) = listeners::get_all() {
            for listener in set.iter() {
                if listener.process.name == self.binary_name() {
                    ports.push(listener.socket.port());
                }
            }
        }
        ports
    }
    pub fn is_process_running(&self, sys: &mut System) -> bool {
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().without_tasks(),
        );
        sys.processes_by_exact_name(self.binary_name().as_ref())
            .next()
            .is_some()
    }
}

impl std::fmt::Display for ProcessState {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{self:#?}")
    }
}
impl std::fmt::Display for ProcessSignal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{self:#?}")
    }
}

//---------------------------------------------------------------------------------------------------- [Helper]
impl Helper {
    //---------------------------------------------------------------------------------------------------- General Functions
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        instant: std::time::Instant,
        pub_sys: Arc<Mutex<Sys>>,
        p2pool: Arc<Mutex<Process>>,
        xmrig: Arc<Mutex<Process>>,
        xmrig_proxy: Arc<Mutex<Process>>,
        xvb: Arc<Mutex<Process>>,
        node: Arc<Mutex<Process>>,
        gui_api_p2pool: Arc<Mutex<PubP2poolApi>>,
        gui_api_xmrig: Arc<Mutex<PubXmrigApi>>,
        gui_api_xvb: Arc<Mutex<PubXvbApi>>,
        gui_api_xp: Arc<Mutex<PubXmrigProxyApi>>,
        gui_api_node: Arc<Mutex<PubNodeApi>>,
        img_node: Arc<Mutex<ImgNode>>,
        img_p2pool: Arc<Mutex<ImgP2pool>>,
        img_xmrig: Arc<Mutex<ImgXmrig>>,
        img_proxy: Arc<Mutex<ImgProxy>>,
        gupax_p2pool_api: Arc<Mutex<GupaxP2poolApi>>,
        ip_local: Arc<Mutex<Option<IpAddr>>>,
        ip_public: Arc<Mutex<Option<Ipv4Addr>>>,
        ip_public_v6: Arc<Mutex<Option<Ipv6Addr>>>,
        proxy_port_reachable: Arc<Mutex<bool>>,
        proxy_port_reachable_v6: Arc<Mutex<bool>>,
        ports_detected_local_node: Arc<Mutex<Option<(u16, u16)>>>,
        sys_info: Arc<Mutex<System>>,
        notifications_api: Arc<Mutex<NotificationApi>>,
    ) -> Self {
        Self {
            instant,
            pub_sys,
            uptime: HumanTime::into_human(instant.elapsed()),
            pub_api_p2pool: Arc::new(Mutex::new(PubP2poolApi::new())),
            pub_api_xmrig: Arc::new(Mutex::new(PubXmrigApi::new())),
            pub_api_xp: Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            pub_api_xvb: Arc::new(Mutex::new(PubXvbApi::new())),
            pub_api_node: Arc::new(Mutex::new(PubNodeApi::new())),
            // These are created when initializing [App], since it needs a handle to it as well
            p2pool,
            xmrig,
            xmrig_proxy,
            xvb,
            node,
            gui_api_p2pool,
            gui_api_xmrig,
            gui_api_xvb,
            gui_api_xp,
            gui_api_node,
            img_node,
            img_p2pool,
            img_xmrig,
            img_proxy,
            gupax_p2pool_api,
            ip_local,
            ip_public,
            ip_public_v6,
            proxy_port_reachable,
            proxy_port_reachable_v6,
            ports_detected_local_node,
            sys_info,
            notifications_api,
        }
    }

    // Reset output if larger than max bytes.
    // This will also append a message showing it was reset.
    fn check_reset_gui_output(output: &mut String, name: ProcessName) {
        let len = output.len();
        let logged = name.log_name();
        if len > GUI_OUTPUT_LEEWAY {
            info!("{logged} Watchdog | Output is nearing {MAX_GUI_OUTPUT_BYTES} bytes, resetting!");
            let text = format!(
                "{HORI_CONSOLE}\n{name} GUI log is exceeding the maximum: {MAX_GUI_OUTPUT_BYTES} bytes!\nI've reset the logs for you!\n{HORI_CONSOLE}\n\n\n\n"
            );
            output.clear();
            output.push_str(&text);
            debug!("{logged} Watchdog | Resetting GUI output ... OK");
        } else {
            debug!(
                "{logged} Watchdog | GUI output reset not needed! Current byte length ... {len}"
            );
        }
    }

    // Read P2Pool/XMRig's API file to a [String].
    fn path_to_string(
        path: &Path,
        name: ProcessName,
    ) -> std::result::Result<String, std::io::Error> {
        match std::fs::read_to_string(path) {
            Ok(s) => Ok(s),
            Err(e) => {
                let name = name.log_name();
                warn!("{name} API | [{}] read error: {e}", path.display());
                Err(e)
            }
        }
    }
    //---------------------------------------------------------------------------------------------------- The "helper"

    #[cold]
    #[inline(never)]
    // The "helper" thread. Syncs data between threads here and the GUI.
    #[allow(clippy::await_holding_lock)]
    pub fn spawn_helper(helper: &Arc<Mutex<Self>>, pid: sysinfo::Pid, max_threads: u16) {
        // The ordering of these locks is _very_ important. They MUST be in sync with how the main GUI thread locks stuff
        // or a deadlock will occur given enough time. They will eventually both want to lock the [Arc<Mutex>] the other
        // thread is already locking. Yes, I figured this out the hard way, hence the vast amount of debug!() messages.
        // Example of different order (BAD!):
        //
        // GUI Main       -> locks [p2pool] first
        // Helper         -> locks [gui_api_p2pool] first
        // GUI Status Tab -> tries to lock [gui_api_p2pool] -> CAN'T
        // Helper         -> tries to lock [p2pool] -> CAN'T
        //
        // These two threads are now in a deadlock because both
        // are trying to access locks the other one already has.
        //
        // The locking order here must be in the same chronological
        // order as the main GUI thread (top to bottom).

        let helper = Arc::clone(helper);
        let lock = helper.lock().unwrap();
        let node = Arc::clone(&lock.node);
        let p2pool = Arc::clone(&lock.p2pool);
        let xmrig = Arc::clone(&lock.xmrig);
        let xmrig_proxy = Arc::clone(&lock.xmrig_proxy);
        let xvb = Arc::clone(&lock.xvb);
        let pub_sys = Arc::clone(&lock.pub_sys);
        let gui_api_node = Arc::clone(&lock.gui_api_node);
        let gui_api_p2pool = Arc::clone(&lock.gui_api_p2pool);
        let gui_api_xmrig = Arc::clone(&lock.gui_api_xmrig);
        let gui_api_xp = Arc::clone(&lock.gui_api_xp);
        let gui_api_xvb = Arc::clone(&lock.gui_api_xvb);
        let pub_api_node = Arc::clone(&lock.pub_api_node);
        let pub_api_p2pool = Arc::clone(&lock.pub_api_p2pool);
        let pub_api_xmrig = Arc::clone(&lock.pub_api_xmrig);
        let pub_api_xp = Arc::clone(&lock.pub_api_xp);
        let pub_api_xvb = Arc::clone(&lock.pub_api_xvb);
        let sysinfo = Arc::clone(&lock.sys_info);
        drop(lock);

        let sysinfo_cpu = sysinfo::CpuRefreshKind::everything();
        let sysinfo_processes = sysinfo::ProcessRefreshKind::nothing().with_cpu();
        thread::spawn(move || {
            info!(
                "Helper | Hello from helper thread! Entering loop where I will spend the rest of my days..."
            );
            // Begin loop
            loop {
                // 1. Loop init timestamp
                let start = Instant::now();
                debug!("Helper | ----------- Start of loop -----------");

                // Ignore the invasive [debug!()] messages on the right side of the code.
                // The reason why they are there are so that it's extremely easy to track
                // down the culprit of an [Arc<Mutex>] deadlock. I know, they're ugly.

                // 2. Lock... EVERYTHING!
                let mut lock = helper.lock().unwrap();
                debug!("Helper | Locked (1/17) ... [helper]");
                let node = node.lock().unwrap();
                debug!("Helper | Locked (2/17) ... [node]");
                let p2pool = p2pool.lock().unwrap();
                debug!("Helper | Locked (3/17) ... [p2pool]");
                let xmrig = xmrig.lock().unwrap();
                debug!("Helper | Locked (4/17) ... [xmrig]");
                let xmrig_proxy = xmrig_proxy.lock().unwrap();
                debug!("Helper | Locked (5/17) ... [xmrig_proxy]");
                let xvb = xvb.lock().unwrap();
                debug!("Helper | Locked (6/17) ... [xvb]");
                let mut lock_pub_sys = pub_sys.lock().unwrap();
                debug!("Helper | Locked (8/17) ... [pub_sys]");
                let mut gui_api_node = gui_api_node.lock().unwrap();
                debug!("Helper | Locked (7/17) ... [gui_api_node]");
                let mut gui_api_p2pool = gui_api_p2pool.lock().unwrap();
                debug!("Helper | Locked (9/17) ... [gui_api_p2pool]");
                let mut gui_api_xmrig = gui_api_xmrig.lock().unwrap();
                debug!("Helper | Locked (10/17) ... [gui_api_xmrig]");
                let mut gui_api_xp = gui_api_xp.lock().unwrap();
                debug!("Helper | Locked (11/17) ... [gui_api_xp]");
                let mut gui_api_xvb = gui_api_xvb.lock().unwrap();
                debug!("Helper | Locked (12/17) ... [gui_api_xvb]");
                let mut pub_api_node = pub_api_node.lock().unwrap();
                debug!("Helper | Locked (13/17) ... [pub_api_node]");
                let mut pub_api_p2pool = pub_api_p2pool.lock().unwrap();
                debug!("Helper | Locked (14/17) ... [pub_api_p2pool]");
                let mut pub_api_xmrig = pub_api_xmrig.lock().unwrap();
                debug!("Helper | Locked (15/17) ... [pub_api_xmrig]");
                let mut pub_api_xp = pub_api_xp.lock().unwrap();
                debug!("Helper | Locked (16/17) ... [pub_api_xp]");
                let mut pub_api_xvb = pub_api_xvb.lock().unwrap();
                debug!("Helper | Locked (17/17) ... [pub_api_xvb]");
                // Calculate Gupax's uptime always.
                lock.uptime = HumanTime::into_human(lock.instant.elapsed());
                // If [Node] is alive...
                if node.is_alive() {
                    debug!("Helper | Node is alive! Running [combine_gui_pub_api()]");
                    PubNodeApi::combine_gui_pub_api(&mut gui_api_node, &mut pub_api_node);
                } else {
                    debug!("Helper | Node is dead! Skipping...");
                }
                // If [P2Pool] is alive...
                if p2pool.is_alive() {
                    debug!("Helper | P2Pool is alive! Running [combine_gui_pub_api()]");
                    PubP2poolApi::combine_gui_pub_api(&mut gui_api_p2pool, &mut pub_api_p2pool);
                } else {
                    debug!("Helper | P2Pool is dead! Skipping...");
                }
                // If [XMRig] is alive...
                if xmrig.is_alive() {
                    debug!("Helper | XMRig is alive! Running [combine_gui_pub_api()]");
                    PubXmrigApi::combine_gui_pub_api(&mut gui_api_xmrig, &mut pub_api_xmrig);
                } else {
                    debug!("Helper | XMRig is dead! Skipping...");
                }
                // If [XMRig-Proxy] is alive...
                if xmrig_proxy.is_alive() {
                    debug!("Helper | XMRig-Proxy is alive! Running [combine_gui_pub_api()]");
                    PubXmrigProxyApi::combine_gui_pub_api(&mut gui_api_xp, &mut pub_api_xp);
                } else {
                    debug!("Helper | XMRig-Proxy is dead! Skipping...");
                }
                // If [XvB] is alive...
                if xvb.is_alive() {
                    debug!("Helper | XvB is alive! Running [combine_gui_pub_api()]");
                    PubXvbApi::combine_gui_pub_api(&mut gui_api_xvb, &mut pub_api_xvb);
                } else {
                    debug!("Helper | XvB is dead! Skipping...");
                }

                // 2. Selectively refresh [sysinfo] for only what we need (better performance).
                let mut sysinfo_lock = sysinfo.lock().unwrap();
                sysinfo_lock.refresh_cpu_specifics(sysinfo_cpu);
                debug!("Helper | Sysinfo refresh (1/3) ... [cpu]");
                sysinfo_lock.refresh_processes_specifics(
                    sysinfo::ProcessesToUpdate::All,
                    false,
                    sysinfo_processes,
                );
                debug!("Helper | Sysinfo refresh (2/3) ... [processes]");
                sysinfo_lock.refresh_memory();
                debug!("Helper | Sysinfo refresh (3/3) ... [memory]");
                debug!("Helper | Sysinfo OK, running [update_pub_sys_from_sysinfo()]");
                Self::update_pub_sys_from_sysinfo(
                    &sysinfo_lock,
                    &mut lock_pub_sys,
                    &pid,
                    &lock,
                    max_threads,
                );
                drop(sysinfo_lock);

                // check for notifications

                // 3. Drop... (almost) EVERYTHING... IN REVERSE!
                drop(lock_pub_sys);
                debug!("Helper | Unlocking (1/17) ... [pub_sys]");
                drop(xvb);
                debug!("Helper | Unlocking (2/17) ... [xvb]");
                drop(xmrig_proxy);
                debug!("Helper | Unlocking (3/17) ... [xmrig_proxy]");
                drop(xmrig);
                debug!("Helper | Unlocking (4/17) ... [xmrig]");
                drop(p2pool);
                debug!("Helper | Unlocking (5/17) ... [p2pool]");
                drop(node);
                debug!("Helper | Unlocking (6/17) ... [node]");
                drop(pub_api_xvb);
                debug!("Helper | Unlocking (7/17) ... [pub_api_xvb]");
                drop(pub_api_xp);
                debug!("Helper | Unlocking (8/17) ... [pub_api_xp]");
                drop(pub_api_xmrig);
                debug!("Helper | Unlocking (9/17) ... [pub_api_xmrig]");
                drop(pub_api_p2pool);
                debug!("Helper | Unlocking (10/17) ... [pub_api_p2pool]");
                drop(pub_api_node);
                debug!("Helper | Unlocking (11/17) ... [pub_api_node]");
                drop(gui_api_xvb);
                debug!("Helper | Unlocking (12/17) ... [gui_api_xvb]");
                drop(gui_api_xp);
                debug!("Helper | Unlocking (13/17) ... [gui_api_xp]");
                drop(gui_api_xmrig);
                debug!("Helper | Unlocking (14/17) ... [gui_api_xmrig]");
                drop(gui_api_p2pool);
                debug!("Helper | Unlocking (15/17) ... [gui_api_p2pool]");
                drop(gui_api_node);
                debug!("Helper | Unlocking (16/17) ... [gui_api_node]");
                drop(lock);
                debug!("Helper | Unlocking (17/17) ... [helper]");

                // 4. Calculate if we should sleep or not.
                // If we should sleep, how long?
                let elapsed = start.elapsed().as_millis();
                if elapsed < 1000 {
                    // Casting from u128 to u64 should be safe here, because [elapsed]
                    // is less than 1000, meaning it can fit into a u64 easy.
                    let sleep = (1000 - elapsed) as u64;
                    debug!("Helper | END OF LOOP - Sleeping for [{sleep}]ms...");
                    sleep!(sleep);
                } else {
                    debug!("Helper | END OF LOOP - Not sleeping!");
                }

                // 5. End loop
            }
        });
    }
    pub fn spawn_ip_fetch(helper: &Arc<Mutex<Self>>) {
        thread::spawn(enc!((helper) move || {
            Self::ip_fetch(&helper);
        }));
    }
    #[tokio::main]
    async fn ip_fetch(helper: &Arc<Mutex<Self>>) {
        *helper.lock().unwrap().ip_public.lock().unwrap() = public_ip::addr_v4().await;
        *helper.lock().unwrap().ip_local.lock().unwrap() = local_ip_address::local_ip().ok();
        *helper.lock().unwrap().ip_public_v6.lock().unwrap() = public_ip::addr_v6().await;
    }
    pub fn spawn_proxy_port_reachable(helper: &Arc<Mutex<Self>>, port: u16) {
        thread::spawn(enc!((helper) move || {
            Self::proxy_port_reachable(&helper, port, public_ip::addr_v4());
            Self::proxy_port_reachable(&helper, port, public_ip::addr_v6());
        }));
    }
    #[tokio::main]
    async fn proxy_port_reachable<Ip: PublicIp>(
        helper: &Arc<Mutex<Self>>,
        port: u16,
        lookup: impl Future<Output = Option<Ip>>,
    ) {
        let (public, reachable) = Ip::state(&helper.lock().unwrap());
        let known = *public.lock().unwrap();
        let ip = match known {
            Some(ip) => ip,
            None => match lookup.await {
                Some(ip) => {
                    *public.lock().unwrap() = Some(ip);
                    ip
                }
                None => return,
            },
        };
        let proxy = SocketAddr::new(ip.into(), port);
        *reachable.lock().unwrap() =
            is_port_reachable_with_timeout(proxy, Duration::from_millis(500));
    }
}

trait PublicIp: Copy + Into<IpAddr> {
    // The public address of this IP version and the result of the port check on it.
    fn state(helper: &Helper) -> (Arc<Mutex<Option<Self>>>, Arc<Mutex<bool>>);
}

impl PublicIp for Ipv4Addr {
    fn state(helper: &Helper) -> (Arc<Mutex<Option<Self>>>, Arc<Mutex<bool>>) {
        let reachable = Arc::clone(&helper.proxy_port_reachable);
        (Arc::clone(&helper.ip_public), reachable)
    }
}

impl PublicIp for Ipv6Addr {
    fn state(helper: &Helper) -> (Arc<Mutex<Option<Self>>>, Arc<Mutex<bool>>) {
        let reachable = Arc::clone(&helper.proxy_port_reachable_v6);
        (Arc::clone(&helper.ip_public_v6), reachable)
    }
}

trait ApiOutput {
    fn output(&mut self) -> &mut String;
}

impl ApiOutput for PubNodeApi {
    fn output(&mut self) -> &mut String {
        &mut self.output
    }
}

impl ApiOutput for PubP2poolApi {
    fn output(&mut self) -> &mut String {
        &mut self.output
    }
}

impl ApiOutput for PubXmrigApi {
    fn output(&mut self) -> &mut String {
        &mut self.output
    }
}

impl ApiOutput for PubXmrigProxyApi {
    fn output(&mut self) -> &mut String {
        &mut self.output
    }
}

// common functions inside watchdog thread
fn check_died<A: ApiOutput>(
    child_pty: &mut impl Kill,
    output_end: &OutputEnd,
    process: &Mutex<Process>,
    start: &Instant,
    gui_api: &Mutex<A>,
    pub_api: &Mutex<A>,
) -> bool {
    // Check if the process secretly died without us knowing :)
    let Ok(Some(status)) = child_pty.try_wait() else {
        return false;
    };
    // With no lock held: the reader can need one to store the last lines.
    output_end.wait(OUTPUT_END_LIMIT);
    let mut process = process.lock().unwrap();
    debug!(
        "{} Watchdog | Process secretly died on us! Getting exit status...",
        process.name.log_name()
    );
    show_exit(&mut process, start, Ok(status.success()), gui_api, pub_api);
    debug!(
        "{} Watchdog | Secret dead process reap OK, breaking",
        process.name.log_name()
    );
    true
}

const OUTPUT_END_LIMIT: Duration = Duration::from_secs(1);

// Its end comes from a read made after the process exited, so it holds every line the
// process wrote.
struct Output {
    inner: Box<dyn Read + Send>,
    exit: mpsc::Receiver<()>,
    exited: bool,
    // Dropped with the reader, once it stored every line, even one cut before its newline.
    _dropped: mpsc::Sender<()>,
}

impl Read for Output {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            match self.inner.read(buf) {
                Ok(0) | Err(_) if self.exited => return Ok(0),
                // The macOS log file grows while XMRig runs.
                Ok(0) | Err(_) => {
                    self.exited = !matches!(
                        self.exit.recv_timeout(Duration::from_millis(100)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    )
                }
                read => return read,
            }
        }
    }
}

struct OutputEnd {
    exit: mpsc::Sender<()>,
    dropped: mpsc::Receiver<()>,
}

impl OutputEnd {
    // Once the process exited: returns when the reader dropped the output, or after `limit`.
    fn wait(&self, limit: Duration) {
        let _ = self.exit.send(());
        let _ = self.dropped.recv_timeout(limit);
    }
}

fn output(inner: Box<dyn Read + Send>) -> (Box<dyn Read + Send>, OutputEnd) {
    let (exit, exit_receiver) = mpsc::channel();
    let (dropped_sender, dropped) = mpsc::channel();
    let output = Output {
        inner,
        exit: exit_receiver,
        exited: false,
        _dropped: dropped_sender,
    };
    (Box::new(output), OutputEnd { exit, dropped })
}

// For a process that has no output to wait for.
fn ended_output() -> OutputEnd {
    output(Box::new(std::io::empty())).1
}

// Ends the console of a run. `exit` tells whether the process ended as expected.
fn show_exit<A: ApiOutput>(
    process: &mut Process,
    start: &Instant,
    exit: std::io::Result<bool>,
    gui_api: &Mutex<A>,
    pub_api: &Mutex<A>,
) {
    let exit_status = match exit {
        Ok(true) => {
            process.state = ProcessState::Dead;
            "Successful"
        }
        Ok(false) => {
            process.state = ProcessState::Failed;
            "Failed"
        }
        Err(_) => {
            process.state = ProcessState::Failed;
            "Unknown Error"
        }
    };
    let uptime = Uptime::from(start.elapsed());
    info!(
        "{} | Stopped ... Uptime was: [{}], Exit status: [{}]",
        process.name.log_name(),
        uptime,
        exit_status
    );
    // The Helper loop moves the last lines to the GUI only while the process is alive.
    let last_lines = std::mem::take(pub_api.lock().unwrap().output());
    let mut gui_api = gui_api.lock().unwrap();
    let gui_api_output_raw = gui_api.output();
    gui_api_output_raw.push_str(&last_lines);
    gui_api_output_raw.push_str(&std::mem::take(&mut *process.output_pub.lock().unwrap()));
    show_stopped(
        gui_api_output_raw,
        process.name,
        start.elapsed(),
        Some(exit_status),
    );
    // The thread of a restart starts the process again once it waits.
    match process.signal {
        ProcessSignal::Restart => process.state = ProcessState::Waiting,
        _ => process.signal = ProcessSignal::None,
    }
}

// The banner that ends the console of a run, framed by horizontal rules. Its uptime reads as in the
// Status tab, however the run ended.
fn show_stopped(
    gui_api_output_raw: &mut String,
    name: ProcessName,
    uptime: Duration,
    exit_status: Option<&str>,
) {
    let uptime = HumanTime::into_human(uptime).display(false);
    let exit_status = exit_status.map_or(String::new(), |e| format!(" | Exit status: [{e}]"));
    if let Err(e) = writeln!(
        gui_api_output_raw,
        "{HORI_CONSOLE}\n{name} stopped | Uptime: [{uptime}]{exit_status}\n{HORI_CONSOLE}\n\n\n\n"
    ) {
        error!(
            "{} Watchdog | GUI Uptime/Exit status write failed: {e}",
            name.log_name()
        );
    }
}

// The start of a watchdog, whose console tells why the process did not start. Its callers lock
// the process before the GUI API, as the Helper loop does.
fn started<T>(
    start: std::io::Result<T>,
    process: &mut Process,
    gui_api_output_raw: &mut String,
) -> Option<T> {
    let e = match start {
        Ok(started) => return Some(started),
        Err(e) => e,
    };
    error!(
        "{} Watchdog | Could not start: {e}",
        process.name.log_name()
    );
    process.state = ProcessState::Failed;
    process.signal = ProcessSignal::None;
    crate::miscs::output_console(
        gui_api_output_raw,
        &format!("{} could not start.\nError: {e}", process.name),
        process.name,
    );
    None
}

// Allow to check if a process outside of Gupax is still alive, without having a pty to it
// Used when using a detected local node instead of one started by Gupax
pub fn check_died_process(
    process: &mut Process,
    start: &Instant,
    gui_api_output_raw: &mut String,
    sys_info: &mut System,
) -> bool {
    if !process.name.is_process_running(sys_info) {
        process.state = ProcessState::Failed;
        debug!(
            "{} Watchdog | Process secretly died on us! can not get exit status...",
            process.name.log_name()
        );
        let uptime = Uptime::from(start.elapsed());
        info!(
            "{} | Stopped ... Uptime was: [{}]",
            process.name.log_name(),
            uptime
        );
        show_stopped(gui_api_output_raw, process.name, start.elapsed(), None);
        process.signal = ProcessSignal::None;
        debug!(
            "{} Watchdog | Secret dead process reap OK, breaking",
            process.name.log_name()
        );
        return true;
    }
    false
}

// The processes Gupax starts take an IP address where the user can write localhost.
pub fn localhost_ip(host: &str) -> &str {
    if host.eq_ignore_ascii_case("localhost") {
        "127.0.0.1"
    } else {
        host
    }
}

fn check_user_input(process: &Arc<Mutex<Process>>, stdin: &mut Box<dyn std::io::Write + Send>) {
    let mut lock = process.lock().unwrap();
    let name = lock.name.log_name();
    if !lock.input.is_empty() {
        let input = std::mem::take(&mut lock.input);
        for line in input {
            if line.is_empty() {
                continue;
            }
            debug!(
                "{} Watchdog | User input not empty, writing to STDIN: [{}]",
                name, line
            );
            #[cfg(target_os = "windows")]
            if let Err(e) = write!(stdin, "{line}\r\n") {
                error!("{} Watchdog | STDIN error: {}", name, e);
            }
            #[cfg(target_family = "unix")]
            if let Err(e) = writeln!(stdin, "{line}") {
                error!("{} Watchdog | STDIN error: {}", name, e);
            }
            // Flush.
            if let Err(e) = stdin.flush() {
                error!("{} Watchdog | STDIN flush error: {}", name, e);
            }
        }
    }
}
// A child that Gupax started.
trait Kill {
    // Tells whether it forced the exit, which then says nothing of how the process ran.
    fn kill(&mut self) -> std::io::Result<bool>;
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>>;
    fn wait(&mut self) -> std::io::Result<ExitStatus>;
}

impl Kill for Child {
    fn kill(&mut self) -> std::io::Result<bool> {
        Child::kill(self).map(|()| true)
    }
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        Child::try_wait(self)
    }
    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        Child::wait(self)
    }
}

/// If the process is not started by Gupax, we use a pid kill instead of the terminal.
/// Won't work with xmrig as admin unless we resask for sudo but we don't manage an external xmrig miner, only possibly a local node.
fn signal_end<A: ApiOutput>(
    process_mutex: &Mutex<Process>,
    child_pty: Option<&mut impl Kill>,
    output_end: &OutputEnd,
    start: &Instant,
    gui_api: &Mutex<A>,
    pub_api: &Mutex<A>,
) -> bool {
    let mut process = process_mutex.lock().unwrap();
    // Restart are only for process started by Gupax
    let restart = process.signal == ProcessSignal::Restart && child_pty.is_some();
    if process.signal == ProcessSignal::Stop || restart {
        debug!(
            "{} Watchdog | {:?} SIGNAL caught",
            process.name.log_name(),
            process.signal
        );
        // This actually sends a SIGHUP to p2pool (closes the PTY, hangs up on p2pool)
        let exit = if let Some(child_pty) = child_pty {
            let name = process.name.log_name();
            // The GUI reads the state while the process ends, which a restart has to keep.
            drop(process);
            let forced = child_pty
                .kill()
                .inspect_err(|e| error!("{name} Watchdog | Kill error: {e}"))
                .unwrap_or(false);
            // Wait to get the exit status
            let exit = child_pty.wait();
            output_end.wait(OUTPUT_END_LIMIT);
            process = process_mutex.lock().unwrap();
            exit.map(|status| forced || status.success())
        } else {
            // send the pid kill
            // https://docs.rs/sysinfo/latest/sysinfo/struct.Process.html#method.kill_and_wait
            // find the process pid
            // kill and wait
            // it cost us almost 100ms, does a refresh and lock would cost less instead ?
            let s = System::new_all();
            Ok(
                s.processes_by_exact_name(process.name.binary_name().as_ref())
                    .last()
                    .is_some_and(|pid| pid.kill_and_wait().is_ok()),
            )
        };
        // This is written directly into the GUI API, because sometimes the 900ms event loop can't catch it.
        show_exit(&mut process, start, exit, gui_api, pub_api);
        debug!(
            "{} Watchdog | {} SIGNAL done, breaking",
            process.name.log_name(),
            if restart { "Restart" } else { "Stop" }
        );
        return true;
    }
    false
}
async fn sleep_end_loop(now: Instant, name: impl Display) {
    if let Some(sleep) = LOOP_TIME.checked_sub(now.elapsed()) {
        let millis = sleep.as_millis();
        debug!("{name} Watchdog | END OF LOOP - Sleeping for [{millis}]ms...");
        tokio::time::sleep(sleep).await;
    } else {
        debug!("{name} Watchdog | END OF LOOP - Not sleeping!");
    }
}

// Starts `cmd` with its input and output piped. Its stderr goes to the output too, where
// processes write why their arguments are wrong.
// Takes `cmd`, whose copy of the output writer would keep the output open once the process exited.
fn spawn_piped(
    mut cmd: std::process::Command,
) -> std::io::Result<(Child, std::io::PipeWriter, std::io::PipeReader)> {
    let (stdin_reader, stdin_writer) = std::io::pipe()?;
    let (stdout_reader, stdout_writer) = std::io::pipe()?;
    cmd.stderr(stdout_writer.try_clone()?);
    cmd.stdin(stdin_reader).stdout(stdout_writer);
    let child = cmd.spawn().map_err(|e| {
        let program = cmd.get_program().display();
        std::io::Error::new(e.kind(), format!("{program}: {e}"))
    })?;
    Ok((child, stdin_writer, stdout_reader))
}

// The input of a program that Gupax started.
#[cfg(windows)]
type Input = std::io::PipeWriter;

// The input of a program that Gupax started. The program ends once Gupax is gone while this
// input lives.
#[cfg(unix)]
struct Input {
    writer: std::io::PipeWriter,
    _watcher: Option<Watcher>,
}

#[cfg(unix)]
impl std::io::Write for Input {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.writer.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

// A shell that asks a program to exit once Gupax is gone, crash included: its input then ends.
#[cfg(unix)]
struct Watcher {
    shell: Child,
    _gupax: std::io::PipeWriter,
}

#[cfg(unix)]
impl Watcher {
    fn of(program: &Child) -> std::io::Result<Self> {
        let (gone, gupax) = std::io::pipe()?;
        let shell = std::process::Command::new("/bin/sh")
            .args(["-c", r#"read x; kill "$1""#, "sh"])
            .arg(program.id().to_string())
            .stdin(gone)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(Self {
            shell,
            _gupax: gupax,
        })
    }
}

#[cfg(unix)]
impl Drop for Watcher {
    // Before its input closes: the PID of the program may belong to another process by then.
    fn drop(&mut self) {
        let _ = self.shell.kill();
        let _ = self.shell.wait();
    }
}

#[cfg(unix)]
fn end_with_gupax(program: &Child, writer: std::io::PipeWriter) -> Input {
    let watcher = Watcher::of(program)
        .inspect_err(|e| warn!("Process {} | It would outlive Gupax: {e}", program.id()))
        .ok();
    Input {
        writer,
        _watcher: watcher,
    }
}

#[cfg(windows)]
fn end_with_gupax(program: &Child, writer: std::io::PipeWriter) -> Input {
    use std::os::windows::io::AsRawHandle;
    // Windows ends the processes of this job once Gupax, which holds it, is gone, crash included.
    static JOB: std::sync::LazyLock<Result<win32job::Job, win32job::JobError>> =
        std::sync::LazyLock::new(|| {
            let mut limits = win32job::ExtendedLimitInfo::new();
            limits.limit_kill_on_job_close();
            win32job::Job::create_with_limit_info(&limits)
        });
    let assigned = JOB.as_ref().map_err(ToString::to_string).and_then(|job| {
        job.assign_process(program.as_raw_handle() as isize)
            .map_err(|e| e.to_string())
    });
    if let Err(e) = assigned {
        warn!("Process {} | It would outlive Gupax: {e}", program.id());
    }
    writer
}

// A binary at the root has no folder, and then fails to start with the reason.
fn run_in_folder_of(cmd: &mut std::process::Command, binary: &Path) {
    if let Some(folder) = binary.parent() {
        cmd.current_dir(folder);
    }
}

// Processes print paths and messages of other nodes as they come, in any encoding.
fn text_lines(reader: impl std::io::Read) -> impl Iterator<Item = std::io::Result<String>> {
    use std::io::BufRead;
    std::io::BufReader::new(reader).split(b'\n').map(|line| {
        line.map(|line| {
            String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(&line)).into_owned()
        })
    })
}

// The shell of the platform, as a program and the arguments that run its script.
#[cfg(all(test, windows))]
fn shell(windows: &str, _unix: &str) -> (PathBuf, Vec<String>) {
    let cmd = r"C:\Windows\System32\cmd.exe";
    (cmd.into(), vec!["/C".into(), windows.into()])
}

#[cfg(all(test, unix))]
fn shell(_windows: &str, unix: &str) -> (PathBuf, Vec<String>) {
    ("/bin/sh".into(), vec!["-c".into(), unix.into()])
}

#[cfg(test)]
fn shell_command(windows: &str, unix: &str) -> std::process::Command {
    let (program, args) = shell(windows, unix);
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    cmd
}

// A child that exited with `code`.
#[cfg(test)]
fn exited(code: i32) -> Child {
    let exit = format!("exit {code}");
    let mut child = shell_command(&exit, &exit).spawn().unwrap();
    child.wait().unwrap();
    child
}

// A program that runs until it is killed, and its arguments.
#[cfg(all(test, windows))]
fn until_killed() -> (PathBuf, Vec<String>) {
    // The kill of a cmd.exe leaves the program that it runs.
    let ping = r"C:\Windows\System32\PING.EXE";
    let args = ["-n", "30", "127.0.0.1"];
    (ping.into(), args.map(Into::into).into())
}

#[cfg(all(test, unix))]
fn until_killed() -> (PathBuf, Vec<String>) {
    shell("", "exec sleep 30")
}

#[cfg(test)]
fn sleeping() -> Child {
    let (program, args) = until_killed();
    let mut cmd = std::process::Command::new(program);
    let cmd = cmd.args(args).stdout(std::process::Stdio::null());
    cmd.spawn().unwrap()
}

// A start of this path fails, which ends its watchdog before it reads the commands.
#[cfg(test)]
pub(crate) const NOT_A_BINARY: &str = "/";

#[cfg(test)]
pub(crate) fn not_alive(name: ProcessName) -> Arc<Mutex<Process>> {
    Arc::new(Mutex::new(Process::new(
        name,
        String::new(),
        PathBuf::new(),
    )))
}

#[cfg(test)]
pub(crate) fn helper_with(img_p2pool: Arc<Mutex<ImgP2pool>>) -> Helper {
    use crate::disk::state::{Node, StartOptionsMode};
    Helper::new(
        std::time::Instant::now(),
        Arc::new(Mutex::new(Sys::new())),
        not_alive(ProcessName::P2pool),
        not_alive(ProcessName::Xmrig),
        not_alive(ProcessName::XmrigProxy),
        not_alive(ProcessName::Xvb),
        not_alive(ProcessName::Node),
        Arc::new(Mutex::new(PubP2poolApi::new())),
        Arc::new(Mutex::new(PubXmrigApi::new())),
        Arc::new(Mutex::new(PubXvbApi::new())),
        Arc::new(Mutex::new(PubXmrigProxyApi::new())),
        Arc::new(Mutex::new(PubNodeApi::new())),
        Arc::new(Mutex::new(ImgNode::new(
            &Node::default(),
            &StartOptionsMode::Simple,
        ))),
        img_p2pool,
        Arc::new(Mutex::new(ImgXmrig::new())),
        Arc::new(Mutex::new(ImgProxy::new())),
        Arc::new(Mutex::new(GupaxP2poolApi::new())),
        Arc::new(Mutex::new(None)),
        Arc::new(Mutex::new(None)),
        Arc::new(Mutex::new(None)),
        Arc::new(Mutex::new(false)),
        Arc::new(Mutex::new(false)),
        Arc::new(Mutex::new(None)),
        Arc::new(Mutex::new(sysinfo::System::new())),
        Arc::new(Mutex::new(NotificationApi {
            notifications: vec![],
        })),
    )
}

// Fails a test that would wait forever on the call.
#[cfg(test)]
pub(crate) fn within<T: Send + 'static>(call: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, returned) = std::sync::mpsc::channel();
    let call = thread::spawn(move || {
        let _ = sender.send(call());
    });
    match returned.recv_timeout(Duration::from_secs(20)) {
        Ok(value) => value,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("the call still waited after 20 s"),
        // A call that panicked dropped the sender.
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            std::panic::resume_unwind(call.join().unwrap_err())
        }
    }
}

#[cfg(test)]
fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

// What a test passes to itself to play Gupax in another process.
#[cfg(test)]
const PLAYS_GUPAX: &str = "GUPAX_TEST_PLAYS_GUPAX";

// The process that the watchdog starts in `play_gupax`.
#[cfg(all(test, windows))]
const STAND_IN: &str = "cmd.exe";
#[cfg(all(test, unix))]
const STAND_IN: &str = "sleep";

// When the test plays Gupax: runs `watch` on a program that outlives its pipes, as P2Pool
// does, says when `process` started, then runs until it is killed.
#[cfg(test)]
fn play_gupax(
    process: &Arc<Mutex<Process>>,
    watch: impl FnOnce((PathBuf, Vec<String>)) + Send + 'static,
) {
    if std::env::var_os(PLAYS_GUPAX).is_none() {
        return;
    }
    thread::spawn(move || watch(shell("ping -n 10 127.0.0.1 >nul", "exec sleep 10")));
    while !process.lock().unwrap().is_alive() {
        thread::sleep(Duration::from_millis(1));
    }
    println!("started");
    thread::sleep(Duration::from_secs(20));
    std::process::exit(0);
}

// Files kept open by sysinfo make each of the first lists of processes slow on Linux.
#[cfg(test)]
pub(crate) fn keep_no_process_file_open() {
    sysinfo::set_open_files_limit(0);
}

// Tells whether the program that `test` started as it played Gupax ended within 5 s of the
// kill of this Gupax, which is how a crash ends it.
#[cfg(test)]
fn ends_with_gupax(test: &str) -> bool {
    use std::io::BufRead;
    let mut gupax = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(PLAYS_GUPAX, "1")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = std::io::BufReader::new(gupax.stdout.take().unwrap()).lines();
    assert!(
        output.any(|line| line.unwrap() == "started"),
        "Gupax started no program"
    );
    let gupax_pid = Pid::from_u32(gupax.id());
    keep_no_process_file_open();
    let waiting = Instant::now();
    // The shell of a Unix stand-in takes a moment to become the program, and a listing keeps
    // the name that a process had when it first listed it.
    let (mut system, program) = loop {
        let mut system = System::new();
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().without_tasks(),
        );
        let program = system.processes().values().find(|process| {
            process.parent() == Some(gupax_pid) && process.name().eq_ignore_ascii_case(STAND_IN)
        });
        if let Some(program) = program.map(sysinfo::Process::pid) {
            break (system, program);
        }
        assert!(waiting.elapsed() < Duration::from_secs(5), "no program");
    };
    gupax.kill().unwrap();
    gupax.wait().unwrap();
    let killed = Instant::now();
    while killed.elapsed() < Duration::from_secs(5) {
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[program]),
            true,
            ProcessRefreshKind::nothing(),
        );
        if system.process(program).is_none() {
            return true;
        }
        thread::sleep(Duration::from_millis(1));
    }
    false
}
