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
use log::{debug, error, info, warn};
use reqwest_middleware::ClientWithMiddleware as Client;
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::io::Read;
#[cfg(not(target_os = "windows"))]
use std::process::Command;
use std::time::Duration;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

use crate::disk::state::{P2pool, StartOptionsMode, XmrigProxy};
use crate::helper::LOOP_TIME;
use crate::helper::localhost_ip;
use crate::helper::p2pool::ImgP2pool;
use crate::helper::xrig::HashrateProvider;
use crate::helper::xvb::follows_console;
use crate::human::{HumanNumber, HumanTime};
use crate::miscs::local_client;
use crate::{
    GUPAX_VERSION_UNDERSCORE,
    helper::{
        Helper, Process, ProcessName, ProcessSignal, ProcessState, check_died, check_user_input,
        signal_end, sleep_end_loop,
        xvb::{PubXvbApi, nodes::Pool},
    },
    miscs::output_console,
    regex::{XMRIG_REGEX, contains_usepool, detect_pool_xmrig},
};
use crate::{PROXY_API_PORT_DEFAULT, PROXY_PORT_DEFAULT, XMRIG_API_SUMMARY_ENDPOINT};
use std::io::Write as IoWrite;

use super::Unanswered;
use super::xmrig::{ImgXmrig, PubXmrigApi, printable};
// XMRig-Proxy never mines on itself.
const OWN_PORT: u16 = Pool::NO_PORT;
impl Helper {
    // Takes in some [State/XmrigProxy] and parses it to build the actual command arguments.
    // Returns the [Vec] of actual arguments,
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn read_pty_xp(
        output_parse: Arc<Mutex<String>>,
        output_pub: Arc<Mutex<String>>,
        reader: impl Read,
        process_xvb: Arc<Mutex<Process>>,
        pub_api_xvb: &Arc<Mutex<PubXvbApi>>,
        process_p2pool: Arc<Mutex<Process>>,
        p2pool_state: &P2pool,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
    ) {
        let mut stdout = crate::helper::text_lines(reader);

        while let Some(Ok(line)) = stdout.next() {
            let Some(line) = printable(line) else {
                continue;
            };
            // need to verify if node still working
            // for that need to catch "connect error"
            // only switch nodes of XvB if XvB process is used and takes its hashrate from xmrig-proxy.
            let provides = pub_api_xvb.lock().unwrap().proxy_provides;
            if provides && follows_console(&process_xvb.lock().unwrap()) {
                let p2pool_port = p2pool_state.current_port(
                    process_p2pool.lock().unwrap().is_alive(),
                    &p2pool_img.lock().unwrap(),
                );

                Pool::update_current_pool(
                    &line,
                    OWN_PORT,
                    p2pool_port,
                    &process_xvb,
                    pub_api_xvb,
                    ProcessName::XmrigProxy,
                    p2pool_state.address.clone(),
                );
            }
            //			println!("{}", line); // For debugging.
            if let Err(e) = writeln!(output_parse.lock().unwrap(), "{line}") {
                error!("XMRig-Proxy PTY Parse | Output error: {e}");
            }
            if let Err(e) = writeln!(output_pub.lock().unwrap(), "{line}") {
                error!("XMRig-Proxy PTY Pub | Output error: {e}");
            }
        }
    }
    pub fn build_xp_args(
        state: &crate::disk::state::XmrigProxy,
        mode: StartOptionsMode,
        p2pool_stratum_port: u16,
    ) -> Vec<String> {
        let mut args = Vec::with_capacity(500);
        let api_ip;
        let api_port;
        let ip;
        let port;
        match mode {
            StartOptionsMode::Simple | StartOptionsMode::Advanced => {
                args.push(format!("--http-access-token={}", state.token)); // HTTP API Port
                args.push("--http-no-restricted".to_string());
                args.push("--no-color".to_string()); // No color
            }
            _ => (),
        }
        match mode {
            StartOptionsMode::Simple => {
                // Build the xmrig argument
                let rig = if state.simple_rig.is_empty() {
                    GUPAX_VERSION_UNDERSCORE.to_string()
                } else {
                    state.simple_rig.clone()
                }; // Rig name
                args.push("-o".to_string());
                args.push(format!("127.0.0.1:{p2pool_stratum_port}")); // Local P2Pool (the default)
                args.push("-b".to_string());
                args.push(format!("0.0.0.0:{PROXY_PORT_DEFAULT}"));
                args.push("-b".to_string());
                args.push(format!("[::]:{PROXY_PORT_DEFAULT}"));
                args.push("--user".to_string());
                args.push(rig); // Rig name
                args.push("--http-host".to_string());
                args.push("127.0.0.1".to_string()); // HTTP API IP
                args.push("--http-port".to_string());
                args.push(PROXY_API_PORT_DEFAULT.to_string()); // HTTP API Port
            }
            StartOptionsMode::Advanced => {
                let p2pool_ip = if state.p2pool_ip.is_empty() {
                    "127.0.0.1"
                } else {
                    localhost_ip(&state.p2pool_ip)
                };
                api_ip = if state.api_ip.is_empty() {
                    "127.0.0.1".to_string()
                } else {
                    localhost_ip(&state.api_ip).to_string()
                };
                api_port = if state.api_port.is_empty() {
                    PROXY_API_PORT_DEFAULT.to_string()
                } else {
                    state.api_port.to_string()
                };
                ip = if state.ip.is_empty() {
                    "0.0.0.0".to_string()
                } else {
                    localhost_ip(&state.ip).to_string()
                };

                port = if state.port.is_empty() {
                    PROXY_PORT_DEFAULT.to_string()
                } else {
                    state.port.to_string()
                };
                let p2pool_url = super::pool_url(p2pool_ip, &state.p2pool_port);
                let bind_url = super::pool_url(&ip, &port);
                args.push("--user".to_string());
                args.push(state.address.clone()); // Wallet
                args.push(format!("--rig-id={}", state.rig)); // Rig ID
                args.push("-o".to_string());
                args.push(p2pool_url.clone()); // IP/Port
                args.push("-b".to_string());
                args.push(bind_url.clone()); // IP/Port
                args.push("--http-host".to_string());
                args.push(api_ip.to_string()); // HTTP API IP
                args.push("--http-port".to_string());
                args.push(api_port.to_string()); // HTTP API Port
                if state.tls {
                    args.push("--tls".to_string());
                } // TLS
                if state.keepalive {
                    args.push("--keepalive".to_string());
                } // Keepalive
            }
            StartOptionsMode::Custom => {
                args.extend(super::custom_options(&state.arguments));
            }
        }
        args
    }

    // XMRig goes back to its pool once its dev donation ends.
    fn off_proxy(shown: Option<&Pool>, proxy: &Pool) -> bool {
        shown != Some(proxy) && !shown.is_some_and(Self::dev_donation)
    }

    pub fn mutate_img_proxy(img: &Mutex<ImgProxy>, state: &crate::disk::state::XmrigProxy) {
        *img.lock().unwrap() = ImgProxy {
            api_host: state.api_host(),
            api_port: state.api_port(),
            port: state.bind_port(),
            listens_on_localhost: state.listens_on_localhost(),
            token: state.api_token().to_string(),
            sent_to: None,
            sent_at: Instant::now(),
            unanswered: Vec::new(),
        };
    }
    pub fn stop_xp(helper: &Arc<Mutex<Self>>) {
        info!("XMRig-Proxy | Attempting to stop...");
        Process::raise(&helper.lock().unwrap().xmrig_proxy, ProcessSignal::Stop);
        info!("XMRig-Proxy | locked signal ok");
        info!("XMRig-Proxy | locked state ok");
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_xp);
        info!("XMRig-Proxy | clone gui ok");
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_xp);
        info!("XMRig-Proxy | clone pub ok");
        *pub_api.lock().unwrap() = PubXmrigProxyApi::new();
        info!("XMRig-Proxy | pub api reset ok");
        *gui_api.lock().unwrap() = PubXmrigProxyApi::new();
        info!("XMRig-Proxy | gui api reset ok");
    }
    // The "restart frontend" to a "frontend" function.
    // Basically calls to kill the current xmrig-proxy, waits a little, then starts the below function in a a new thread, then exit.
    pub fn restart_xp(
        helper: &Arc<Mutex<Self>>,
        state: &crate::disk::state::XmrigProxy,
        state_p2pool: &P2pool,
        p2pool_path: &Path,
        path: &Path,
    ) -> bool {
        info!("XMRig-Proxy | Attempting to restart...");
        if !Process::request_restart(&helper.lock().unwrap().xmrig_proxy, "XMRig-Proxy") {
            return false;
        }

        let path = path.to_path_buf();
        let p2pool_path = p2pool_path.to_path_buf();
        // This thread lives to wait, start xmrig_proxy then die.
        thread::spawn(enc!((helper, state,  state_p2pool, path)move || {
            let ready = || helper.lock().unwrap().xmrig_proxy.lock().unwrap().restart_ready();
            let mut starts = ready();
            while starts.is_none() {
                warn!("XMRig-Proxy | Want to restart but process is still alive, waiting...");
                thread::sleep(LOOP_TIME);
                starts = ready();
            }
            if starts == Some(false) {
                info!("XMRig-Proxy | Restart ... cancelled");
                return;
            }
            // Ok, process is not alive, start the new one!
            info!("XMRig-Proxy | Old process seems dead, starting new one!");
            Self::start_xp(&helper, &state,  &state_p2pool, &p2pool_path, &path);
        }));
        info!("XMRig-Proxy | Restart ... OK");
        true
    }
    pub fn start_xp(
        helper: &Arc<Mutex<Self>>,
        state_proxy: &crate::disk::state::XmrigProxy,
        state_p2pool: &P2pool,
        p2pool_path: &Path,
        path: &Path,
    ) {
        let state_p2pool = &state_p2pool.with_params_file(p2pool_path);

        let mode = if state_proxy.simple {
            StartOptionsMode::Simple
        } else if !state_proxy.arguments.is_empty() {
            StartOptionsMode::Custom
        } else {
            StartOptionsMode::Advanced
        };

        // get the stratum port of p2pool
        let process_p2pool = Arc::clone(&helper.lock().unwrap().p2pool);
        let p2pool_img = Arc::clone(&helper.lock().unwrap().img_p2pool);
        let p2pool_stratum_port = state_p2pool.current_port(
            process_p2pool.lock().unwrap().is_alive(),
            &p2pool_img.lock().unwrap(),
        );
        // The port check of the previous run does not hold for this one.
        *helper.lock().unwrap().proxy_port_reachable.lock().unwrap() = false;
        let reachable_v6 = Arc::clone(&helper.lock().unwrap().proxy_port_reachable_v6);
        *reachable_v6.lock().unwrap() = false;
        // store the data used for startup to make it available to the other processes.
        Helper::mutate_img_proxy(&helper.lock().unwrap().img_proxy, state_proxy);
        helper
            .lock()
            .unwrap()
            .xmrig_proxy
            .lock()
            .unwrap()
            .drop_commands();
        helper.lock().unwrap().xmrig_proxy.lock().unwrap().state = ProcessState::Middle;
        let args = Self::build_xp_args(state_proxy, mode, p2pool_stratum_port);
        // Print arguments & user settings to console
        crate::disk::print_dash(&format!("XMRig-Proxy | Launch arguments: {args:#?}"));
        info!("XMRig-Proxy | Using path: [{}]", path.display());

        // Spawn watchdog thread
        let process = Arc::clone(&helper.lock().unwrap().xmrig_proxy);
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_xp);
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_xp);
        let process_xvb = Arc::clone(&helper.lock().unwrap().xvb);
        let process_xmrig = Arc::clone(&helper.lock().unwrap().xmrig);
        let path = path.to_path_buf();
        let state = state_proxy.clone();
        let state_p2pool = state_p2pool.clone();
        let pub_api_xvb = Arc::clone(&helper.lock().unwrap().pub_api_xvb);
        let pub_api_xmrig = Arc::clone(&helper.lock().unwrap().pub_api_xmrig);
        let xmrig_img = Arc::clone(&helper.lock().unwrap().img_xmrig);
        thread::spawn(move || {
            Self::spawn_xp_watchdog(
                &process,
                &gui_api,
                &pub_api,
                args,
                path,
                &state,
                process_xvb,
                process_xmrig,
                &pub_api_xvb,
                &pub_api_xmrig,
                &xmrig_img,
                process_p2pool,
                &state_p2pool,
                &p2pool_img,
            );
        });
    }
    #[tokio::main]
    #[allow(clippy::await_holding_lock)]
    #[allow(clippy::too_many_arguments)]
    async fn spawn_xp_watchdog(
        process: &Arc<Mutex<Process>>,
        gui_api: &Arc<Mutex<PubXmrigProxyApi>>,
        pub_api: &Arc<Mutex<PubXmrigProxyApi>>,
        args: Vec<String>,
        path: std::path::PathBuf,
        state: &XmrigProxy,
        process_xvb: Arc<Mutex<Process>>,
        process_xmrig: Arc<Mutex<Process>>,
        pub_api_xvb: &Arc<Mutex<PubXvbApi>>,
        pub_api_xmrig: &Arc<Mutex<PubXmrigApi>>,
        xmrig_img: &Arc<Mutex<ImgXmrig>>,
        process_p2pool: Arc<Mutex<Process>>,
        p2pool_state: &P2pool,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
    ) {
        process.lock().unwrap().start = Instant::now();
        process.lock().unwrap().clear_output();
        // spawn pty
        debug!("XMRig-Proxy | Creating PTY...");
        let output_parse = Arc::clone(&process.lock().unwrap().output_parse);
        let output_pub = Arc::clone(&process.lock().unwrap().output_pub);
        // 1b. Create command
        debug!("XMRig-Proxy | Creating command...");

        #[cfg(not(target_os = "windows"))]
        let mut cmd = Command::new(&path);
        #[cfg(target_os = "windows")]
        let mut cmd = elevated_helper::conpty_command(&path, &args);
        #[cfg(target_os = "windows")]
        use std::os::windows::process::CommandExt;
        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000);
        #[cfg(not(target_os = "windows"))]
        cmd.args(args);
        crate::helper::run_in_folder_of(&mut cmd, &path);
        // 1c. Create child
        debug!("XMRig-Proxy | Creating child...");
        #[cfg(not(target_os = "windows"))]
        let spawned = crate::helper::spawn_piped(cmd);
        #[cfg(target_os = "windows")]
        let spawned = conpty::Process::spawn(cmd)
            .and_then(|mut process_pty| {
                let (stdin_writer, stdout_reader) = (process_pty.input()?, process_pty.output()?);
                Ok((process_pty, stdin_writer, stdout_reader))
            })
            .map_err(std::io::Error::other);
        let Some((child, stdin_writer, stdout_reader)) = crate::helper::started(
            spawned,
            &mut process.lock().unwrap(),
            &mut gui_api.lock().unwrap().output,
        ) else {
            return;
        };
        // XMRig-Proxy runs on once its pipes are closed. On Windows, it ends with its console.
        #[cfg(not(target_os = "windows"))]
        let stdin_writer = crate::helper::end_with_gupax(&child, stdin_writer);
        #[cfg(not(target_os = "windows"))]
        let mut child_pty = child;
        #[cfg(target_os = "windows")]
        let mut child_pty = Some(child);
        let (stdout_reader, output_end) = crate::helper::output(Box::new(stdout_reader));
        thread::spawn(
            enc!((pub_api_xvb, output_parse, output_pub, process_p2pool, p2pool_state, p2pool_img) move || {
                Self::read_pty_xp(output_parse, output_pub, stdout_reader, process_xvb, &pub_api_xvb, process_p2pool, &p2pool_state, &p2pool_img);
            }),
        );
        let mut stdin: Box<dyn IoWrite + Send> = Box::new(stdin_writer);
        let api_summary_xp = url_api_summary(state);

        // set state
        let client = local_client();
        process.lock().unwrap().state = ProcessState::NotMining;
        process.lock().unwrap().reset_signal_on_start();
        // reset stats
        *pub_api.lock().unwrap() = PubXmrigProxyApi::new();
        *gui_api.lock().unwrap() = PubXmrigProxyApi::new();
        // loop
        let start = process.lock().unwrap().start;
        debug!("XMRig-Proxy Watchdog | enabling verbose mode");
        #[cfg(target_os = "windows")]
        if let Err(e) = write!(stdin, "v\r\n") {
            error!("XMRig-Proxy Watchdog | STDIN error: {e}");
        }
        #[cfg(target_family = "unix")]
        if let Err(e) = writeln!(stdin, "v") {
            error!("XMRig-Proxy Watchdog | STDIN error: {e}");
        }
        debug!("XMRig-Proxy Watchdog | checking connections");
        #[cfg(target_os = "windows")]
        if let Err(e) = write!(stdin, "c\r\n") {
            error!("XMRig-Proxy Watchdog | STDIN error: {e}");
        }
        #[cfg(target_family = "unix")]
        if let Err(e) = writeln!(stdin, "c") {
            error!("XMRig-Proxy Watchdog | STDIN error: {e}");
        }
        info!("XMRig-Proxy | Entering watchdog mode... woof!");
        let mut last_redirect_request = Instant::now();
        let mut first_loop = true;
        loop {
            let now = Instant::now();
            debug!("XMRig-Proxy Watchdog | ----------- Start of loop -----------");
            {
                if check_died(
                    &mut child_pty,
                    &output_end,
                    process,
                    &start,
                    gui_api,
                    pub_api,
                ) {
                    break;
                }
                // check signal
                // A Restart ends XMRig-Proxy through its child.
                if signal_end(
                    process,
                    Some(&mut child_pty),
                    &output_end,
                    &start,
                    gui_api,
                    pub_api,
                ) {
                    break;
                }
                // check user input
                check_user_input(process, &mut stdin);
                // get data output/api

                // Check if logs need resetting
                debug!("XMRig-Proxy Watchdog | Attempting GUI log reset check");
                Self::check_reset_gui_output(
                    &mut gui_api.lock().unwrap().output,
                    ProcessName::XmrigProxy,
                );
                // Always update from output
                // todo: check difference with xmrig
                debug!("XMRig-Proxy Watchdog | Starting [update_from_output()]");
                let process_p2pool_lock = process_p2pool.lock().unwrap();
                let mut process_lock = process.lock().unwrap();
                let mut pub_api_lock = pub_api.lock().unwrap();
                PubXmrigProxyApi::update_from_output(
                    &mut pub_api_lock,
                    start.elapsed(),
                    &mut process_lock,
                    &process_p2pool_lock,
                    p2pool_img,
                    p2pool_state,
                );
                drop(pub_api_lock);
                drop(process_lock);
                drop(process_p2pool_lock);
                // update data from api
                debug!("XMRig-Proxy Watchdog | Attempting HTTP API request...");
                match PrivXmrigProxyApi::request_xp_api(&client, &api_summary_xp, state.api_token())
                    .await
                {
                    Ok(priv_api) => {
                        debug!(
                            "XMRig-Proxy Watchdog | HTTP API request OK, attempting [update_from_priv()]"
                        );
                        PubXmrigProxyApi::update_from_priv(pub_api, priv_api);
                    }
                    Err(err) => {
                        warn!(
                            "XMRig-Proxy Watchdog | Could not send HTTP API request to: {api_summary_xp}\n{err}"
                        );
                    }
                }
                // update xmrig to use xmrig-proxy if option enabled and local xmrig alive
                // if the request was just sent, do not repeat it, let xmrig time to apply the change.
                let pool = Pool::XmrigProxy(state.bind_port()); // get current port of xmrig-proxy
                if (state.redirects_local_xmrig()
                    && Self::off_proxy(pub_api_xmrig.lock().unwrap().pool.as_ref(), &pool)
                    && (process_xmrig.lock().unwrap().state == ProcessState::Alive
                        || process_xmrig.lock().unwrap().state == ProcessState::NotMining))
                    && (first_loop || last_redirect_request.elapsed() > Duration::from_secs(5))
                {
                    last_redirect_request = Instant::now();
                    info!("XMRig-Proxy Watchdog | redirect local xmrig instance to xmrig-proxy");
                    let hashrate_provider = HashrateProvider::Xmrig(
                        pub_api_xmrig.clone(),
                        xmrig_img.clone(),
                        client.clone(),
                    );
                    if let Err(err) = hashrate_provider.update_config(&pool).await {
                        // show to console error about updating xmrig config
                        warn!("XMRig-Proxy Process | Failed request HTTP API Xmrig");
                        output_console(
                            &mut gui_api.lock().unwrap().output,
                            &format!("Failure to update xmrig config with HTTP API.\nError: {err}"),
                            ProcessName::XmrigProxy,
                        );
                    } else {
                        debug!("XMRig-Proxy Process | mining on Xmrig-Proxy pool");
                    }
                }
            } // locked are dropped here
            // do not use more than 1 second for the loop
            sleep_end_loop(now, ProcessName::XmrigProxy.log_name()).await;
            if first_loop {
                first_loop = false;
            }
        }

        // 5. If loop broke, we must be done here.
        info!("XMRig-Proxy Watchdog | Watchdog thread exiting... Goodbye!");
        // sleep
    }
}
fn url_api_summary(state: &XmrigProxy) -> String {
    super::url_api_xrig(
        &state.api_host(),
        state.api_port(),
        XMRIG_API_SUMMARY_ENDPOINT,
    )
}
//---------------------------------------------------------------------------------------------------- [ImgProxy]
#[derive(Debug, Clone)]
pub struct ImgProxy {
    pub api_host: String,
    pub api_port: u16,
    pub port: u16,
    pub listens_on_localhost: bool,
    pub token: String,
    pub sent_to: Option<Pool>, // The pool of the last config change that XMRig-Proxy answered
    pub sent_at: Instant,
    pub unanswered: Vec<Unanswered>,
}

impl Default for ImgProxy {
    fn default() -> Self {
        Self::new()
    }
}

impl ImgProxy {
    pub fn new() -> Self {
        Self {
            api_host: "127.0.0.1".to_string(),
            api_port: PROXY_API_PORT_DEFAULT,
            port: PROXY_PORT_DEFAULT,
            listens_on_localhost: true,
            token: String::new(),
            sent_to: None,
            sent_at: Instant::now(),
            unanswered: Vec::new(),
        }
    }
    // The port on which the local XMRig reaches this run of XMRig-Proxy.
    pub fn local_port(&self) -> u16 {
        if self.listens_on_localhost {
            self.port
        } else {
            Pool::NO_PORT
        }
    }
}
#[allow(unused)]
#[derive(Debug, Clone)]
pub struct PubXmrigProxyApi {
    pub output: String,
    pub uptime: HumanTime,
    pub accepted: u32,
    pub rejected: u32,
    pub hashrate: String,
    pub hashrate_1m: f32,
    pub hashrate_10m: f32,
    pub hashrate_1h: f32,
    pub hashrate_12h: f32,
    pub hashrate_24h: f32,
    pub miners: u16,
    pub pool: Option<Pool>,
}

impl Default for PubXmrigProxyApi {
    fn default() -> Self {
        Self::new()
    }
}
impl PubXmrigProxyApi {
    pub fn new() -> Self {
        Self {
            output: String::new(),
            uptime: HumanTime::new(),
            accepted: 0,
            rejected: 0,
            hashrate: HumanNumber::from_hashrate(&[None, None, None, None, None, None]).to_string(),
            hashrate_1m: 0.0,
            hashrate_10m: 0.0,
            hashrate_1h: 0.0,
            hashrate_12h: 0.0,
            hashrate_24h: 0.0,
            miners: 0,
            pool: None,
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn update_from_output(
        public: &mut Self,
        elapsed: std::time::Duration,
        process: &mut Process,
        process_p2pool: &Process,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
        p2pool_state: &P2pool,
    ) {
        // 1. Take the process's current output buffer and combine it with Pub (if not empty)
        let mut output_pub = process.output_pub.lock().unwrap();

        {
            if !output_pub.is_empty() {
                public.output.push_str(&std::mem::take(&mut *output_pub));
            }
            // Update uptime
            public.uptime = HumanTime::into_human(elapsed);
        }

        drop(output_pub);
        let mut output_parse = process.output_parse.lock().unwrap();
        // 2. The last line about the pool tells whether XMRig-Proxy still has it.
        let mining = |line: &str| {
            XMRIG_REGEX.new_job.is_match(line) || XMRIG_REGEX.valid_conn.is_match(line)
        };
        let (proxy_port, p2pool_port) = (
            OWN_PORT,
            p2pool_state.current_port(process_p2pool.is_alive(), &p2pool_img.lock().unwrap()),
        );
        // get the pool we mine on to put it on stats
        let shown = detect_pool_xmrig(&output_parse, proxy_port, p2pool_port);
        let held = shown.as_ref().or(public.pool.as_ref());
        let last = output_parse.lines().rev().find(|line| {
            mining(line)
                || contains_usepool(line)
                || XMRIG_REGEX.lost_pool(line, held, proxy_port, p2pool_port)
        });
        match last {
            Some(line) if mining(line) || contains_usepool(line) => {
                if mining(line) {
                    process.state.set_running(ProcessState::Alive);
                }
                if let Some(name_pool) = shown {
                    public.pool = Some(name_pool);
                }
            }
            Some(_) => {
                process.state.set_running(ProcessState::NotMining);
                public.pool = None;
            }
            None => (),
        }
        // 3. Throw away [output_parse]
        output_parse.clear();
        drop(output_parse);
    }
    // same method as PubXmrigApi, why not make a trait ?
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
    fn update_from_priv(public: &Arc<Mutex<Self>>, private: PrivXmrigProxyApi) {
        let mut public = public.lock().unwrap();
        let mut total_hashrate = private
            .hashrate
            .total
            .iter()
            .map(|x| Some(*x as u64))
            .collect::<Vec<Option<u64>>>();
        total_hashrate.remove(5);
        *public = Self {
            accepted: private.results.accepted,
            rejected: private.results.rejected,
            hashrate: HumanNumber::from_hashrate(&total_hashrate).to_string(),
            hashrate_1m: private.hashrate.total[0],
            hashrate_10m: private.hashrate.total[1],
            hashrate_1h: private.hashrate.total[2],
            hashrate_12h: private.hashrate.total[3],
            hashrate_24h: private.hashrate.total[4],
            miners: private.miners.now,
            ..std::mem::take(&mut *public)
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct PrivXmrigProxyApi {
    hashrate: HashrateProxy,
    miners: Miners,
    results: Results,
}

#[derive(Deserialize, Serialize)]
struct Results {
    accepted: u32,
    rejected: u32,
}

#[derive(Deserialize, Serialize)]
struct HashrateProxy {
    total: [f32; 6],
}

#[derive(Deserialize, Serialize)]
struct Miners {
    now: u16,
    max: u16,
}
impl PrivXmrigProxyApi {
    #[inline]
    // Send an HTTP request to XMRig's API, serialize it into [Self] and return it
    async fn request_xp_api(
        client: &Client,
        api_uri: &str,
        token: &str,
    ) -> std::result::Result<Self, anyhow::Error> {
        let request = super::with_token(client.get(api_uri), token);
        let mut private = request
            .timeout(std::time::Duration::from_millis(5000))
            .send()
            .await?
            .json::<PrivXmrigProxyApi>()
            .await?;
        // every hashrate value of xmrig-proxy is in kH/s, so we put convert it into H/s
        for h in &mut private.hashrate.total {
            *h *= 1000.0
        }
        Ok(private)
    }
}

#[cfg(target_os = "windows")]
impl crate::helper::Kill for Option<conpty::Process> {
    fn kill(&mut self) -> std::io::Result<bool> {
        if let Some(process_pty) = self {
            process_pty.exit(1).map_err(std::io::Error::other)?;
        }
        Ok(true)
    }
    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match self {
            Some(process_pty) if !process_pty.is_alive() => self.wait().map(Some),
            _ => Ok(None),
        }
    }
    fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        use std::os::windows::process::ExitStatusExt;
        let code = match self {
            Some(process_pty) => process_pty.wait(None).map_err(std::io::Error::other)?,
            None => 0,
        };
        // The watchdog then waits for the output, which ends with the pseudo console.
        *self = None;
        Ok(std::process::ExitStatus::from_raw(code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::{not_alive, shell, within};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    // Runs the watchdog of `process` until XMRig-Proxy ends, with nothing else alive.
    fn watch(
        process: &Arc<Mutex<Process>>,
        gui_api: &Arc<Mutex<PubXmrigProxyApi>>,
        pub_api: &Arc<Mutex<PubXmrigProxyApi>>,
        xmrig_proxy: (PathBuf, Vec<String>),
    ) {
        let p2pool = not_alive(ProcessName::P2pool);
        watch_with(
            process,
            gui_api,
            pub_api,
            xmrig_proxy,
            &XmrigProxy::default(),
            &p2pool,
        );
    }

    fn watch_with(
        process: &Arc<Mutex<Process>>,
        gui_api: &Arc<Mutex<PubXmrigProxyApi>>,
        pub_api: &Arc<Mutex<PubXmrigProxyApi>>,
        (path, args): (PathBuf, Vec<String>),
        state: &XmrigProxy,
        p2pool: &Arc<Mutex<Process>>,
    ) {
        Helper::spawn_xp_watchdog(
            process,
            gui_api,
            pub_api,
            args,
            path,
            state,
            not_alive(ProcessName::Xvb),
            not_alive(ProcessName::Xmrig),
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &Arc::new(Mutex::new(PubXmrigApi::new())),
            &Arc::new(Mutex::new(ImgXmrig::new())),
            Arc::clone(p2pool),
            &P2pool::default(),
            &Arc::new(Mutex::new(ImgP2pool::new())),
        );
    }

    // Runs the watchdog of an XMRig-Proxy that stays up. The test stops it from its API answer.
    fn watch_running(
        process: &Arc<Mutex<Process>>,
        state: XmrigProxy,
        p2pool: &Arc<Mutex<Process>>,
    ) {
        let (process, p2pool) = (Arc::clone(process), Arc::clone(p2pool));
        within(move || {
            watch_with(
                &process,
                &Arc::new(Mutex::new(PubXmrigProxyApi::new())),
                &Arc::new(Mutex::new(PubXmrigProxyApi::new())),
                shell("ping -n 10 127.0.0.1 >nul", "exec sleep 10"),
                &state,
                &p2pool,
            )
        });
    }

    // Echo prints the arguments of XMRig-Proxy.
    #[cfg(unix)]
    #[test]
    fn xmrig_proxy_connects_to_the_stratum_port_in_the_params_file_of_p2pool() {
        use crate::helper::helper_with;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p2pool.conf"), "stratum 0.0.0.0:3334\n").unwrap();
        let p2pool = P2pool {
            submenu: crate::app::submenu_enum::SubmenuP2pool::Advanced,
            arguments: "--params-file p2pool.conf".to_string(),
            ..P2pool::default()
        };
        let helper = Arc::new(Mutex::new(helper_with(Arc::new(Mutex::new(
            ImgP2pool::new(),
        )))));
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_xp);
        let p2pool_path = dir.path().join("p2pool");
        let echo = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|dir| dir.join("echo"))
            .find(|echo| echo.is_file())
            .unwrap();
        Helper::start_xp(
            &helper,
            &XmrigProxy::default(),
            &p2pool,
            &p2pool_path,
            &echo,
        );
        let output = within(move || {
            while !gui_api.lock().unwrap().output.contains("Exit status") {
                thread::sleep(Duration::from_millis(10));
            }
            gui_api.lock().unwrap().output.clone()
        });
        assert!(output.contains("-o 127.0.0.1:3334 "), "{output}");
    }

    #[test]
    fn last_lines_of_xmrig_proxy_come_before_its_exit_status() {
        let gui_api = Arc::new(Mutex::new(PubXmrigProxyApi::new()));
        watch(
            &not_alive(ProcessName::XmrigProxy),
            &gui_api,
            &Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            shell(
                "echo first& <nul set /p =last& exit 1",
                "echo first; printf last; exit 1",
            ),
        );
        let output = &gui_api.lock().unwrap().output;
        let last = output.find("last").expect(output);
        assert!(output[last..].contains("Exit status: [Failed]"), "{output}");
    }

    // On Windows, XMRig-Proxy ends with its console, which Gupax holds.
    #[cfg(unix)]
    #[test]
    fn xmrig_proxy_ends_once_gupax_is_gone() {
        let process = not_alive(ProcessName::XmrigProxy);
        crate::helper::play_gupax(&process, {
            let process = Arc::clone(&process);
            move |xmrig_proxy| {
                let gui_api = Arc::new(Mutex::new(PubXmrigProxyApi::new()));
                watch(
                    &process,
                    &gui_api,
                    &Arc::new(Mutex::new(PubXmrigProxyApi::new())),
                    xmrig_proxy,
                )
            }
        });
        assert!(
            crate::helper::ends_with_gupax(
                "helper::xrig::xmrig_proxy::tests::xmrig_proxy_ends_once_gupax_is_gone"
            ),
            "XMRig-Proxy kept running"
        );
    }

    // Returns once the start of the watchdog cleared the signal of `process`.
    fn wait_start(process: &Mutex<Process>) {
        while process.lock().unwrap().signal != ProcessSignal::None {
            thread::sleep(Duration::from_millis(1));
        }
    }

    // Returns once `process` waits for its new start, as the thread of a restart does.
    fn wait_restart(process: &Mutex<Process>) {
        let restarted = Instant::now();
        while process.lock().unwrap().state != ProcessState::Waiting {
            // Its own exit comes after 10 s, which also restarts it.
            assert!(restarted.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_restart_ends_xmrig_proxy_for_its_new_start() {
        let process = not_alive(ProcessName::XmrigProxy);
        // Its start clears it with the signal of the previous run.
        process.lock().unwrap().signal = ProcessSignal::UpdatePools(Pool::P2pool(0));
        let (gui_api, pub_api) = (
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
        );
        // Holds the watchdog before its loop.
        let pub_api_lock = pub_api.lock().unwrap();
        thread::spawn({
            let (process, gui_api, pub_api) = (
                Arc::clone(&process),
                Arc::clone(&gui_api),
                Arc::clone(&pub_api),
            );
            let xmrig_proxy = shell("ping -n 10 127.0.0.1 >nul", "exec sleep 10");
            move || watch(&process, &gui_api, &pub_api, xmrig_proxy)
        });
        wait_start(&process);
        process.lock().unwrap().signal = ProcessSignal::Restart;
        drop(pub_api_lock);
        wait_restart(&process);
        let output = &gui_api.lock().unwrap().output;
        assert!(output.contains("Exit status: [Successful]"), "{output}");
    }

    #[test]
    fn xmrig_proxy_output_keeps_a_stop_in_progress() {
        let process = not_alive(ProcessName::XmrigProxy);
        process.lock().unwrap().state = ProcessState::Middle;
        *process.lock().unwrap().output_parse.lock().unwrap() =
            "[2022-02-12 12:49:30.311]  net      new job from 192.168.2.1:3333 diff 402K algo rx/0 height 2241142 (11 tx)\n".to_string();
        PubXmrigProxyApi::update_from_output(
            &mut PubXmrigProxyApi::new(),
            Duration::ZERO,
            &mut process.lock().unwrap(),
            &not_alive(ProcessName::P2pool).lock().unwrap(),
            &Arc::new(Mutex::new(ImgP2pool::new())),
            &P2pool::default(),
        );
        assert_eq!(process.lock().unwrap().state, ProcessState::Middle);
    }

    #[test]
    fn xmrig_proxy_leaves_p2pool_unlocked_while_its_api_answers() {
        let (process, p2pool) = (
            not_alive(ProcessName::XmrigProxy),
            not_alive(ProcessName::P2pool),
        );
        let unlocked = Arc::new(AtomicBool::new(false));
        let mut api = mockito::Server::new();
        api.mock("GET", "/1/summary")
            .with_body_from_request({
                let (process, p2pool, unlocked) = (
                    Arc::clone(&process),
                    Arc::clone(&p2pool),
                    Arc::clone(&unlocked),
                );
                move |_| {
                    unlocked.store(p2pool.try_lock().is_ok(), Ordering::Relaxed);
                    process.lock().unwrap().signal = ProcessSignal::Stop;
                    Vec::new()
                }
            })
            .create();
        let options = XmrigProxy {
            simple: false,
            arguments: format!("--http-port {}", api.socket_address().port()),
            ..Default::default()
        };
        watch_running(&process, options, &p2pool);
        assert!(unlocked.load(Ordering::Relaxed));
    }

    fn custom_start_options(arguments: &str) -> XmrigProxy {
        XmrigProxy {
            simple: false,
            arguments: arguments.to_string(),
            token: "in the field".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn the_last_token_in_custom_options_is_used_for_the_xmrig_proxy_api() {
        let img = Mutex::new(ImgProxy::new());
        let options = custom_start_options("--http-access-token=old --http-access-token mine");
        Helper::mutate_img_proxy(&img, &options);
        assert_eq!(img.lock().unwrap().token, "mine");
        assert_eq!(options.api_token(), "mine");
        let options = custom_start_options("--http-access-token old --http-access-token=mine");
        assert_eq!(options.api_token(), "mine");
    }

    #[test]
    fn custom_options_without_token_send_no_token_to_xmrig_proxy() {
        let img = Mutex::new(ImgProxy {
            token: "of the last start".to_string(),
            ..ImgProxy::new()
        });
        let options = custom_start_options("--bind 0.0.0.0:3355");
        Helper::mutate_img_proxy(&img, &options);
        assert_eq!(img.lock().unwrap().token, "");
        assert_eq!(options.api_token(), "");
    }

    #[test]
    fn simple_mode_uses_the_api_token_field_despite_leftover_custom_options() {
        let leftover = XmrigProxy {
            simple: true,
            ..custom_start_options("--http-access-token mine")
        };
        assert_eq!(leftover.api_token(), "in the field");
    }

    #[test]
    fn advanced_mode_uses_the_api_token_field() {
        let advanced = custom_start_options("");
        assert_eq!(advanced.api_token(), "in the field");
    }

    #[test]
    fn both_option_spellings_set_the_xmrig_proxy_ports() {
        let img = Mutex::new(ImgProxy::new());
        let options =
            custom_start_options("--bind=0.0.0.0:3356 --http-port 18090 --http-port=18091");
        Helper::mutate_img_proxy(&img, &options);
        assert_eq!((options.bind_port(), options.api_port()), (3356, 18091));
        let img = img.lock().unwrap();
        assert_eq!((img.port, img.api_port), (3356, 18091));
    }

    #[test]
    fn the_local_xmrig_is_sent_to_the_first_address_that_xmrig_proxy_binds() {
        let options = custom_start_options("-b 127.0.0.1:3355 --bind=192.168.1.5:3356");
        assert_eq!(options.bind_port(), 3355);
    }

    #[test]
    fn localhost_is_given_to_xmrig_proxy_as_an_address() {
        let options = custom_start_options("--http-host=localhost --http-port 18089");
        let args = Helper::build_xp_args(&options, StartOptionsMode::Custom, 3333);
        assert!(
            args.contains(&"--http-host=127.0.0.1".to_string()),
            "{args:?}"
        );
    }

    #[test]
    fn localhost_in_capitals_is_given_to_xmrig_proxy_as_an_address() {
        let options = XmrigProxy {
            simple: false,
            p2pool_ip: "LocalHost".to_string(),
            p2pool_port: "3333".to_string(),
            api_ip: "LocalHost".to_string(),
            ip: "LocalHost".to_string(),
            port: "3355".to_string(),
            ..Default::default()
        };
        let args = Helper::build_xp_args(&options, StartOptionsMode::Advanced, 3333);
        let value = |option| args.iter().skip_while(|arg| *arg != option).nth(1);
        assert_eq!(value("-o").map(String::as_str), Some("127.0.0.1:3333"));
        assert_eq!(value("-b").map(String::as_str), Some("127.0.0.1:3355"));
        assert_eq!(value("--http-host").map(String::as_str), Some("127.0.0.1"));
        let options = custom_start_options("--http-host=LocalHost");
        let args = Helper::build_xp_args(&options, StartOptionsMode::Custom, 3333);
        assert_eq!(args, ["--http-host=127.0.0.1"]);
    }

    #[test]
    fn ipv6_address_of_a_pool_given_to_xmrig_proxy_in_brackets() {
        for ip in ["::1", "[::1]"] {
            let options = XmrigProxy {
                simple: false,
                p2pool_ip: ip.to_string(),
                p2pool_port: "3333".to_string(),
                ..Default::default()
            };
            let args = Helper::build_xp_args(&options, StartOptionsMode::Advanced, 3333);
            let url = args.iter().skip_while(|arg| *arg != "-o").nth(1);
            assert_eq!(url.map(String::as_str), Some("[::1]:3333"), "{ip}");
        }
    }

    #[test]
    fn xmrig_proxy_in_simple_mode_binds_the_ipv4_and_ipv6_wildcards() {
        let args = Helper::build_xp_args(&XmrigProxy::default(), StartOptionsMode::Simple, 3333);
        let binds = args.windows(2).filter(|pair| pair[0] == "-b");
        let binds: Vec<_> = binds.map(|pair| pair[1].as_str()).collect();
        assert_eq!(binds, ["0.0.0.0:3355", "[::]:3355"]);
    }

    #[test]
    fn ipv6_address_given_to_xmrig_proxy_to_bind_in_brackets() {
        let options = XmrigProxy {
            port: "3356".to_string(),
            ..advanced_bind("::1")
        };
        let args = Helper::build_xp_args(&options, StartOptionsMode::Advanced, 3333);
        let bind = args.iter().skip_while(|arg| *arg != "-b").nth(1);
        assert_eq!(bind.map(String::as_str), Some("[::1]:3356"));
    }

    #[test]
    fn an_xmrig_proxy_api_on_another_address_is_asked_on_that_address() {
        let advanced = XmrigProxy {
            simple: false,
            api_ip: "192.168.1.5".to_string(),
            api_port: "18090".to_string(),
            ..Default::default()
        };
        assert_eq!(
            url_api_summary(&advanced),
            "http://192.168.1.5:18090/1/summary"
        );
        let options = custom_start_options("--http-host=192.168.1.5 --http-port 18090");
        assert_eq!(
            url_api_summary(&options),
            "http://192.168.1.5:18090/1/summary"
        );
    }

    #[test]
    fn an_xmrig_proxy_api_bound_to_every_address_is_asked_on_127_0_0_1() {
        let options = custom_start_options("--http-host 0.0.0.0 --http-port 18090");
        assert_eq!(
            url_api_summary(&options),
            "http://127.0.0.1:18090/1/summary"
        );
    }

    #[test]
    fn an_xmrig_proxy_api_on_localhost_is_asked_on_127_0_0_1() {
        let advanced = XmrigProxy {
            simple: false,
            ..Default::default()
        };
        assert_eq!(
            url_api_summary(&advanced),
            format!("http://127.0.0.1:{PROXY_API_PORT_DEFAULT}/1/summary")
        );
    }

    #[test]
    fn simple_mode_asks_127_0_0_1_despite_leftover_custom_options() {
        let leftover = XmrigProxy {
            simple: true,
            ..custom_start_options("--http-host 192.168.1.5")
        };
        assert_eq!(
            url_api_summary(&leftover),
            format!("http://127.0.0.1:{PROXY_API_PORT_DEFAULT}/1/summary")
        );
    }

    #[test]
    fn pool_changes_use_the_api_host_of_the_xmrig_proxy_options() {
        let img = Arc::new(Mutex::new(ImgProxy::new()));
        let options = custom_start_options("--http-host=192.168.1.5 --http-port 18090");
        Helper::mutate_img_proxy(&img, &options);
        let proxy = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            img,
            local_client(),
        );
        assert_eq!(proxy.url_api_config(), "http://192.168.1.5:18090/1/config");
    }

    #[test]
    fn the_xmrig_proxy_api_is_asked_with_the_token_in_custom_options() {
        let process = not_alive(ProcessName::XmrigProxy);
        let mut api = mockito::Server::new();
        let asked = api
            .mock("GET", "/1/summary")
            .match_header("authorization", "Bearer mine")
            .with_body_from_request({
                let process = Arc::clone(&process);
                move |_| {
                    process.lock().unwrap().signal = ProcessSignal::Stop;
                    Vec::new()
                }
            })
            .create();
        let options = custom_start_options(&format!(
            "--http-port={} --http-access-token mine",
            api.socket_address().port()
        ));
        watch_running(&process, options, &not_alive(ProcessName::P2pool));
        asked.assert();
    }

    #[test]
    fn no_token_is_sent_to_an_xmrig_proxy_api_without_token() {
        let mut api = mockito::Server::new();
        let asked = api
            .mock("GET", "/1/summary")
            .match_header("authorization", mockito::Matcher::Missing)
            .create();
        let summary = format!("{}/1/summary", api.url());
        let _ = crate::helper::block_on(PrivXmrigProxyApi::request_xp_api(
            &local_client(),
            &summary,
            "",
        ));
        asked.assert();
    }

    // [job], [connection], [refused], [NO_POOL] and [closed] are read from the console of
    // XMRig-Proxy 6.27.0 in verbose mode, with `pool` in place of the pool of that run.
    fn job(pool: &str) -> String {
        format!(
            "[2026-12-07 22:02:57.201]  net      0000 new job from {pool} diff 4294967295 algo cn/0 height 1001\n"
        )
    }

    fn connection(pool: &str) -> String {
        format!("[2026-12-07 22:02:57.201]  net      0000 use pool {pool}  127.0.0.1 \n")
    }

    // XMRig-Proxy fails to connect to `pool`.
    fn refused(pool: &str) -> String {
        format!(
            "[2026-12-07 22:02:55.200]  net      {pool} 127.0.0.1 connect error: \"connection refused\"\n"
        )
    }

    const NO_POOL: &str = "[2026-12-07 22:05:17.929]  net      0000 no active pools, stop\n";

    // `pool` closes the connection that XMRig-Proxy mines on.
    fn closed(pool: &str) -> String {
        format!("[2026-12-07 22:05:17.929]  net      {pool} read error: \"end of file\"\n{NO_POOL}")
    }

    // XMRig-Proxy as XvB sees it: an API that changes its pool, and the lines of its console.
    struct StandIn {
        api: mockito::ServerGuard,
        pool: Arc<Mutex<String>>,
        console: Arc<Mutex<String>>,
    }

    impl StandIn {
        // Mines on `pool` until its API receives another one, which it then prints.
        fn on(pool: &str) -> Self {
            let pool = Arc::new(Mutex::new(pool.to_string()));
            let console = Arc::new(Mutex::new(String::new()));
            let mut api = mockito::Server::new();
            api.mock("GET", "/1/config")
                .with_body_from_request({
                    let pool = Arc::clone(&pool);
                    move |_| {
                        let pool = serde_json::json!({
                            "url": *pool.lock().unwrap(),
                            "user": "",
                            "rig-id": "",
                            "tls": false,
                            "keepalive": false,
                        });
                        serde_json::json!({ "pools": [pool] })
                            .to_string()
                            .into_bytes()
                    }
                })
                .create();
            api.mock("PUT", "/1/config")
                .with_body_from_request({
                    let (pool, console) = (Arc::clone(&pool), Arc::clone(&console));
                    move |request| {
                        let config: serde_json::Value =
                            serde_json::from_slice(request.body().unwrap()).unwrap();
                        let url = config["pools"][0]["url"].as_str().unwrap();
                        let mut pool = pool.lock().unwrap();
                        if *pool != url {
                            *console.lock().unwrap() += &(connection(url) + &job(url));
                            *pool = url.to_string();
                        }
                        Vec::new()
                    }
                })
                .create();
            Self { api, pool, console }
        }

        // Where the XvB algorithm changes the pool, with what Gupax read of the console.
        fn provider(&self, read: &Arc<Mutex<PubXmrigProxyApi>>) -> HashrateProvider {
            let img = ImgProxy {
                api_port: self.api.socket_address().port(),
                ..ImgProxy::new()
            };
            HashrateProvider::Proxy(Arc::clone(read), Arc::new(Mutex::new(img)), local_client())
        }
    }

    // What Gupax holds on XMRig-Proxy and XvB while both run.
    struct Watched {
        proxy: Arc<Mutex<Process>>,
        api: Arc<Mutex<PubXmrigProxyApi>>,
        xvb: Arc<Mutex<Process>>,
        xvb_api: Arc<Mutex<PubXvbApi>>,
    }

    impl Watched {
        fn new() -> Self {
            let xvb = not_alive(ProcessName::Xvb);
            xvb.lock().unwrap().state = ProcessState::Alive;
            let proxy = not_alive(ProcessName::XmrigProxy);
            // The state of XMRig-Proxy from its start to its first job.
            proxy.lock().unwrap().state = ProcessState::NotMining;
            Self {
                proxy,
                // The XvB algorithm divides by this hashrate.
                api: Arc::new(Mutex::new(PubXmrigProxyApi {
                    hashrate_1m: 1.0,
                    ..PubXmrigProxyApi::new()
                })),
                xvb,
                xvb_api: Arc::new(Mutex::new(PubXvbApi {
                    proxy_provides: true,
                    ..PubXvbApi::new()
                })),
            }
        }

        // Reads the lines that XMRig-Proxy printed within one second: its console reader, then
        // one pass of its watchdog.
        fn read(&self, lines: &str) {
            let p2pool = not_alive(ProcessName::P2pool);
            let p2pool_img = Arc::new(Mutex::new(ImgP2pool::new()));
            let (parse, shown) = {
                let proxy = self.proxy.lock().unwrap();
                (
                    Arc::clone(&proxy.output_parse),
                    Arc::clone(&proxy.output_pub),
                )
            };
            Helper::read_pty_xp(
                parse,
                shown,
                lines.as_bytes(),
                Arc::clone(&self.xvb),
                &self.xvb_api,
                Arc::clone(&p2pool),
                &P2pool::default(),
                &p2pool_img,
            );
            PubXmrigProxyApi::update_from_output(
                &mut self.api.lock().unwrap(),
                Duration::ZERO,
                &mut self.proxy.lock().unwrap(),
                &p2pool.lock().unwrap(),
                &p2pool_img,
                &P2pool::default(),
            );
        }
    }

    // One slot of an XvB run, which sends the hashrate of XMRig-Proxy to `pool`.
    fn send_to(pool: Pool, proxy: &HashrateProvider) {
        let slot = crate::helper::xvb::distri_algo::Distributor {
            fallback_pool: pool,
            pools_with_target: Vec::new(),
            hashrate_provider: proxy.clone(),
            timeframe: Duration::from_millis(1),
            min_time: Duration::from_millis(1),
        };
        crate::helper::block_on(slot.run_decision(&Arc::new(Mutex::new(PubXvbApi::new()))))
            .unwrap();
    }

    fn xvb_pool() -> String {
        format!("{}:{}", crate::XVB_NODE_EU, crate::XVB_NODE_PORT)
    }

    // gupax-io/gupax#161
    #[test]
    fn xmrig_proxy_moves_to_xvb_after_it_reached_p2pool_in_the_second_of_an_xvb_job() {
        let proxy = StandIn::on(&xvb_pool());
        let gupax = Watched::new();
        let provider = proxy.provider(&gupax.api);
        // The last job of XvB comes as the run starts.
        *proxy.console.lock().unwrap() += &job(&xvb_pool());
        send_to(Pool::P2pool(crate::P2POOL_PORT_DEFAULT), &provider);
        gupax.read(&std::mem::take(&mut *proxy.console.lock().unwrap()));
        let shown = gupax.api.lock().unwrap().pool.clone();
        assert!(matches!(shown, Some(Pool::P2pool(_))), "{shown:?}");
        send_to(Pool::XvBEurope(String::new()), &provider);
        assert_eq!(*proxy.pool.lock().unwrap(), xvb_pool());
    }

    // gupax-io/gupax#161
    #[test]
    fn xvb_keeps_its_pool_when_xmrig_proxy_prints_its_connections() {
        // The answers of XMRig-Proxy to its `c` command.
        for connections in [
            "[2026-12-07 22:03:11.197] * upstreams active: 1 sleep: 0 error: 0 total: 1\n",
            "[2026-12-07 22:03:11.197] * upstreams active: 1 sleep: 0 error: 1 total: 2\n",
        ] {
            let gupax = Watched::new();
            gupax.read(&format!(
                "net      0000 use pool {} TLSv1.3 192.0.2.1 \n",
                xvb_pool()
            ));
            gupax.read(connections);
            let shown = gupax.xvb_api.lock().unwrap().current_pool.clone();
            assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
            assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::None);
        }
    }

    #[test]
    fn xmrig_proxy_never_mines_on_itself() {
        let gupax = Watched::new();
        let own = format!("127.0.0.1:{PROXY_PORT_DEFAULT}");
        gupax.read(&(connection(&own) + &job(&own)));
        let shown = gupax.api.lock().unwrap().pool.clone();
        assert!(matches!(shown, Some(Pool::Custom(..))), "{shown:?}");
        let held = gupax.xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(held, Some(Pool::Custom(..))), "{held:?}");
    }

    #[test]
    fn xvb_checks_its_pool_when_xmrig_proxy_loses_it() {
        for failure in [
            closed(&xvb_pool()),
            refused(&xvb_pool()),
            NO_POOL.to_string(),
            // Read from the console of XMRig 6.26.0.
            format!(
                "[2026-12-07 22:08:07.950]  net      {} login error code: 6\n",
                xvb_pool()
            ),
        ] {
            let gupax = Watched::new();
            gupax.read(&connection(&xvb_pool()));
            gupax.read(&failure);
            let shown = gupax.xvb_api.lock().unwrap().current_pool.clone();
            assert_eq!(shown, None, "{failure}");
            assert!(
                matches!(
                    gupax.xvb.lock().unwrap().signal,
                    ProcessSignal::UpdatePools(Pool::XvBEurope(_))
                ),
                "{failure}"
            );
        }
    }

    #[test]
    fn xmrig_is_redirected_to_xmrig_proxy_from_another_pool_than_its_dev_donation() {
        let proxy = Pool::XmrigProxy(3355);
        assert!(Helper::off_proxy(Some(&Pool::P2pool(3333)), &proxy));
        assert!(Helper::off_proxy(None, &proxy));
        assert!(!Helper::off_proxy(Some(&proxy), &proxy));
        let donation = Pool::Custom("donate.v2.xmrig.com".to_string(), 3333);
        assert!(!Helper::off_proxy(Some(&donation), &proxy));
    }

    #[test]
    fn xvb_keeps_the_pool_of_xmrig_when_xmrig_proxy_has_no_pool() {
        let gupax = Watched::new();
        // XvB takes its hashrate from XMRig, which mines on the XvB pool.
        *gupax.xvb_api.lock().unwrap() = PubXvbApi {
            current_pool: Some(Pool::XvBEurope(String::new())),
            ..PubXvbApi::new()
        };
        gupax.read(NO_POOL);
        let shown = gupax.xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
        assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::None);
    }

    #[test]
    fn xvb_keeps_its_pool_when_xmrig_proxy_fails_to_accept_a_miner() {
        let gupax = Watched::new();
        gupax.read(&(connection(&xvb_pool()) + &job(&xvb_pool())));
        gupax.read("[miner] accept error: \"too many open files\"\n");
        let shown = gupax.xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
        assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::None);
        let shown = gupax.api.lock().unwrap().pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
    }

    #[test]
    fn xmrig_proxy_moves_back_to_p2pool_before_it_showed_the_xvb_pool() {
        let p2pool = format!("127.0.0.1:{}", crate::P2POOL_PORT_DEFAULT);
        let proxy = StandIn::on(&p2pool);
        let gupax = Watched::new();
        let provider = proxy.provider(&gupax.api);
        gupax.read(&job(&p2pool));
        send_to(Pool::XvBEurope(String::new()), &provider);
        send_to(Pool::P2pool(crate::P2POOL_PORT_DEFAULT), &provider);
        assert_eq!(*proxy.pool.lock().unwrap(), p2pool);
    }

    #[test]
    fn xmrig_proxy_shows_no_pool_once_it_lost_the_pool_of_its_last_job() {
        let gupax = Watched::new();
        gupax.read(&(job(&xvb_pool()) + &closed(&xvb_pool())));
        assert_eq!(gupax.api.lock().unwrap().pool, None);
        assert_eq!(gupax.proxy.lock().unwrap().state, ProcessState::NotMining);
    }

    #[test]
    fn xmrig_proxy_shows_no_pool_once_it_has_no_active_pool() {
        let gupax = Watched::new();
        gupax.read(&(connection(&xvb_pool()) + &job(&xvb_pool())));
        gupax.read(NO_POOL);
        assert_eq!(gupax.api.lock().unwrap().pool, None);
        assert_eq!(gupax.proxy.lock().unwrap().state, ProcessState::NotMining);
    }

    #[test]
    fn xmrig_proxy_keeps_its_pool_when_it_fails_to_reach_another_one() {
        let p2pool = format!("127.0.0.1:{}", crate::P2POOL_PORT_DEFAULT);
        for failure in [
            refused(&p2pool),
            // Read from the console of XMRig 6.26.0.
            format!(
                "[2026-12-07 22:08:02.950]  net      {p2pool} error: \"Unauthenticated\", code: -1\n"
            ),
        ] {
            let gupax = Watched::new();
            // The choice of XvB once no XvB pool answers.
            gupax.xvb_api.lock().unwrap().stats_priv.pool =
                Pool::P2pool(crate::P2POOL_PORT_DEFAULT);
            gupax.read(&(connection(&xvb_pool()) + &job(&xvb_pool())));
            gupax.read(&failure);
            let shown = gupax.xvb_api.lock().unwrap().current_pool.clone();
            assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
            assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::None);
            let shown = gupax.api.lock().unwrap().pool.clone();
            assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
            assert_eq!(gupax.proxy.lock().unwrap().state, ProcessState::Alive);
        }
    }

    #[test]
    fn xmrig_proxy_shows_no_pool_once_it_lost_the_pool_it_reached_in_the_second() {
        let p2pool = format!("127.0.0.1:{}", crate::P2POOL_PORT_DEFAULT);
        let gupax = Watched::new();
        gupax.read(&job(&xvb_pool()));
        gupax.read(&(connection(&p2pool) + &job(&p2pool) + &closed(&p2pool)));
        assert_eq!(gupax.api.lock().unwrap().pool, None);
    }

    #[test]
    fn xvb_checks_its_pool_when_it_refuses_xmrig_proxy() {
        let p2pool = format!("127.0.0.1:{}", crate::P2POOL_PORT_DEFAULT);
        let gupax = Watched::new();
        gupax.xvb_api.lock().unwrap().stats_priv.pool = Pool::XvBEurope(String::new());
        gupax.read(&(connection(&p2pool) + &job(&p2pool)));
        gupax.read(&refused(&xvb_pool()));
        assert!(matches!(
            gupax.xvb.lock().unwrap().signal,
            ProcessSignal::UpdatePools(Pool::XvBEurope(_))
        ));
        let shown = gupax.xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(shown, Some(Pool::P2pool(_))), "{shown:?}");
    }

    #[test]
    fn xvb_checks_its_pool_when_it_refuses_xmrig_proxy_before_xvb_saw_a_pool() {
        let gupax = Watched::new();
        gupax.xvb_api.lock().unwrap().stats_priv.pool = Pool::XvBEurope(String::new());
        gupax.read(&refused(&xvb_pool()));
        assert!(matches!(
            gupax.xvb.lock().unwrap().signal,
            ProcessSignal::UpdatePools(Pool::XvBEurope(_))
        ));
    }

    #[test]
    fn xvb_checks_its_pool_once_while_it_keeps_refusing_xmrig_proxy() {
        let p2pool = format!("127.0.0.1:{}", crate::P2POOL_PORT_DEFAULT);
        let gupax = Watched::new();
        gupax.xvb_api.lock().unwrap().stats_priv.pool = Pool::XvBEurope(String::new());
        gupax.read(&(connection(&p2pool) + &job(&p2pool)));
        gupax.read(&refused(&xvb_pool()));
        // XvB pings its pool, which answers.
        gupax.xvb.lock().unwrap().signal = ProcessSignal::None;
        gupax.read(&refused(&xvb_pool()));
        assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::None);
        gupax.read(&connection(&xvb_pool()));
        gupax.read(&closed(&xvb_pool()));
        assert!(matches!(
            gupax.xvb.lock().unwrap().signal,
            ProcessSignal::UpdatePools(Pool::XvBEurope(_))
        ));
    }

    #[test]
    fn xvb_sees_the_pool_that_xmrig_proxy_reaches_while_xvb_checks_its_pool() {
        let gupax = Watched::new();
        // The state of XvB from a pool failure to the answer of its pool.
        gupax.xvb.lock().unwrap().state = ProcessState::Waiting;
        gupax.read(&connection(&xvb_pool()));
        let shown = gupax.xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
    }

    #[test]
    fn a_stop_of_xvb_outlasts_a_pool_failure_of_xmrig_proxy() {
        for failure in [closed(&xvb_pool()), connection("pool.example:99999")] {
            let gupax = Watched::new();
            gupax.read(&connection(&xvb_pool()));
            Process::raise(&gupax.xvb, ProcessSignal::Stop);
            gupax.read(&failure);
            assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::Stop);
        }
    }

    #[test]
    fn xvb_keeps_running_when_xmrig_proxy_loses_a_pool_of_its_own() {
        let gupax = Watched::new();
        gupax.read(&connection("pool.example:3333"));
        gupax.read(&closed("pool.example:3333"));
        assert_eq!(gupax.xvb_api.lock().unwrap().current_pool, None);
        assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::None);
    }

    #[test]
    fn xvb_keeps_p2pool_when_its_offline_pool_refuses_xmrig_proxy() {
        let p2pool = format!("127.0.0.1:{}", crate::P2POOL_PORT_DEFAULT);
        let gupax = Watched::new();
        gupax.xvb_api.lock().unwrap().stats_priv.pool = Pool::P2pool(crate::P2POOL_PORT_DEFAULT);
        gupax.read(&(connection(&p2pool) + &job(&p2pool)));
        gupax.read(&refused(&xvb_pool()));
        assert_eq!(gupax.xvb.lock().unwrap().signal, ProcessSignal::None);
    }

    #[test]
    fn xmrig_proxy_mines_from_its_first_job() {
        let gupax = Watched::new();
        gupax.read(&connection(&xvb_pool()));
        assert_eq!(gupax.proxy.lock().unwrap().state, ProcessState::NotMining);
        gupax.read(&job(&xvb_pool()));
        assert_eq!(gupax.proxy.lock().unwrap().state, ProcessState::Alive);
    }

    #[test]
    fn a_start_of_xmrig_proxy_forgets_the_pool_of_its_last_config_change() {
        let img = Mutex::new(ImgProxy {
            sent_to: Some(Pool::XvBEurope(String::new())),
            ..ImgProxy::new()
        });
        Helper::mutate_img_proxy(&img, &XmrigProxy::default());
        assert_eq!(img.lock().unwrap().sent_to, None);
    }

    #[test]
    fn xmrig_proxy_shows_the_pool_it_reached_before_its_first_job() {
        let gupax = Watched::new();
        gupax.read(&connection(&xvb_pool()));
        let shown = gupax.api.lock().unwrap().pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
    }

    #[test]
    fn a_starting_xmrig_proxy_counts_as_alive_only_once_its_image_is_written() {
        let helper = Arc::new(Mutex::new(crate::helper::helper_with(Arc::new(
            Mutex::new(ImgP2pool::new()),
        ))));
        let img = Arc::clone(&helper.lock().unwrap().img_proxy);
        let process = Arc::clone(&helper.lock().unwrap().xmrig_proxy);
        let state = XmrigProxy {
            simple: false,
            port: "3356".to_string(),
            ..XmrigProxy::default()
        };
        let held = process.lock().unwrap();
        let start = thread::spawn(move || {
            let p2pool = P2pool::default();
            Helper::start_xp(&helper, &state, &p2pool, Path::new("/"), Path::new("/"));
        });
        within(move || {
            while img.lock().unwrap().port != 3356 {
                thread::sleep(Duration::from_millis(10));
            }
        });
        drop(held);
        start.join().unwrap();
    }

    #[test]
    fn a_starting_xmrig_proxy_drops_the_port_check_of_the_previous_run() {
        let helper = Arc::new(Mutex::new(crate::helper::helper_with(Arc::new(
            Mutex::new(ImgP2pool::new()),
        ))));
        let reachable = Arc::clone(&helper.lock().unwrap().proxy_port_reachable);
        *reachable.lock().unwrap() = true;
        let reachable_v6 = Arc::clone(&helper.lock().unwrap().proxy_port_reachable_v6);
        *reachable_v6.lock().unwrap() = true;
        let (state, p2pool) = (XmrigProxy::default(), P2pool::default());
        Helper::start_xp(&helper, &state, &p2pool, Path::new("/"), Path::new("/"));
        assert!(!*reachable.lock().unwrap());
        assert!(!*reachable_v6.lock().unwrap());
    }

    #[test]
    fn a_start_request_of_xmrig_proxy_keeps_only_the_commands_typed_since_a_restart_request() {
        for (state, kept) in [(ProcessState::Dead, 0), (ProcessState::Waiting, 1)] {
            let helper = Arc::new(Mutex::new(crate::helper::helper_with(Arc::new(
                Mutex::new(ImgP2pool::new()),
            ))));
            let process = Arc::clone(&helper.lock().unwrap().xmrig_proxy);
            process.lock().unwrap().state = state;
            process.lock().unwrap().input = vec!["status".to_string()];
            let (settings, p2pool) = (XmrigProxy::default(), P2pool::default());
            let path = Path::new(crate::helper::NOT_A_BINARY);
            Helper::start_xp(&helper, &settings, &p2pool, Path::new("/"), path);
            assert_eq!(process.lock().unwrap().input.len(), kept, "{state:?}");
        }
    }

    #[test]
    fn xmrig_proxy_started_without_a_bind_address_listens_on_port_3333() {
        let options = custom_start_options("-o 127.0.0.1:3333 --user x");
        assert_eq!(options.bind_port(), 3333);
    }

    #[test]
    fn xmrig_proxy_listens_on_127_0_0_1_through_it_or_an_ipv4_wildcard() {
        for (proxy, listens) in [
            (XmrigProxy::default(), true),
            (advanced_bind(""), true),
            (advanced_bind("0.0.0.0"), true),
            (advanced_bind("127.0.0.1"), true),
            (advanced_bind("LocalHost"), true),
            (advanced_bind("127.0.0.2"), false),
            (advanced_bind("192.168.1.5"), false),
            (advanced_bind("::"), false),
            (custom_start_options("-o 127.0.0.1:3333"), true),
            (custom_start_options("-b 127.0.0.1:3356"), true),
            (custom_start_options("-b 127.0.0.2:3356"), false),
            (custom_start_options("-b127.0.0.1:3356"), true),
            (custom_start_options("-b192.168.1.5:3356"), false),
            (custom_start_options("--bind=192.168.1.5:3356"), false),
            (
                custom_start_options("-b 192.168.1.5:3356 -b 0.0.0.0:3356"),
                !cfg!(target_os = "linux"),
            ),
            (
                custom_start_options("-b 192.168.1.5:3356 -b 127.0.0.1:3356"),
                true,
            ),
            (
                custom_start_options("-b 0.0.0.0:3356 -b 192.168.1.5:3356"),
                true,
            ),
            (custom_start_options("-b [::]:3356 -b 0.0.0.0:3356"), true),
            (
                custom_start_options("-b 192.168.1.5:3356 -b 0.0.0.0:3357"),
                false,
            ),
            (custom_start_options("-b [::]:3356"), false),
        ] {
            let shown = format!("{} {}", proxy.ip, proxy.arguments);
            assert_eq!(proxy.listens_on_localhost(), listens, "{shown}");
        }
    }

    fn advanced_bind(ip: &str) -> XmrigProxy {
        XmrigProxy {
            simple: false,
            ip: ip.to_string(),
            ..XmrigProxy::default()
        }
    }

    #[test]
    fn xmrig_proxy_redirects_the_local_xmrig_only_to_an_address_it_listens_on() {
        let off = XmrigProxy {
            redirect_local_xmrig: false,
            ..XmrigProxy::default()
        };
        assert!(XmrigProxy::default().redirects_local_xmrig());
        assert!(!off.redirects_local_xmrig());
        assert!(!advanced_bind("192.168.1.5").redirects_local_xmrig());
    }

    #[test]
    fn a_run_of_xmrig_proxy_on_another_address_takes_no_local_xmrig() {
        let img = Mutex::new(ImgProxy::new());
        Helper::mutate_img_proxy(&img, &advanced_bind("192.168.1.5"));
        assert_eq!(img.lock().unwrap().local_port(), Pool::NO_PORT);
        Helper::mutate_img_proxy(&img, &XmrigProxy::default());
        assert_eq!(img.lock().unwrap().local_port(), PROXY_PORT_DEFAULT);
    }
}
