use crate::constants::*;
use crate::disk::state::{P2pool, StartOptionsMode, XmrigProxy, option_values};
use crate::helper::localhost_ip;
use crate::helper::p2pool::ImgP2pool;
use crate::helper::xrig::HashrateProvider;
use crate::helper::xvb::{follows_console, proxy_provides};
use crate::helper::{Helper, ProcessName, ProcessSignal, ProcessState, check_died};
use crate::helper::{Pool, PubXvbApi, output, signal_end};
use crate::helper::{Process, check_user_input, sleep, sleep_end_loop};
use crate::human::HumanTime;
use crate::miscs::{local_client, output_console};
use crate::regex::XMRIG_REGEX;
use crate::utils::human::HumanNumber;
use cfg_if::cfg_if;
use enclose::{enc, enclose};
use log::*;
use readable::num::Unsigned;
use reqwest_middleware::ClientWithMiddleware as Client;
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::io::Write as IoWrite;
use std::path::Path;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::*,
};

use super::Hashrate;
use super::Unanswered;
use super::xmrig_proxy::ImgProxy;
#[cfg(not(target_os = "windows"))]
use std::process::Command;
use std::process::{Child, ExitStatus};

// Gupax's console shows plain text, and the Windows pseudo console adds lines made
// of escape sequences only.
pub(super) fn printable(line: String) -> Option<String> {
    let line = strip_ansi_escapes::strip_str(line);
    (!line.trim().is_empty()).then_some(line)
}

// What the XMRig watchdog works on, from its start to its end.
struct XmrigWatch {
    process: Arc<Mutex<Process>>,
    gui_api: Arc<Mutex<PubXmrigApi>>,
    pub_api: Arc<Mutex<PubXmrigApi>>,
    process_xvb: Arc<Mutex<Process>>,
    process_xp: Arc<Mutex<Process>>,
    process_p2pool: Arc<Mutex<Process>>,
    pub_api_xvb: Arc<Mutex<PubXvbApi>>,
    p2pool_state: P2pool,
    p2pool_img: Arc<Mutex<ImgP2pool>>,
    proxy_state: XmrigProxy,
    proxy_img: Arc<Mutex<ImgProxy>>,
    xmrig_img: Arc<Mutex<ImgXmrig>>,
}

// XMRig runs with rights that Gupax lacks to kill it.
struct XmrigChild {
    child: Child,
    stdin: Box<dyn IoWrite + Send>,
}

impl crate::helper::Kill for XmrigChild {
    // A Ctrl+C in its input asks XMRig to exit.
    fn kill(&mut self) -> std::io::Result<bool> {
        self.stdin.write_all(&[0x03])?;
        Ok(false)
    }
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        let status = self.child.wait()?;
        // XMRig ends with STATUS_CONTROL_C_EXIT on a Ctrl+C that comes before its handler.
        #[cfg(target_os = "windows")]
        if status.code() == Some(0xC000013A_u32 as i32) {
            return Ok(ExitStatus::default());
        }
        Ok(status)
    }
}

impl Helper {
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn read_pty_xmrig(
        output_parse: Arc<Mutex<String>>,
        output_pub: Arc<Mutex<String>>,
        mut reader: Box<dyn std::io::Read + Send>,
        process_xvb: Arc<Mutex<Process>>,
        process_xp: Arc<Mutex<Process>>,
        process_p2pool: Arc<Mutex<Process>>,
        pub_api_xvb: &Arc<Mutex<PubXvbApi>>,
        p2pool_state: &P2pool,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
        proxy_img: &Arc<Mutex<ImgProxy>>,
        proxy_state: &XmrigProxy,
    ) {
        let mut lines = crate::helper::text_lines(&mut reader);
        // XMRig writes why it cannot start before its banner.
        while let Some(Ok(line)) = lines.next() {
            let Some(line) = printable(line) else {
                continue;
            };
            if line.contains("ABOUT") {
                info!("XMRig | Started");
            }
            // need to verify if pool still working
            // for that need to catch "connect error"
            // only check if xvb process is used and takes its hashrate from xmrig.
            let provides = pub_api_xvb.lock().unwrap().proxy_provides;
            if follows_console(&process_xvb.lock().unwrap())
                && !provides
                && !proxy_provides(&process_xp.lock().unwrap(), provides)
            {
                let p2pool_port = p2pool_state.current_port(
                    process_p2pool.lock().unwrap().is_alive(),
                    &p2pool_img.lock().unwrap(),
                );
                let proxy_port = proxy_state.pool_port(
                    process_xp.lock().unwrap().is_alive(),
                    &proxy_img.lock().unwrap(),
                    p2pool_port,
                );
                Pool::update_current_pool(
                    &line,
                    proxy_port,
                    p2pool_port,
                    &process_xvb,
                    pub_api_xvb,
                    ProcessName::Xmrig,
                    p2pool_state.address.clone(),
                );
            }
            //			println!("{}", line); // For debugging.
            if let Err(e) = writeln!(output_parse.lock().unwrap(), "{line}") {
                error!("XMRig PTY Parse | Output error: {e}");
            }
            if let Err(e) = writeln!(output_pub.lock().unwrap(), "{line}") {
                error!("XMRig PTY Pub | Output error: {e}");
            }
        }
    }
    //---------------------------------------------------------------------------------------------------- XMRig specific, most functions are very similar to P2Pool's
    #[cold]
    #[inline(never)]
    // Just sets some signals for the watchdog thread to pick up on.
    pub fn stop_xmrig(helper: &Arc<Mutex<Self>>) {
        info!("XMRig | Attempting to stop...");
        Process::raise(&helper.lock().unwrap().xmrig, ProcessSignal::Stop);
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_xmrig);
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_xmrig);
        *pub_api.lock().unwrap() = PubXmrigApi::new();
        *gui_api.lock().unwrap() = PubXmrigApi::new();
    }

    #[cold]
    #[inline(never)]
    // The "restart frontend" to a "frontend" function.
    // Basically calls to kill the current xmrig, waits a little, then starts the below function in a a new thread, then exit.
    pub fn restart_xmrig(
        helper: &Arc<Mutex<Self>>,
        state: &crate::disk::state::Xmrig,
        state_p2pool: &P2pool,
        p2pool_path: &Path,
        state_proxy: &XmrigProxy,
        path: &Path,
    ) -> bool {
        info!("XMRig | Attempting to restart...");
        if !Process::request_restart(&helper.lock().unwrap().xmrig, "XMRig") {
            return false;
        }

        let path = path.to_path_buf();
        let p2pool_path = p2pool_path.to_path_buf();
        // This thread lives to wait, start xmrig then die.
        thread::spawn(enc!((helper, state, state_p2pool, state_proxy)move || {
            let ready = || helper.lock().unwrap().xmrig.lock().unwrap().restart_ready();
            let mut starts = ready();
            while starts.is_none() {
                warn!("XMRig | Want to restart but process is still alive, waiting...");
                sleep!(1000);
                starts = ready();
            }
            if starts == Some(false) {
                info!("XMRig | Restart ... cancelled");
                return;
            }
            // Ok, process is not alive, start the new one!
            info!("XMRig | Old process seems dead, starting new one!");
            let state = Self::restart_state(state, &helper.lock().unwrap().xmrig);
            Self::start_xmrig(&helper, &state, &state_p2pool, &p2pool_path, &state_proxy, &path);
        }));
        info!("XMRig | Restart ... OK");
        true
    }

    fn restart_state(
        mut state: crate::disk::state::Xmrig,
        xmrig: &Mutex<Process>,
    ) -> crate::disk::state::Xmrig {
        if let Some(threads) = xmrig.lock().unwrap().threads.take() {
            state.current_threads = threads;
        }
        state
    }

    #[cold]
    #[inline(never)]
    pub fn start_xmrig(
        helper: &Arc<Mutex<Self>>,
        state: &crate::disk::state::Xmrig,
        p2pool_state: &P2pool,
        p2pool_path: &Path,
        proxy_state: &XmrigProxy,
        path: &Path,
    ) {
        let p2pool_state = &p2pool_state.with_params_file(p2pool_path);
        // get the stratum port of p2pool
        //
        let process_p2pool = Arc::clone(&helper.lock().unwrap().p2pool);
        let p2pool_img = Arc::clone(&helper.lock().unwrap().img_p2pool);

        let p2pool_stratum_port = p2pool_state.current_port(
            process_p2pool.lock().unwrap().is_alive(),
            &p2pool_img.lock().unwrap(),
        );
        helper.lock().unwrap().xmrig.lock().unwrap().set_starting();
        Self::mutate_img_xmrig(
            &helper.lock().unwrap().img_xmrig,
            state,
            p2pool_stratum_port,
        );
        let mode = if state.simple {
            StartOptionsMode::Simple
        } else if !state.arguments.is_empty() {
            StartOptionsMode::Custom
        } else {
            StartOptionsMode::Advanced
        };
        let args = Self::build_xmrig_args(state, mode, p2pool_stratum_port);
        // Print arguments & user settings to console
        crate::disk::print_dash(&format!("XMRig | Launch arguments: {args:#?}"));
        info!("XMRig | Using path: [{}]", path.display());

        // Spawn watchdog thread
        let process = Arc::clone(&helper.lock().unwrap().xmrig);
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_xmrig);
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_xmrig);
        let process_xvb = Arc::clone(&helper.lock().unwrap().xvb);
        let process_xp = Arc::clone(&helper.lock().unwrap().xmrig_proxy);
        let process_p2pool = Arc::clone(&helper.lock().unwrap().p2pool);
        let path = path.to_path_buf();
        let p2pool_state = p2pool_state.clone();
        let p2pool_img = Arc::clone(&helper.lock().unwrap().img_p2pool);
        let proxy_state = proxy_state.clone();
        let proxy_img = Arc::clone(&helper.lock().unwrap().img_proxy);
        let xmrig_img = Arc::clone(&helper.lock().unwrap().img_xmrig);
        let pub_api_xvb = Arc::clone(&helper.lock().unwrap().pub_api_xvb);
        let watch = XmrigWatch {
            process,
            gui_api,
            pub_api,
            process_xvb,
            process_xp,
            process_p2pool,
            pub_api_xvb,
            p2pool_state,
            p2pool_img,
            proxy_state,
            proxy_img,
            xmrig_img,
        };
        thread::spawn(move || Self::spawn_xmrig_watchdog(watch, args, path));
    }
    pub fn mutate_img_xmrig(
        img: &Mutex<ImgXmrig>,
        state: &crate::disk::state::Xmrig,
        stratum_port: u16,
    ) {
        if state.simple {
            *img.lock().unwrap() = ImgXmrig {
                threads: state.current_threads.to_string(),
                url: format!("127.0.0.1:{stratum_port} (Local P2Pool)"),
                api_port: XMRIG_API_PORT_DEFAULT,
                token: state.token.clone(),
                sent_to: Some(Pool::P2pool(stratum_port)),
                ..ImgXmrig::new()
            };
        } else if !state.arguments.is_empty() {
            // This parses the input and attempts to fill out
            // the [ImgXmrig]... This is pretty bad code...
            // Without --http-port, an XMRig config file may still enable the API, so the default
            // port is kept.
            let mut xmrig_image = ImgXmrig::new();
            for (option, arg) in option_values(&state.arguments) {
                match option {
                    "--threads" | "-t" => xmrig_image.threads = arg.to_string(),
                    "--http-host" => xmrig_image.api_host = super::reachable_host(arg),
                    "--http-port" => {
                        xmrig_image.api_port = arg.parse().unwrap_or(XMRIG_API_PORT_DEFAULT)
                    }
                    "--http-access-token" => xmrig_image.token = arg.to_string(),
                    _ => (),
                }
            }
            // XMRig mines on the first pool of its options.
            let first_pool = crate::disk::state::values(&state.arguments, &["--url", "-o"]).next();
            if let Some(pool) = first_pool {
                xmrig_image.url = pool.to_string();
            }
            // Custom options with --daemon mine solo: the watchdog must not take this start for the local P2Pool.
            xmrig_image.daemon = state
                .arguments
                .split_whitespace()
                .any(|arg| arg == "--daemon");
            *img.lock().unwrap() = xmrig_image;
        } else {
            let ip = if state.ip.is_empty() {
                "127.0.0.1"
            } else {
                localhost_ip(&state.ip)
            };
            let url = super::pool_url(ip, &state.port);
            *img.lock().unwrap() = ImgXmrig {
                url: url.clone(),
                threads: state.current_threads.to_string(),
                api_host: super::reachable_host(&state.api_ip),
                api_port: state.api_port.parse().unwrap_or(XMRIG_API_PORT_DEFAULT),
                token: state.token.clone(),
                daemon: state.daemon,
                ..ImgXmrig::new()
            };
        }
    }
    #[cold]
    #[inline(never)]
    // Takes in some [State/Xmrig] and parses it to build the actual command arguments.
    // Returns the [Vec] of actual arguments, and mutates the [ImgXmrig] for the main GUI thread
    // It returns a value... and mutates a deeply nested passed argument... this is some pretty bad code...
    pub fn build_xmrig_args(
        state: &crate::disk::state::Xmrig,
        // Allows to provide a different mode without mutating the state
        mode: StartOptionsMode,
        p2pool_stratum_port: u16,
    ) -> Vec<String> {
        let mut args = Vec::with_capacity(500);
        // some args needs to be added to both simple/advanced
        match mode {
            StartOptionsMode::Simple | StartOptionsMode::Advanced => {
                args.push("--no-color".to_string()); // No color escape codes
                args.push(format!("--http-access-token={}", state.token)); // HTTP API Port
                args.push("--http-no-restricted".to_string());
                args.push("--threads".to_string());
                args.push(state.current_threads.to_string()); // Threads
                if state.pause != 0 {
                    args.push("--pause-on-active".to_string());
                    args.push(state.pause.to_string());
                } // Pause on active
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
                args.push("--url".to_string());
                args.push(format!("127.0.0.1:{p2pool_stratum_port}")); // Local P2Pool (the default)
                args.push("--user".to_string());
                args.push(rig); // Rig name
                args.push("--http-host".to_string());
                args.push("127.0.0.1".to_string()); // HTTP API IP
                args.push("--http-port".to_string());
                args.push("18088".to_string()); // HTTP API Port
            }
            StartOptionsMode::Advanced => {
                let ip = if state.ip.is_empty() {
                    "127.0.0.1"
                } else {
                    localhost_ip(&state.ip)
                };
                let api_ip = if state.api_ip.is_empty() {
                    "127.0.0.1".to_string()
                } else {
                    localhost_ip(&state.api_ip).to_string()
                };
                let api_port = if state.api_port.is_empty() {
                    "18088".to_string()
                } else {
                    state.api_port.to_string()
                };
                let url = super::pool_url(ip, &state.port);
                args.push("--user".to_string());
                args.push(state.address.clone()); // Wallet
                args.push(format!("--rig-id={}", state.rig)); // Rig ID
                args.push("--url".to_string());
                args.push(url.clone()); // IP/Port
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
                if state.daemon {
                    args.push("--daemon".to_string());
                } // Solo mining on a Monero node
            }
            StartOptionsMode::Custom => {
                // This parses the input and attempts to fill out
                // the [ImgXmrig]... This is pretty bad code...
                // custom args from user input
                // This parses the input
                args.extend(super::custom_options(&state.arguments));
            }
        }
        args
    }

    // We spawn [pkexec] on Unix, with XMRig being the argument.
    #[cfg(target_os = "linux")]
    fn create_xmrig_cmd_unix(args: Vec<String>, path_binary: PathBuf) -> Command {
        let mut cmd = Command::new("pkexec");
        cmd.arg(path_binary.clone());
        cmd.args(args);
        crate::helper::run_in_folder_of(&mut cmd, &path_binary);
        cmd
    }

    // pkexec runs XMRig once its admin prompt is answered, and XMRig then prints its banner. Until
    // then, the kill of pkexec cancels the prompt.
    #[cfg(target_os = "linux")]
    fn prompt_answered(
        pkexec: &mut Child,
        output: std::io::PipeReader,
        stopped: impl Fn() -> bool,
    ) -> std::io::Result<Option<Box<dyn std::io::Read + Send>>> {
        use std::io::Read;
        let (sender, first_read) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut output = output;
            let mut first = vec![0; 4096];
            let read = output.read(&mut first).map(|n| {
                first.truncate(n);
                first
            });
            let _ = sender.send((read, output));
        });
        let ready = || {
            first_read
                .try_recv()
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::WouldBlock))
        };
        let prompted = super::wait_ready(pkexec, ready, stopped, "pkexec", "XMRig wrote a line")?;
        let Some((first, output)) = prompted else {
            return Ok(None);
        };
        // The output starts with what was read while waiting.
        Ok(Some(Box::new(std::io::Cursor::new(first?).chain(output))))
    }

    // osascript opens the input of XMRig once the user accepted its admin prompt.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn open_input(
        input: &Path,
        log: &Path,
        prompt: &mut Child,
        program: &str,
        stopped: impl Fn() -> bool,
    ) -> std::io::Result<Option<std::fs::File>> {
        use std::os::unix::fs::OpenOptionsExt;
        // Fails at once while nothing reads the input, and its writes return at once on a full
        // input.
        let open = || {
            std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(input)
                .map_err(|e| match e.raw_os_error() {
                    Some(libc::ENXIO) => std::io::ErrorKind::WouldBlock.into(),
                    _ => e,
                })
        };
        super::wait_ready(prompt, open, stopped, program, "XMRig read its input").map_err(|e| {
            let reason = std::fs::read_to_string(log).unwrap_or_default();
            std::io::Error::new(e.kind(), format!("{e}\n{}", reason.trim()).trim_end())
        })
    }

    // The root shell of a cancelled start can come late, and would read the input of the next
    // start under the same name.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn input_name() -> String {
        use std::sync::atomic::{AtomicU32, Ordering};
        static STARTS: AtomicU32 = AtomicU32::new(0);
        let start = STARTS.fetch_add(1, Ordering::Relaxed);
        format!("xmrig_input_{}_{start}", std::process::id())
    }

    // The input of XMRig is a FIFO, and its output the log that its -l option writes.
    #[cfg(target_os = "macos")]
    fn start_macos(
        args: Vec<String>,
        path: PathBuf,
        stopped: impl Fn() -> bool,
    ) -> std::io::Result<Option<(Child, std::fs::File, std::fs::File)>> {
        use nix::sys::stat::Mode;
        let temp_dir = std::env::temp_dir();
        let input_path = temp_dir.join(Self::input_name());
        let output_path = temp_dir.join("xmrig_output");
        let _ = std::fs::remove_file(&output_path);
        std::fs::create_dir_all(&temp_dir)?;
        nix::unistd::mkfifo(&input_path, Mode::S_IRWXU)?;
        let started = Self::start_with_fifo(args, path, &input_path, &output_path, stopped);
        // Its name serves until both ends are open.
        let _ = std::fs::remove_file(&input_path);
        started
    }

    #[cfg(target_os = "macos")]
    fn start_with_fifo(
        args: Vec<String>,
        path: PathBuf,
        input_path: &Path,
        output_path: &Path,
        stopped: impl Fn() -> bool,
    ) -> std::io::Result<Option<(Child, std::fs::File, std::fs::File)>> {
        // Opened before the admin prompt, after which a failure would leave XMRig out of reach.
        let output = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(output_path)?;
        let mut cmd = Self::create_xmrig_cmd_macos(args, path, input_path, output_path)?;
        // The console then shows why osascript failed.
        #[cfg(target_arch = "x86_64")]
        cmd.stderr(std::fs::OpenOptions::new().append(true).open(output_path)?);
        let mut prompt = cmd.spawn()?;
        let program = cmd.get_program().to_string_lossy();
        let input = Self::open_input(input_path, output_path, &mut prompt, &program, stopped)
            // The admin prompt would stay open.
            .inspect_err(|_| {
                let _ = prompt.kill();
            })?;
        let Some(input) = input else {
            return Ok(None);
        };
        #[cfg(target_arch = "x86_64")]
        (&input).write_all(b"go\n")?;
        Ok(Some((prompt, input, output)))
    }

    #[cfg(target_os = "macos")]
    fn create_xmrig_cmd_macos(
        mut args: Vec<String>,
        path: PathBuf,
        input_path: &Path,
        output_path: &Path,
    ) -> std::io::Result<Command> {
        args.push("-l".to_string());
        args.push(output_path.display().to_string());

        cfg_if!(
            // For Apple Silicon macs, sudo doesn't improve performance and osascript blocks use of performance cores
            if #[cfg(target_arch = "aarch64")] {
                use std::fs::{File, OpenOptions};

                let out_file = File::create(output_path)?;
                let in_file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(input_path)?;
                let mut cmd = Command::new(&path);
                cmd.args(args);
                // XMRig writes why its arguments are wrong there.
                cmd.stderr(out_file.try_clone()?);
                cmd.stdout(out_file);
                cmd.stdin(in_file);
            } else {
                let mut cmd = Command::new("osascript");
                cmd.arg("-e");
                cmd.arg(Self::admin_prompt(&Self::xmrig_script(&path, &args, input_path)));
            }
        );
        crate::helper::run_in_folder_of(&mut cmd, &path);
        Ok(cmd)
    }

    // The command of the root shell that runs XMRig after the macOS admin prompt.
    #[cfg(any(all(target_os = "macos", target_arch = "x86_64"), all(test, unix)))]
    fn xmrig_script(path: &Path, args: &[String], input: &Path) -> String {
        let quote = |arg: &str| shell_escape::unix::escape(arg.into()).into_owned();
        let xmrig = std::iter::once(path.display().to_string())
            .chain(args.iter().cloned())
            .map(|arg| quote(&arg))
            .collect::<Vec<_>>()
            .join(" ");
        // Gupax writes "go" once it opened the input, which a cancelled start removes.
        format!(
            "[ -p {0} ] && exec <> {0} && read go && [ \"$go\" = go ] && exec {xmrig}",
            quote(&input.display().to_string())
        )
    }

    // `do shell script` takes the command as an AppleScript string.
    #[cfg(any(all(target_os = "macos", target_arch = "x86_64"), all(test, unix)))]
    fn admin_prompt(script: &str) -> String {
        let script = script.replace('\\', "\\\\").replace('"', "\\\"");
        format!("do shell script \"{script}\" with administrator privileges")
    }

    #[cold]
    #[inline(never)]
    // The XMRig watchdog. Spawns 1 OS thread for reading a PTY (STDOUT+STDERR), and combines the [Child] with a PTY so STDIN actually works.
    // This isn't actually async, a tokio runtime is unfortunately needed because [Hyper] is an async library (HTTP API calls)
    #[tokio::main]
    async fn spawn_xmrig_watchdog(watch: XmrigWatch, args: Vec<String>, path: PathBuf) {
        let stopped = || watch.process.lock().unwrap().signal == ProcessSignal::Stop;
        cfg_if! {
            if #[cfg(windows)] {
                let started = super::elevated::start(
                    &path,
                    &args,
                    super::elevated::powershell,
                    stopped,
                    crate::components::update::GUPAX_REPLACED
                        .load(std::sync::atomic::Ordering::Relaxed),
                );
            } else if #[cfg(target_os = "linux")] {
                let started = crate::helper::spawn_piped(Self::create_xmrig_cmd_unix(args, path))
                    .and_then(|(mut pkexec, stdin, stdout)| {
                        let stdout = Self::prompt_answered(&mut pkexec, stdout, stopped)?;
                        Ok(stdout.map(|stdout| (pkexec, stdin, stdout)))
                    });
            } else if #[cfg(target_os = "macos")] {
                let started = Self::start_macos(args, path, stopped);
            }
        }
        let Some(started) = started.transpose() else {
            info!("XMRig Watchdog | Stopped before it started");
            watch.process.lock().unwrap().cancel_start();
            return;
        };
        let Some((child_pty, stdin, stdout)) = crate::helper::started(
            started,
            &mut watch.process.lock().unwrap(),
            &mut watch.gui_api.lock().unwrap().output,
        ) else {
            return;
        };
        Self::watch_xmrig(child_pty, stdin, stdout, watch).await;
    }

    #[allow(clippy::await_holding_lock)]
    async fn watch_xmrig(
        child_pty: Child,
        stdin: impl IoWrite + Send + 'static,
        stdout: impl std::io::Read + Send + 'static,
        watch: XmrigWatch,
    ) {
        let XmrigWatch {
            process,
            gui_api,
            pub_api,
            process_xvb,
            process_xp,
            process_p2pool,
            ref pub_api_xvb,
            ref p2pool_state,
            ref p2pool_img,
            ref proxy_state,
            ref proxy_img,
            xmrig_img,
        } = watch;
        let mut xmrig = XmrigChild {
            child: child_pty,
            stdin: Box::new(stdin),
        };
        let (stdout, output_end) = output(Box::new(stdout));

        debug!("XMRig | Clearing GUI output...");
        gui_api.lock().unwrap().output.clear();

        // 3. Set process state
        debug!("XMRig | Setting process state...");
        let mut lock = process.lock().unwrap();
        lock.state = ProcessState::NotMining;
        lock.reset_signal_on_start();
        lock.start = Instant::now();
        lock.clear_output();
        drop(lock);

        let output_parse = Arc::clone(&process.lock().unwrap().output_parse);
        let output_pub = Arc::clone(&process.lock().unwrap().output_pub);
        // The reader blocks until the output of XMRig ends, which a forked XMRig keeps open.
        thread::spawn(
            enclose!((pub_api_xvb, process_xp, p2pool_state, p2pool_img, process_p2pool, proxy_img, proxy_state) move || {
                Self::read_pty_xmrig(output_parse, output_pub, stdout, process_xvb, process_xp, process_p2pool, &pub_api_xvb, &p2pool_state, &p2pool_img, &proxy_img, &proxy_state);
            }),
        );

        let client = local_client();
        let token = &xmrig_img.lock().unwrap().token.clone();
        let start = process.lock().unwrap().start;
        let api_uri_config = {
            let img = xmrig_img.lock().unwrap();
            super::url_api_xrig(&img.api_host, img.api_port, XMRIG_API_CONFIG_ENDPOINT)
        };
        let api_uri_summary = {
            let img = xmrig_img.lock().unwrap();
            super::url_api_xrig(&img.api_host, img.api_port, XMRIG_API_SUMMARY_ENDPOINT)
        };
        info!("XMRig | Final API URI: {api_uri_config}");

        // Reset stats before loop
        *pub_api.lock().unwrap() = PubXmrigApi::new();
        *gui_api.lock().unwrap() = PubXmrigApi::new();
        // pool used for process Status tab
        pub_api.lock().unwrap().pool = None;
        // 5. Loop as watchdog
        info!("XMRig | Entering watchdog mode... woof!");
        let hashrate_provider =
            HashrateProvider::Xmrig(gui_api.clone(), xmrig_img.clone(), client.clone());
        let proxy_alive = process_xp.lock().unwrap().is_alive();
        let p2pool_port = p2pool_state.current_port(
            process_p2pool.lock().unwrap().is_alive(),
            &p2pool_img.lock().unwrap(),
        );
        let proxy_port =
            proxy_state.pool_port(proxy_alive, &proxy_img.lock().unwrap(), p2pool_port);
        let mut start_pool = Self::start_pool(&xmrig_img.lock().unwrap(), proxy_port);
        let mut mined_pool = None;
        loop {
            // Set timer
            let now = Instant::now();
            debug!("XMRig Watchdog | ----------- Start of loop -----------");

            // Check if the process secretly died without us knowing :)
            if check_died(
                &mut xmrig,
                &output_end,
                &process,
                &start,
                &gui_api,
                &pub_api,
            ) {
                break;
            }
            // Stop on [Stop/Restart] SIGNAL
            if signal_end(
                &process,
                Some(&mut xmrig),
                &output_end,
                &start,
                &gui_api,
                &pub_api,
            ) {
                break;
            }
            // Check vector of user input
            check_user_input(&process, &mut xmrig.stdin);
            // Check if logs need resetting
            debug!("XMRig Watchdog | Attempting GUI log reset check");
            {
                let mut lock = gui_api.lock().unwrap();
                Self::check_reset_gui_output(&mut lock.output, ProcessName::Xmrig);
            }
            // Always update from output
            debug!("XMRig Watchdog | Starting [update_from_output()]");
            {
                let process_p2pool_lock = &process_p2pool.lock().unwrap();
                let mut process_lock = process.lock().unwrap();
                let process_xp_lock = &process_xp.lock().unwrap();
                let mut pub_api_lock = pub_api.lock().unwrap();
                PubXmrigApi::update_from_output(
                    &mut pub_api_lock,
                    start.elapsed(),
                    &mut process_lock,
                    process_p2pool_lock,
                    process_xp_lock,
                    proxy_img,
                    p2pool_img,
                    proxy_state,
                    p2pool_state,
                );
            }
            // Send an HTTP API request
            debug!("XMRig Watchdog | Attempting HTTP API request...");
            let summary = match PrivXmrigApi::request_xmrig_api(&client, &api_uri_summary, token)
                .await
            {
                Ok(priv_api) => {
                    debug!("XMRig Watchdog | HTTP API request OK, attempting [update_from_priv()]");
                    PubXmrigApi::update_from_priv(&pub_api, priv_api);
                    Ok(())
                }
                Err(err) => {
                    warn!(
                        "XMRig Watchdog | Could not send HTTP API request to: {api_uri_summary}\n{err}"
                    );
                    Err(err)
                }
            };
            Self::follow_threads_slider(
                summary,
                &process,
                &client,
                &api_uri_config,
                token,
                &xmrig_img,
                &gui_api,
            )
            .await;
            debug!("XMRig Watchdog | update from priv ok");
            // unlock first process_xp and then pub_api
            let p2pool_alive = process_p2pool.lock().unwrap().is_alive().to_owned();
            // A starting, stopping or restarting P2Pool can have no process.
            let p2pool_alive =
                p2pool_alive && process_p2pool.lock().unwrap().state != ProcessState::Middle;
            let xp_alive = process_xp.lock().unwrap().is_alive().to_owned();
            let local_proxy_port = proxy_img.lock().unwrap().local_port();
            let xmrig_pool = pub_api.lock().unwrap().pool.to_owned();
            let connection_overdue = pub_api.lock().unwrap().connection_overdue;
            let p2pool_port = p2pool_state.current_port(p2pool_alive, &p2pool_img.lock().unwrap());
            let lost = Self::lost_pool(
                hashrate_provider.may_be_on(),
                &mut mined_pool,
                xmrig_pool,
                start_pool.as_ref(),
                connection_overdue,
                xp_alive,
                local_proxy_port,
                p2pool_port,
            );
            if let Some(reason) = Self::move_reason(lost, p2pool_alive, &mut start_pool) {
                info!(
                    "XMRig Process |  redirect xmrig to p2pool since {reason} and p2pool is alive"
                );
                let pool = Pool::P2pool(p2pool_port);
                if let Err(err) = hashrate_provider.update_config(&pool).await {
                    // show to console error about updating xmrig config
                    warn!("XMRig Process | Failed request HTTP API Xmrig");
                    output_console(
                        &mut gui_api.lock().unwrap().output,
                        &format!("Failure to update xmrig config with HTTP API.\nError: {err}"),
                        ProcessName::Xmrig,
                    );
                } else {
                    debug!("XMRig Process | mining on P2Pool pool");
                }
            }
            // Sleep (only if 900ms hasn't passed)
            sleep_end_loop(now, ProcessName::Xmrig.log_name()).await;
        }

        // 5. If loop broke, we must be done here.
        info!("XMRig Watchdog | Watchdog thread exiting... Goodbye!");
    }

    #[allow(clippy::too_many_arguments)]
    fn lost_pool(
        sent: Vec<(Option<Pool>, Instant)>,
        mined: &mut Option<Pool>,
        shown: Option<Pool>,
        start_pool: Option<&Pool>,
        connection_overdue: bool,
        xp_alive: bool,
        proxy_port: u16,
        p2pool_port: u16,
    ) -> Option<&'static str> {
        sent.into_iter().find_map(|(sent_to, sent_at)| {
            let shown = Self::reached_pool(shown.clone(), sent_to.as_ref(), sent_at.elapsed());
            let sent_to = Self::given_pool(sent_to, start_pool, connection_overdue);
            Self::lost_local_pool(mined, shown, sent_to, xp_alive, proxy_port, p2pool_port)
        })
    }

    // XMRig is on the pool Gupax last gave it, or else on the last one it showed. `mined` keeps
    // that one, since XMRig shows no pool once it lost its jobs.
    fn lost_local_pool(
        mined: &mut Option<Pool>,
        shown: Option<Pool>,
        sent_to: Option<Pool>,
        xp_alive: bool,
        proxy_port: u16,
        p2pool_port: u16,
    ) -> Option<&'static str> {
        let lost_jobs = shown.is_none();
        if shown.as_ref().is_some_and(|pool| !Self::dev_donation(pool)) {
            *mined = shown;
        }
        match sent_to.as_ref().or(mined.as_ref()) {
            Some(Pool::XmrigProxy(_)) if !xp_alive => Some("XMRig-Proxy is not alive"),
            // Gupax sends XMRig to 127.0.0.1. XMRig can show another address of this machine.
            Some(Pool::XmrigProxy(port)) if sent_to.is_some() && *port != proxy_port => {
                Some("XMRig-Proxy listens on another address")
            }
            Some(Pool::P2pool(port)) if *port != p2pool_port => {
                Some("p2pool listens on another port")
            }
            Some(Pool::XvBEurope(_)) if sent_to.is_some() && lost_jobs => {
                Some("its XvB pool gives no job")
            }
            _ => None,
        }
    }

    // A start pool on this machine, on another port than XMRig-Proxy, is treated as the local
    // P2Pool.
    fn own_p2pool(url: &str, proxy_port: u16) -> Option<Pool> {
        let address = url.rsplit_once("://").map_or(url, |(_, address)| address);
        let (host, port) = address.rsplit_once(':')?;
        let port = port.parse().ok()?;
        (crate::regex::local_host(host) && port != proxy_port).then_some(Pool::P2pool(port))
    }

    // A Monero node on this machine, mined on solo, is not the local P2Pool: XMRig stays on it.
    fn start_pool(img: &ImgXmrig, proxy_port: u16) -> Option<Pool> {
        Self::own_p2pool(&img.url, proxy_port).filter(|_| !img.daemon)
    }

    // XMRig whose first connection is overdue is still on the pool of its start options.
    fn given_pool(
        sent_to: Option<Pool>,
        start_pool: Option<&Pool>,
        connection_overdue: bool,
    ) -> Option<Pool> {
        sent_to.or_else(|| start_pool.filter(|_| connection_overdue).cloned())
    }

    // The reason to send XMRig to P2Pool at this pass. The start pool gets one try: a move that
    // fails would fail at every pass.
    fn move_reason(
        lost: Option<&'static str>,
        p2pool_alive: bool,
        start_pool: &mut Option<Pool>,
    ) -> Option<&'static str> {
        let reason = lost.filter(|_| p2pool_alive)?;
        *start_pool = None;
        Some(reason)
    }

    // XMRig also reports its dev donation pool in its output.
    pub(super) fn dev_donation(pool: &Pool) -> bool {
        let Pool::Custom(host, _) = pool else {
            return false;
        };
        host.starts_with("donate.") && host.ends_with(".xmrig.com")
    }

    // XMRig prints nothing while the pool it is sent to does not answer: it keeps showing the pool
    // it left. An XvB pool gets 10 s to give its first job.
    fn reached_pool(
        shown: Option<Pool>,
        sent_to: Option<&Pool>,
        since_sent: Duration,
    ) -> Option<Pool> {
        let to_xvb = matches!(sent_to, Some(Pool::XvBEurope(_)));
        let overdue = to_xvb && since_sent >= Duration::from_secs(10);
        shown.filter(|pool| !overdue || Some(pool) == sent_to || Self::dev_donation(pool))
    }

    async fn follow_threads_slider(
        summary: anyhow::Result<()>,
        process: &Mutex<Process>,
        client: &Client,
        url_api: &str,
        token: &str,
        xmrig_img: &Mutex<ImgXmrig>,
        gui_api: &Mutex<PubXmrigApi>,
    ) {
        let change = {
            let mut xmrig = process.lock().unwrap();
            // XMRig cannot apply a new thread count while it has no job. A restart applies the
            // changes made after the Restart click.
            if xmrig.state != ProcessState::Alive {
                return;
            }
            // A failed change is sent again only when the slider moves.
            xmrig.threads.take()
        };
        let Some(threads) = change else {
            return;
        };
        // XvB and the XMRig-Proxy watchdog change the pool from their own threads. A pool change
        // within a few ms of this edit can cancel it, or be cancelled by it, until the next slider
        // move or pool change.
        let edit = async {
            // The XMRig API answers once XMRig mines.
            summary?;
            super::edit_config(client, url_api, token, super::API_TIMEOUT, |config| {
                // The XMRig --threads option writes to this profile.
                super::set_field(config, "/cpu/*/threads", threads)
            })
            .await?;
            anyhow::Ok(())
        };
        match edit.await {
            Ok(()) => xmrig_img.lock().unwrap().threads = threads.to_string(),
            Err(err) => output_console(
                &mut gui_api.lock().unwrap().output,
                &format!("Failure to set the threads of XMRig with its HTTP API.\nError: {err:#}"),
                ProcessName::Xmrig,
            ),
        }
    }
}

//---------------------------------------------------------------------------------------------------- [ImgXmrig]
#[derive(Debug, Clone)]
pub struct ImgXmrig {
    pub threads: String,
    pub url: String,
    pub api_host: String,
    pub api_port: u16,
    pub token: String,
    pub sent_to: Option<Pool>, // The pool of a Simple start or of the last change XMRig answered
    pub sent_at: Instant,
    pub unanswered: Vec<Unanswered>,
    pub daemon: bool, // XMRig mines solo on the RPC port of a Monero node
}

impl Default for ImgXmrig {
    fn default() -> Self {
        Self::new()
    }
}

impl ImgXmrig {
    pub fn new() -> Self {
        Self {
            threads: "???".to_string(),
            url: "???".to_string(),
            api_host: "127.0.0.1".to_string(),
            api_port: XMRIG_API_PORT_DEFAULT,
            token: String::new(),
            sent_to: None,
            sent_at: Instant::now(),
            unanswered: Vec::new(),
            daemon: false,
        }
    }
}

//---------------------------------------------------------------------------------------------------- Public XMRig API
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PubXmrigApi {
    pub output: String,
    pub uptime: HumanTime,
    pub worker_id: String,
    pub resources: String,
    pub hashrate: String,
    pub diff: String,
    pub accepted: String,
    pub rejected: String,
    pub hashrate_raw: f32,
    pub hashrate_raw_1m: f32,
    pub hashrate_raw_15m: f32,
    pub pool: Option<Pool>,
    pub connection_overdue: bool,
}

impl Default for PubXmrigApi {
    fn default() -> Self {
        Self::new()
    }
}

impl PubXmrigApi {
    pub fn new() -> Self {
        Self {
            output: String::new(),
            uptime: HumanTime::new(),
            worker_id: UNKNOWN_DATA.to_string(),
            resources: UNKNOWN_DATA.to_string(),
            hashrate: UNKNOWN_DATA.to_string(),
            diff: UNKNOWN_DATA.to_string(),
            accepted: UNKNOWN_DATA.to_string(),
            rejected: UNKNOWN_DATA.to_string(),
            hashrate_raw: 0.0,
            hashrate_raw_1m: 0.0,
            hashrate_raw_15m: 0.0,
            pool: None,
            connection_overdue: false,
        }
    }

    #[inline]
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

    // This combines the buffer from the PTY thread [output_pub]
    // with the actual [PubApiXmrig] output field.
    #[allow(clippy::too_many_arguments)]
    pub fn update_from_output(
        public: &mut Self,
        elapsed: std::time::Duration,
        process: &mut Process,
        process_p2pool: &Process,
        process_proxy: &Process,
        proxy_img: &Arc<Mutex<ImgProxy>>,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
        proxy_state: &XmrigProxy,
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
        // 2. Check for "new job"/"no active...", where the last line counts.
        let last = output_parse.lines().rev().find(|line| {
            XMRIG_REGEX.new_job.is_match(line) || XMRIG_REGEX.not_mining.is_match(line)
        });
        if last.is_some_and(|line| XMRIG_REGEX.new_job.is_match(line)) {
            process.state.set_running(ProcessState::Alive);
            let p2pool_port =
                p2pool_state.current_port(process_p2pool.is_alive(), &p2pool_img.lock().unwrap());
            let proxy_port = proxy_state.pool_port(
                process_proxy.is_alive(),
                &proxy_img.lock().unwrap(),
                p2pool_port,
            );
            // get the pool we mine on to put it on stats
            if let Some(name_pool) =
                crate::regex::detect_pool_xmrig(&output_parse, proxy_port, p2pool_port)
            {
                public.pool = Some(name_pool);
            }
        } else if last.is_some() {
            process.state.set_running(ProcessState::NotMining);
            public.pool = None;
        }

        // 3. Throw away [output_parse]
        output_parse.clear();
        drop(output_parse);
    }

    // Formats raw private data into ready-to-print human readable version.
    fn update_from_priv(public: &Arc<Mutex<Self>>, private: PrivXmrigApi) {
        let mut public = public.lock().unwrap();
        let hashrate_raw = match private.hashrate.total.first() {
            Some(Some(h)) => *h,
            _ => 0.0,
        };
        let hashrate_raw_1m = match private.hashrate.total.get(1) {
            Some(Some(h)) => *h,
            _ => 0.0,
        };
        let hashrate_raw_15m = match private.hashrate.total.last() {
            Some(Some(h)) => *h,
            _ => 0.0,
        };
        let total_hasrate = private
            .hashrate
            .total
            .iter()
            .map(|x| x.as_ref().map(|y| *y as u64))
            .collect::<Vec<Option<u64>>>();
        *public = Self {
            worker_id: private.worker_id,
            resources: HumanNumber::from_load(private.resources.load_average).to_string(),
            hashrate: HumanNumber::from_hashrate(&total_hasrate).to_string(),
            diff: Unsigned::from(private.connection.diff as usize).to_string(),
            accepted: Unsigned::from(private.connection.accepted as usize).to_string(),
            rejected: Unsigned::from(private.connection.rejected as usize).to_string(),
            hashrate_raw,
            hashrate_raw_1m,
            hashrate_raw_15m,
            // XMRig names its pool from its first connection. A pool that works gets one well
            // within these 10 s of uptime.
            connection_overdue: private.connection.pool.is_empty() && private.uptime >= 10,
            ..std::mem::take(&mut *public)
        }
    }
}

//---------------------------------------------------------------------------------------------------- Private XMRig API
// This matches to some JSON stats in the HTTP call [summary],
// e.g: [wget -qO- localhost:18085/1/summary].
// XMRig doesn't initialize stats at 0 (or 0.0) and instead opts for [null]
// which means some elements need to be wrapped in an [Option] or else serde will [panic!].
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PrivXmrigApi {
    worker_id: String,
    uptime: u64,
    resources: Resources,
    connection: Connection,
    hashrate: Hashrate,
}

impl PrivXmrigApi {
    #[inline]
    // Send an HTTP request to XMRig's API, serialize it into [Self] and return it
    async fn request_xmrig_api(
        client: &Client,
        api_uri: &str,
        token: &str,
    ) -> std::result::Result<Self, anyhow::Error> {
        let request = super::with_token(client.get(api_uri), token);
        Ok(request
            .timeout(std::time::Duration::from_millis(5000))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
struct Resources {
    load_average: [Option<f32>; 3],
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct Connection {
    pool: String,
    diff: u128,
    accepted: u128,
    rejected: u128,
}

//  get the API port that would be used if xmrig was started with the current settings
// pub fn get_xmrig_api_port(xmrig_state: &Xmrig) -> u16 {
//     if xmrig_state.simple {
//         XMRIG_API_PORT_DEFAULT
//     } else if !xmrig_state.arguments.is_empty() {
//         let mut last = "";
//         for arg in xmrig_state.arguments.split_whitespace() {
//             if last == "--http-host" {
//                 return last.parse().unwrap_or(XMRIG_API_PORT_DEFAULT);
//             }
//             last = arg;
//         }
//         return XMRIG_API_PORT_DEFAULT;
//     } else {
//         return xmrig_state
//             .api_port
//             .parse()
//             .unwrap_or(XMRIG_API_PORT_DEFAULT);
//     }
// }

#[cfg(test)]
mod tests {
    use super::super::WorkerError;
    use super::super::url_api_xrig;
    use super::super::xmrig_proxy::PubXmrigProxyApi;
    use super::*;
    use crate::app::panels::middle::ThreadsGiven;
    use crate::helper::{block_on, not_alive, shell_command, within};
    use serde_json::Value;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;

    fn xmrig() -> Arc<Mutex<Process>> {
        let process = not_alive(ProcessName::Xmrig);
        process.lock().unwrap().state = ProcessState::Alive;
        process
    }

    type StandIn = (Child, Box<dyn IoWrite + Send>, Box<dyn Read + Send>);

    // Plays XMRig, with its input and output piped.
    fn stand_in(mut cmd: Command) -> StandIn {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        (child, Box::new(stdin), Box::new(stdout))
    }

    // A stand-in that exited once it ran `script`.
    fn exited(script: &str) -> StandIn {
        let mut xmrig_run = stand_in(shell_command(script, script));
        xmrig_run.0.wait().unwrap();
        xmrig_run
    }

    // Returns the console output once the watchdog loop of `process` ended.
    fn watch(xmrig_run: StandIn, process: &Arc<Mutex<Process>>) -> String {
        watch_with(
            xmrig_run,
            process,
            ImgXmrig::new(),
            not_alive(ProcessName::P2pool),
        )
    }

    fn watch_with(
        (child, stdin, stdout): StandIn,
        process: &Arc<Mutex<Process>>,
        xmrig_img: ImgXmrig,
        p2pool: Arc<Mutex<Process>>,
    ) -> String {
        let gui_api = Arc::new(Mutex::new(PubXmrigApi::new()));
        let watch = XmrigWatch {
            process: Arc::clone(process),
            gui_api: Arc::clone(&gui_api),
            pub_api: Arc::new(Mutex::new(PubXmrigApi::new())),
            process_xvb: not_alive(ProcessName::Xvb),
            process_xp: not_alive(ProcessName::XmrigProxy),
            process_p2pool: p2pool,
            pub_api_xvb: Arc::new(Mutex::new(PubXvbApi::new())),
            p2pool_state: P2pool::default(),
            p2pool_img: Arc::new(Mutex::new(ImgP2pool::new())),
            proxy_state: XmrigProxy::default(),
            proxy_img: Arc::new(Mutex::new(ImgProxy::new())),
            xmrig_img: Arc::new(Mutex::new(xmrig_img)),
        };
        within(move || block_on(Helper::watch_xmrig(child, stdin, stdout, watch)));
        gui_api.lock().unwrap().output.clone()
    }

    // Tells whether the XMRig reader reads from a thread of the watchdog's runtime.
    struct RuntimeProbe(mpsc::Sender<bool>);

    impl Read for RuntimeProbe {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.0.send(tokio::runtime::Handle::try_current().is_ok());
            Ok(0)
        }
    }

    #[test]
    fn xmrig_reader_runs_apart_from_the_watchdog_runtime() {
        let (sender, on_runtime) = mpsc::channel();
        let (xmrig_run, stdin, _) = exited("exit 3");
        watch((xmrig_run, stdin, Box::new(RuntimeProbe(sender))), &xmrig());
        assert!(!on_runtime.recv_timeout(Duration::from_secs(5)).unwrap());
    }

    // Exits once it reads the Ctrl+C of the watchdog.
    #[cfg(windows)]
    fn until_ctrl_c() -> Command {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", "[void][Console]::In.Read()"]);
        cmd
    }

    #[cfg(unix)]
    fn until_ctrl_c() -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "dd bs=1 count=1 >/dev/null 2>&1"]);
        cmd
    }

    #[test]
    fn watchdog_stops_xmrig_on_its_stop_signal() {
        let process = xmrig();
        process.lock().unwrap().signal = ProcessSignal::Stop;
        let output = watch(stand_in(until_ctrl_c()), &process);
        assert!(output.contains("XMRig stopped"), "{output}");
        assert_eq!(process.lock().unwrap().state, ProcessState::Dead);
    }

    #[test]
    fn watchdog_shows_the_last_lines_of_xmrig_before_its_exit_status() {
        let process = xmrig();
        let output = watch(exited("echo ABOUT XMRig && exit 3"), &process);
        let exit = output.find("Exit status: [Failed]").expect(&output);
        assert!(output[..exit].contains("ABOUT XMRig"), "{output}");
        assert_eq!(process.lock().unwrap().state, ProcessState::Failed);
    }

    const TOKEN: &str = "token";

    // The config as the XMRig API returns it.
    fn xmrig_config(pool: &str) -> Value {
        serde_json::json!({
            "http": {"enabled": true, "host": "127.0.0.1", "port": 18088, "restricted": false},
            "cpu": {
                "enabled": true,
                "huge-pages": true,
                "*": {"intensity": 1, "threads": 8, "affinity": -1},
            },
            "pools": [{
                "url": pool,
                "user": crate::GUPAX_VERSION_UNDERSCORE,
                "rig-id": crate::GUPAX_VERSION_UNDERSCORE,
                "tls": false,
                "keepalive": false,
            }],
        })
    }

    fn xmrig_answers(api: &mut mockito::Server, config: &Value) -> mockito::Mock {
        api.mock("GET", "/1/config")
            .match_header("authorization", format!("Bearer {TOKEN}").as_str())
            .with_body(config.to_string())
            .create()
    }

    fn xmrig_receives(api: &mut mockito::ServerGuard, config: Value) -> mockito::Mock {
        api.mock("PUT", "/1/config")
            .match_header("authorization", format!("Bearer {TOKEN}").as_str())
            .match_body(mockito::Matcher::Json(config))
            .create()
    }

    // XMRig as XvB accesses it, with `api` as its API.
    fn hashrate_provider(api: &mockito::Server) -> HashrateProvider {
        let img = ImgXmrig {
            api_port: api.socket_address().port(),
            token: TOKEN.to_string(),
            ..ImgXmrig::new()
        };
        HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(img)),
            local_client(),
        )
    }

    #[test]
    fn a_pool_change_reaches_xmrig_and_keeps_its_threads() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        let received = xmrig_receives(&mut api, xmrig_config("127.0.0.1:3355"));
        block_on(hashrate_provider(&api).update_config(&Pool::XmrigProxy(3355))).unwrap();
        received.assert();
    }

    // XMRig-Proxy as XvB accesses it, with `api` as its API.
    fn proxy_provider(api: &mockito::Server) -> HashrateProvider {
        let img = ImgProxy {
            api_port: api.socket_address().port(),
            token: TOKEN.to_string(),
            ..ImgProxy::new()
        };
        HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(img)),
            local_client(),
        )
    }

    // Both miners take a pool change the same way.
    const MINERS: [fn(&mockito::Server) -> HashrateProvider; 2] =
        [hashrate_provider, proxy_provider];

    fn answered(miner: &HashrateProvider) -> Option<Pool> {
        miner.with_record(|record| record.sent_to.clone())
    }

    // The record of a change that `miner` answered at `at`.
    fn sent_earlier(miner: &HashrateProvider, pool: Pool, at: Instant) {
        match miner {
            HashrateProvider::Xmrig(_, img, _) => {
                let mut img = img.lock().unwrap();
                (img.sent_to, img.sent_at) = (Some(pool), at);
            }
            HashrateProvider::Proxy(_, img, _) => {
                let mut img = img.lock().unwrap();
                (img.sent_to, img.sent_at) = (Some(pool), at);
            }
        }
    }

    fn unanswered(miner: &HashrateProvider) -> bool {
        miner.with_record(|record| !record.unanswered.is_empty())
    }

    fn ended(miner: &HashrateProvider, pool: Pool, at: Instant) {
        let id = miner.with_record(|record| record.send(pool, at));
        miner.with_record(|record| record.end(id));
    }

    #[test]
    fn a_pool_change_is_recorded_for_the_xmrig_watchdog() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        api.mock("PUT", "/1/config").create();
        let xmrig = hashrate_provider(&api);
        block_on(xmrig.update_config(&Pool::XmrigProxy(3355))).unwrap();
        assert!(matches!(answered(&xmrig), Some(Pool::XmrigProxy(3355))));
    }

    #[test]
    fn the_pool_of_xmrig_is_unknown_from_a_pool_change_until_its_console_shows_it() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        api.mock("PUT", "/1/config").create();
        let xmrig = hashrate_provider(&api);
        let HashrateProvider::Xmrig(shown, ..) = &xmrig else {
            unreachable!()
        };
        shown.lock().unwrap().pool = Some(Pool::P2pool(3333));
        block_on(xmrig.update_config(&Pool::XmrigProxy(3355))).unwrap();
        assert_eq!(xmrig.current_pool(), None);
        shown.lock().unwrap().pool = Some(Pool::XmrigProxy(3355));
        assert_eq!(xmrig.current_pool(), Some(Pool::XmrigProxy(3355)));
    }

    #[test]
    fn xmrig_in_its_dev_donation_is_on_the_pool_it_was_sent_to() {
        let shown = PubXmrigApi {
            pool: Some(Pool::Custom("donate.v2.xmrig.com".to_string(), 3333)),
            ..PubXmrigApi::new()
        };
        let img = ImgXmrig {
            sent_to: Some(Pool::P2pool(3333)),
            ..ImgXmrig::new()
        };
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(shown)),
            Arc::new(Mutex::new(img)),
            local_client(),
        );
        let pool = xmrig.current_pool();
        assert!(matches!(pool, Some(Pool::P2pool(3333))), "{pool:?}");
    }

    #[test]
    fn the_pool_of_xmrig_is_unknown_while_it_may_take_a_change_to_another_pool() {
        let dev_donation = Pool::Custom("donate.v2.xmrig.com".to_string(), 3333);
        for shown in [Pool::P2pool(3333), dev_donation] {
            let shown = PubXmrigApi {
                pool: Some(shown),
                ..PubXmrigApi::new()
            };
            let img = Arc::new(Mutex::new(ImgXmrig::new()));
            let xmrig = HashrateProvider::Xmrig(Arc::new(Mutex::new(shown)), img, local_client());
            let changes = [Pool::P2pool(3333), Pool::XvBEurope(String::new())];
            let ids =
                changes.map(|pool| xmrig.with_record(|record| record.send(pool, Instant::now())));
            // The change to P2Pool is answered once the change to the XvB pool was sent.
            xmrig.with_record(|record| record.settle(ids[0], &Ok(())));
            xmrig.with_record(|record| record.end(ids[1]));
            assert_eq!(xmrig.current_pool(), None);
        }
    }

    #[test]
    fn xmrig_in_its_dev_donation_may_go_back_to_the_pool_of_its_start_options() {
        let shown = PubXmrigApi {
            pool: Some(Pool::Custom("donate.v2.xmrig.com".to_string(), 3333)),
            ..PubXmrigApi::new()
        };
        let img = Arc::new(Mutex::new(ImgXmrig::new()));
        let xmrig = HashrateProvider::Xmrig(Arc::new(Mutex::new(shown)), img, local_client());
        ended(&xmrig, Pool::XvBEurope(String::new()), Instant::now());
        assert_eq!(xmrig.current_pool(), None);
    }

    // XMRig whose console shows the port 3333 of P2Pool, sent last to `sent_to`.
    fn on_p2pool(sent_to: Pool) -> HashrateProvider {
        let shown = PubXmrigApi {
            pool: Some(Pool::P2pool(3333)),
            ..PubXmrigApi::new()
        };
        let img = ImgXmrig {
            sent_to: Some(sent_to),
            ..ImgXmrig::new()
        };
        HashrateProvider::Xmrig(
            Arc::new(Mutex::new(shown)),
            Arc::new(Mutex::new(img)),
            local_client(),
        )
    }

    #[test]
    fn xmrig_is_on_the_port_of_p2pool_that_its_console_shows() {
        let xmrig = on_p2pool(Pool::P2pool(3333));
        assert!(xmrig.is_on(&Pool::P2pool(3333)));
        assert!(!xmrig.is_on(&Pool::P2pool(3334)));
    }

    #[test]
    fn xmrig_is_on_the_pool_it_was_sent_to_once_its_console_shows_its_address() {
        let shown = PubXmrigApi {
            pool: Some(Pool::Custom("127.0.0.1".to_string(), 3334)),
            ..PubXmrigApi::new()
        };
        let img = ImgXmrig {
            sent_to: Some(Pool::P2pool(3334)),
            ..ImgXmrig::new()
        };
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(shown)),
            Arc::new(Mutex::new(img)),
            local_client(),
        );
        let pool = xmrig.current_pool();
        assert!(matches!(pool, Some(Pool::P2pool(3334))), "{pool:?}");
    }

    #[test]
    fn the_port_of_p2pool_that_xmrig_is_on_is_unknown_until_its_console_shows_it() {
        let xmrig = on_p2pool(Pool::P2pool(3334));
        assert_eq!(xmrig.current_pool(), None);
    }

    #[test]
    fn the_pool_of_xmrig_is_unknown_while_it_may_take_a_change_to_another_port() {
        let xmrig = on_p2pool(Pool::P2pool(3333));
        ended(&xmrig, Pool::P2pool(3334), Instant::now());
        assert_eq!(xmrig.current_pool(), None);
    }

    #[test]
    fn an_xvb_slot_on_another_port_of_p2pool_reaches_xmrig() {
        use crate::helper::xvb::distri_algo::{Distributor, Target};
        let to_3334 = Pool::P2pool(3334);
        let target = Target {
            pool: to_3334.clone(),
            target_hr: 1.0,
        };
        // The slot of the fallback pool, then the slot of a target.
        for (fallback_pool, pools_with_target) in
            [(to_3334, Vec::new()), (Pool::P2pool(3333), vec![target])]
        {
            let mut api = mockito::Server::new();
            xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
            let received = xmrig_receives(&mut api, xmrig_config("127.0.0.1:3334"));
            let xmrig = hashrate_provider(&api);
            let HashrateProvider::Xmrig(shown, ..) = &xmrig else {
                unreachable!()
            };
            shown.lock().unwrap().pool = Some(Pool::P2pool(3333));
            sent_earlier(&xmrig, Pool::P2pool(3333), Instant::now());
            let slot = Distributor {
                fallback_pool,
                pools_with_target,
                hashrate_provider: xmrig,
                timeframe: Duration::from_millis(1),
                min_time: Duration::from_millis(1),
            };
            let gui_api = Arc::new(Mutex::new(crate::helper::xvb::PubXvbApi::new()));
            block_on(slot.run_decision(&gui_api)).unwrap();
            received.assert();
        }
    }

    #[test]
    fn a_refused_pool_change_is_not_recorded() {
        for miner in MINERS {
            let mut api = mockito::Server::new();
            xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
            api.mock("PUT", "/1/config").with_status(400).create();
            let miner = miner(&api);
            let _ = block_on(miner.update_config(&Pool::XmrigProxy(3355)));
            assert!(answered(&miner).is_none(), "{miner}");
            assert!(!unanswered(&miner), "{miner}");
        }
    }

    #[test]
    fn a_refused_pool_change_keeps_the_time_of_the_earlier_one() {
        for miner in MINERS {
            let mut api = mockito::Server::new();
            xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
            api.mock("PUT", "/1/config").with_status(400).create();
            let miner = miner(&api);
            let earlier = Instant::now() - Duration::from_secs(5);
            sent_earlier(&miner, Pool::XvBEurope(String::new()), earlier);
            let _ = block_on(miner.update_config(&Pool::P2pool(3333)));
            assert!(
                matches!(answered(&miner), Some(Pool::XvBEurope(_))),
                "{miner}"
            );
            assert_eq!(sent_at(&miner), earlier, "{miner}");
        }
    }

    // XMRig sent to the XvB pool, whose API holds its answer to the read of the config.
    fn xmrig_with_a_silent_api() -> (std::net::TcpListener, HashrateProvider) {
        let api = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let img = ImgXmrig {
            api_port: api.local_addr().unwrap().port(),
            sent_to: Some(Pool::XvBEurope(String::new())),
            ..ImgXmrig::new()
        };
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(img)),
            local_client(),
        );
        (api, xmrig)
    }

    fn timed_out(answer: &Result<(), WorkerError>) -> bool {
        let Err(WorkerError::Reqwest(reqwest_middleware::Error::Reqwest(err))) = answer else {
            return false;
        };
        err.is_timeout()
    }

    #[tokio::test]
    async fn a_pool_change_fails_once_the_api_took_too_long_to_give_the_config() {
        let (_api, xmrig) = xmrig_with_a_silent_api();
        let change = xmrig.change_pool(&Pool::P2pool(3333), Duration::from_millis(50));
        let late = tokio::time::timeout(Duration::from_secs(2), change).await;
        let late = late.expect("the read of the config has no time limit");
        assert!(timed_out(&late), "{late:?}");
        assert!(matches!(answered(&xmrig), Some(Pool::XvBEurope(_))));
    }

    #[tokio::test]
    async fn a_pool_change_cancelled_before_it_is_sent_keeps_the_earlier_record() {
        let (_api, xmrig) = xmrig_with_a_silent_api();
        let change = xmrig.update_config(&Pool::P2pool(3333));
        let cancelled = tokio::time::timeout(Duration::from_millis(100), change).await;
        assert!(cancelled.is_err());
        assert!(matches!(answered(&xmrig), Some(Pool::XvBEurope(_))));
        assert!(!unanswered(&xmrig));
    }

    // The API holds its answer to a pool change, of status `status`, until the sender is dropped.
    fn xmrig_holds_the_change(
        api: &mut mockito::Server,
        status: usize,
    ) -> std::sync::mpsc::Sender<()> {
        let (answer, held) = std::sync::mpsc::channel();
        let held = Mutex::new(held);
        api.mock("PUT", "/1/config")
            .with_status(status)
            .with_body_from_request(move |_| {
                let _ = held.lock().unwrap().recv();
                Vec::new()
            })
            .create();
        answer
    }

    // A server kept out of the pool that the tests share. A change cancelled once sent can reach
    // the API after its test ended, when the pool has given the server to another test.
    async fn own_api() -> mockito::Server {
        mockito::Server::new_with_opts_async(mockito::ServerOpts::default()).await
    }

    // Waits for the change of [xmrig] to `pool` to be recorded, which is when it is sent.
    async fn recorded(xmrig: &HashrateProvider, pool: &Pool) {
        let recorded = async {
            while !xmrig
                .may_be_on()
                .iter()
                .any(|(sent, _)| sent.as_ref() == Some(pool))
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let recorded = tokio::time::timeout(Duration::from_secs(2), recorded).await;
        recorded.expect("the change is not recorded while it is sent");
    }

    #[tokio::test]
    async fn a_pool_change_cancelled_once_sent_stays_recorded() {
        let mut api = own_api().await;
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        let _answer = xmrig_holds_the_change(&mut api, 200);
        let xmrig = hashrate_provider(&api);
        let sending = xmrig.clone();
        let change = tokio::spawn(async move {
            let _ = sending.update_config(&Pool::XvBEurope(String::new())).await;
        });
        recorded(&xmrig, &Pool::XvBEurope(String::new())).await;
        change.abort();
        assert!(change.await.unwrap_err().is_cancelled());
        assert!(xmrig.may_be_on_xvb());
        assert!(unanswered(&xmrig));
    }

    #[tokio::test]
    async fn a_pool_change_answered_too_late_stays_recorded() {
        let mut api = mockito::Server::new_async().await;
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        let _answer = xmrig_holds_the_change(&mut api, 200);
        let xmrig = hashrate_provider(&api);
        // The read of the config gets the same time.
        let in_time = Duration::from_secs(1);
        let late = xmrig
            .change_pool(&Pool::XvBEurope(String::new()), in_time)
            .await;
        assert!(timed_out(&late), "{late:?}");
        assert!(xmrig.may_be_on_xvb());
        assert!(unanswered(&xmrig));
    }

    #[test]
    fn a_pool_change_answered_with_a_server_error_stays_recorded() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        api.mock("PUT", "/1/config").with_status(500).create();
        let xmrig = hashrate_provider(&api);
        let answer = block_on(xmrig.update_config(&Pool::XvBEurope(String::new())));
        assert!(answer.is_err());
        assert!(xmrig.may_be_on_xvb());
    }

    // XMRig that answered its change to `answered` and has yet to answer the one to `unanswered`.
    // Tells whether its watchdog sends it to P2Pool, with XMRig-Proxy stopped.
    fn lost_with_an_unanswered_change(answered: Pool, unanswered: Pool) -> bool {
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            local_client(),
        );
        sent_earlier(&xmrig, answered, Instant::now());
        xmrig.with_record(|record| record.send(unanswered, Instant::now()));
        let sent = xmrig.may_be_on();
        Helper::lost_pool(
            sent,
            &mut None,
            None,
            None,
            false,
            false,
            PROXY_PORT,
            P2POOL_PORT,
        )
        .is_some()
    }

    #[test]
    fn xmrig_is_sent_again_from_a_stopped_xmrig_proxy_while_its_change_has_no_answer() {
        let (proxy, p2pool) = (Pool::XmrigProxy(PROXY_PORT), Pool::P2pool(P2POOL_PORT));
        assert!(lost_with_an_unanswered_change(proxy, p2pool));
    }

    #[test]
    fn xmrig_leaves_a_stopped_xmrig_proxy_that_it_was_sent_to_without_an_answer() {
        let (proxy, p2pool) = (Pool::XmrigProxy(PROXY_PORT), Pool::P2pool(P2POOL_PORT));
        assert!(lost_with_an_unanswered_change(p2pool, proxy));
    }

    #[test]
    fn xmrig_keeps_its_pool_while_no_pool_it_may_be_on_is_lost() {
        let p2pool = || Pool::P2pool(P2POOL_PORT);
        assert!(!lost_with_an_unanswered_change(p2pool(), p2pool()));
    }

    #[test]
    fn pool_changes_that_ended_with_no_answer_are_recorded_once_for_each_pool() {
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            local_client(),
        );
        let other_port = P2POOL_PORT + 1;
        for port in [P2POOL_PORT, P2POOL_PORT, other_port] {
            ended(&xmrig, Pool::P2pool(port), Instant::now());
        }
        let sent = xmrig.may_be_on();
        assert!(
            matches!(sent[..], [(None, _), (Some(Pool::P2pool(P2POOL_PORT)), _), (Some(Pool::P2pool(port)), _)] if port == other_port),
            "{sent:?}"
        );
    }

    #[test]
    fn a_refused_pool_change_keeps_the_cancelled_one_that_it_followed() {
        let again = [Pool::P2pool(3333), Pool::XvBEurope(String::new())];
        for (miner, refused) in MINERS
            .iter()
            .flat_map(|miner| again.iter().map(move |pool| (miner, pool)))
        {
            let mut api = mockito::Server::new();
            xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
            api.mock("PUT", "/1/config").with_status(400).create();
            let miner = miner(&api);
            sent_earlier(
                &miner,
                Pool::P2pool(3333),
                Instant::now() - Duration::from_secs(5),
            );
            let cancelled = Instant::now() - Duration::from_secs(1);
            ended(&miner, Pool::XvBEurope(String::new()), cancelled);
            let _ = block_on(miner.update_config(refused));
            assert_eq!(sent_at(&miner), cancelled, "{miner}");
            assert!(miner.may_be_on_xvb(), "{miner}");
            assert!(unanswered(&miner), "{miner}");
        }
    }

    #[test]
    fn two_pool_changes_sent_at_the_same_time_take_their_own_answer() {
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            local_client(),
        );
        let at = Instant::now();
        let changes = [Pool::XvBEurope(String::new()), Pool::P2pool(3333)];
        let ids = changes.map(|pool| xmrig.with_record(|record| record.send(pool, at)));
        xmrig.with_record(|record| record.settle(ids[1], &refused()));
        assert!(xmrig.may_be_on_xvb());
    }

    #[tokio::test]
    async fn a_cancelled_pool_change_is_forgotten_once_a_later_one_is_answered() {
        let mut api = own_api().await;
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        let answer = xmrig_holds_the_change(&mut api, 200);
        let xmrig = hashrate_provider(&api);
        let sending = xmrig.clone();
        let change = tokio::spawn(async move {
            let _ = sending.update_config(&Pool::XvBEurope(String::new())).await;
        });
        recorded(&xmrig, &Pool::XvBEurope(String::new())).await;
        change.abort();
        assert!(change.await.unwrap_err().is_cancelled());
        drop(answer);
        xmrig.update_config(&Pool::P2pool(3333)).await.unwrap();
        assert!(matches!(answered(&xmrig), Some(Pool::P2pool(_))));
        assert!(!unanswered(&xmrig));
    }

    #[test]
    fn an_answered_pool_change_keeps_the_doubt_of_one_whose_request_still_runs() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        api.mock("PUT", "/1/config").create();
        let xmrig = hashrate_provider(&api);
        xmrig.with_record(|record| record.send(Pool::XvBEurope(String::new()), Instant::now()));
        block_on(xmrig.update_config(&Pool::P2pool(3333))).unwrap();
        assert!(xmrig.may_be_on_xvb());
    }

    #[test]
    fn an_answered_pool_change_ends_the_doubt_that_an_earlier_one_left() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        api.mock("PUT", "/1/config").create();
        let xmrig = hashrate_provider(&api);
        let cancelled = Instant::now() - Duration::from_secs(1);
        ended(&xmrig, Pool::XvBEurope(String::new()), cancelled);
        block_on(xmrig.update_config(&Pool::P2pool(3333))).unwrap();
        assert!(!unanswered(&xmrig));
        assert!(!xmrig.may_be_on_xvb());
    }

    #[tokio::test]
    async fn a_refused_pool_change_keeps_the_record_of_a_change_that_followed_it() {
        for miner in MINERS {
            let mut api = mockito::Server::new_async().await;
            xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
            let answer = xmrig_holds_the_change(&mut api, 400);
            let miner = miner(&api);
            sent_earlier(&miner, Pool::XvBEurope(String::new()), Instant::now());
            let sending = miner.clone();
            let refused = tokio::spawn(async move {
                let change = sending.update_config(&Pool::P2pool(3333)).await;
                change.is_err()
            });
            recorded(&miner, &Pool::P2pool(3333)).await;
            // Another task sends the miner to the same pool.
            let followed = Instant::now();
            miner.with_record(|record| record.send(Pool::P2pool(3333), followed));
            drop(answer);
            assert!(refused.await.unwrap());
            assert!(unanswered(&miner), "{miner}");
            assert_eq!(sent_at(&miner), followed, "{miner}");
        }
    }

    // The answers to two changes of XMRig, sent to the XvB pool (0) then to XMRig-Proxy (1) while
    // it has yet to answer the first, in the order they come. Returns XMRig, which was on P2Pool
    // since `earlier`.
    fn answered_together(
        earlier: Instant,
        answers: [(usize, Result<(), WorkerError>); 2],
    ) -> HashrateProvider {
        let img = Arc::new(Mutex::new(ImgXmrig::new()));
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            img,
            local_client(),
        );
        sent_earlier(&xmrig, Pool::P2pool(3333), earlier);
        let changes = [Pool::XvBEurope(String::new()), Pool::XmrigProxy(3355)];
        let sent = [1, 2].map(|ms| earlier + Duration::from_millis(ms));
        let sent = changes.iter().zip(sent);
        let ids: Vec<_> = sent
            .map(|(pool, at)| xmrig.with_record(|record| record.send(pool.clone(), at)))
            .collect();
        for (change, answer) in &answers {
            xmrig.with_record(|record| record.settle(ids[*change], answer));
        }
        xmrig
    }

    fn refused() -> Result<(), WorkerError> {
        Err(WorkerError::MissingField(String::new()))
    }

    #[test]
    fn two_refused_pool_changes_sent_together_keep_the_earlier_record() {
        let earlier = Instant::now() - Duration::from_secs(5);
        let xmrig = answered_together(earlier, [(0, refused()), (1, refused())]);
        assert!(matches!(answered(&xmrig), Some(Pool::P2pool(_))));
        assert_eq!(sent_at(&xmrig), earlier);
        assert!(!unanswered(&xmrig));
    }

    #[test]
    fn a_refused_pool_change_gives_back_the_pool_of_the_change_answered_meanwhile() {
        let earlier = Instant::now() - Duration::from_secs(5);
        let xmrig = answered_together(earlier, [(0, Ok(())), (1, refused())]);
        assert!(matches!(answered(&xmrig), Some(Pool::XvBEurope(_))));
        assert!(!unanswered(&xmrig));
    }

    #[test]
    fn a_pool_change_answered_after_the_refusal_of_the_next_one_is_recorded() {
        let earlier = Instant::now() - Duration::from_secs(5);
        let xmrig = answered_together(earlier, [(1, refused()), (0, Ok(()))]);
        assert!(matches!(answered(&xmrig), Some(Pool::XvBEurope(_))));
        assert!(sent_at(&xmrig) > earlier + Duration::from_secs(1));
        assert!(!unanswered(&xmrig));
    }

    #[test]
    fn two_pool_changes_answered_together_both_stay_possible() {
        let earlier = Instant::now() - Duration::from_secs(5);
        for (first, last) in [(0, 1), (1, 0)] {
            let xmrig = answered_together(earlier, [(first, Ok(())), (last, Ok(()))]);
            let sent = xmrig.may_be_on();
            assert_eq!(sent.len(), 2, "{sent:?}");
            assert!(xmrig.may_be_on_xvb());
            let to_xvb = matches!(answered(&xmrig), Some(Pool::XvBEurope(_)));
            assert_eq!(to_xvb, last == 0);
        }
    }

    #[test]
    fn a_pool_change_sends_no_token_when_xmrig_has_none() {
        let mut api = mockito::Server::new();
        let asked = api
            .mock("GET", "/1/config")
            .match_header("authorization", mockito::Matcher::Missing)
            .create();
        let img = ImgXmrig {
            api_port: api.socket_address().port(),
            ..ImgXmrig::new()
        };
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(img)),
            local_client(),
        );
        let _ = block_on(xmrig.update_config(&Pool::XmrigProxy(3355)));
        asked.assert();
    }

    #[test]
    fn a_refused_pool_change_reports_the_status() {
        let mut api = mockito::Server::new();
        // The XMRig answer when its HTTP API is restricted.
        api.mock("GET", "/1/config")
            .with_status(403)
            .with_body(r#"{"status":403,"error":"Forbidden"}"#)
            .create();
        let refused =
            block_on(hashrate_provider(&api).update_config(&Pool::XmrigProxy(3355))).unwrap_err();
        assert!(refused.to_string().contains("403 Forbidden"), "{refused}");
    }

    #[test]
    fn a_pool_change_that_xmrig_cannot_load_reports_the_status() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        // The XMRig answer to a config it cannot load.
        api.mock("PUT", "/1/config").with_status(400).create();
        let refused =
            block_on(hashrate_provider(&api).update_config(&Pool::XmrigProxy(3355))).unwrap_err();
        assert!(refused.to_string().contains("400 Bad Request"), "{refused}");
    }

    // When the pool change was recorded for the XMRig watchdog.
    fn sent_at(miner: &HashrateProvider) -> Instant {
        let sent = miner.may_be_on().into_iter();
        sent.map(|(_, at)| at).max().unwrap()
    }

    #[test]
    fn a_pool_change_restarts_the_time_its_pool_gets_to_answer() {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3333"));
        api.mock("PUT", "/1/config").create();
        let xmrig = hashrate_provider(&api);
        let before = Instant::now();
        block_on(xmrig.update_config(&Pool::XvBEurope(String::new()))).unwrap();
        assert!(sent_at(&xmrig) >= before);
    }

    // One watchdog pass of the XMRig of `xmrig_img`, which answers `summary` and printed `output`,
    // beside a P2Pool on port 3333 in the `p2pool` state with `signal` raised. Returns whether
    // XMRig is sent to that P2Pool.
    fn moved_to_p2pool(
        xmrig_img: ImgXmrig,
        p2pool: ProcessState,
        signal: ProcessSignal,
        summary: PrivXmrigApi,
        output: &'static str,
    ) -> bool {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &xmrig_config("127.0.0.1:3334"));
        let process = xmrig();
        let stopped = Arc::clone(&process);
        let summary = serde_json::to_vec(&summary).unwrap();
        api.mock("GET", "/1/summary")
            .with_body_from_request(move |_| {
                stopped.lock().unwrap().signal = ProcessSignal::Stop;
                summary.clone()
            })
            .create();
        let moved = xmrig_receives(&mut api, xmrig_config("127.0.0.1:3333"));
        let xmrig_img = ImgXmrig {
            api_port: api.socket_address().port(),
            token: TOKEN.to_string(),
            ..xmrig_img
        };
        let p2pool_process = not_alive(ProcessName::P2pool);
        p2pool_process.lock().unwrap().state = p2pool;
        p2pool_process.lock().unwrap().signal = signal;
        let (child, stdin, _) = stand_in(until_ctrl_c());
        let output = Box::new(std::io::Cursor::new(output));
        watch_with((child, stdin, output), &process, xmrig_img, p2pool_process);
        moved.matched()
    }

    // XMRig started from its Advanced tab on a local port that P2Pool does not listen on.
    fn advanced_on_port_3334() -> ImgXmrig {
        let advanced = crate::disk::state::Xmrig {
            simple: false,
            port: "3334".to_string(),
            ..Default::default()
        };
        let img = Mutex::new(ImgXmrig::new());
        Helper::mutate_img_xmrig(&img, &advanced, 3333);
        img.into_inner().unwrap()
    }

    #[test]
    fn an_advanced_xmrig_on_a_local_port_without_p2pool_is_moved_to_p2pool() {
        let never_connected = xmrig_summary(60, "");
        let img = advanced_on_port_3334();
        let moved = moved_to_p2pool(
            img,
            ProcessState::Alive,
            ProcessSignal::None,
            never_connected,
            "",
        );
        assert!(moved);
    }

    #[test]
    fn xmrig_is_not_moved_to_a_p2pool_that_is_starting_stopping_or_restarting() {
        let signals = [
            ProcessSignal::None,
            ProcessSignal::Stop,
            ProcessSignal::Restart,
        ];
        let passes = signals.clone().map(|signal| {
            thread::spawn(move || {
                let never_connected = xmrig_summary(60, "");
                let img = advanced_on_port_3334();
                moved_to_p2pool(img, ProcessState::Middle, signal, never_connected, "")
            })
        });
        for (pass, signal) in passes.into_iter().zip(signals) {
            assert!(!pass.join().unwrap(), "{signal:?}");
        }
    }

    #[test]
    fn xmrig_sent_to_an_xmrig_proxy_that_stopped_is_moved_to_p2pool() {
        let img = ImgXmrig {
            sent_to: Some(Pool::XmrigProxy(PROXY_PORT)),
            ..ImgXmrig::new()
        };
        let moved = moved_to_p2pool(
            img,
            ProcessState::Alive,
            ProcessSignal::None,
            xmrig_summary(60, ""),
            "",
        );
        assert!(moved);
    }

    #[test]
    fn xmrig_sent_to_an_xvb_pool_that_never_answers_is_moved_to_p2pool() {
        let img = ImgXmrig {
            sent_to: Some(Pool::XvBEurope(String::new())),
            sent_at: Instant::now() - Duration::from_secs(10),
            ..ImgXmrig::new()
        };
        // XMRig still shows the P2Pool it left.
        let on_p2pool = xmrig_summary(60, "127.0.0.1:3333");
        let output = "net      new job from 127.0.0.1:3333 diff 402K algo rx/0 height 2241142\n";
        assert!(moved_to_p2pool(
            img,
            ProcessState::Alive,
            ProcessSignal::None,
            on_p2pool,
            output
        ));
    }

    const POOL: &str = "127.0.0.1:3333";

    fn mining_with(threads: u16) -> Value {
        let mut config = xmrig_config(POOL);
        config["cpu"]["*"]["threads"] = threads.into();
        config
    }

    fn api() -> mockito::ServerGuard {
        let mut api = mockito::Server::new();
        xmrig_answers(&mut api, &mining_with(8));
        api
    }

    fn unasked_api() -> (mockito::ServerGuard, mockito::Mock) {
        let mut api = mockito::Server::new();
        let asked = api.mock("GET", "/1/config").expect(0).create();
        (api, asked)
    }

    struct ThreadsWatch {
        process: Arc<Mutex<Process>>,
        gui_api: Arc<Mutex<PubXmrigApi>>,
        xmrig_img: Arc<Mutex<ImgXmrig>>,
        client: Client,
        port: u16,
    }

    impl ThreadsWatch {
        fn new(api: &mockito::ServerGuard, change: Option<u16>) -> Self {
            let process = xmrig();
            process.lock().unwrap().threads = change;
            let xmrig_img = ImgXmrig {
                threads: "8".to_string(),
                ..ImgXmrig::new()
            };
            Self {
                process,
                gui_api: Arc::new(Mutex::new(PubXmrigApi::new())),
                xmrig_img: Arc::new(Mutex::new(xmrig_img)),
                client: local_client(),
                port: api.socket_address().port(),
            }
        }

        // The watchdog step that follows the summary request.
        fn pass_with(&self, summary: anyhow::Result<()>) {
            block_on(Helper::follow_threads_slider(
                summary,
                &self.process,
                &self.client,
                &url_api_xrig("127.0.0.1", self.port, XMRIG_API_CONFIG_ENDPOINT),
                TOKEN,
                &self.xmrig_img,
                &self.gui_api,
            ));
        }

        fn pass(&self) {
            self.pass_with(Ok(()));
        }

        fn change(&self) -> Option<u16> {
            self.process.lock().unwrap().threads
        }

        fn status_tab_threads(&self) -> String {
            self.xmrig_img.lock().unwrap().threads.clone()
        }

        fn console(&self) -> String {
            self.gui_api.lock().unwrap().output.clone()
        }
    }

    // Runs one watchdog pass. The summary request marks XMRig as mining and stops the loop.
    fn watch_one_pass(api: &mut mockito::ServerGuard, process: &Arc<Mutex<Process>>) {
        let summary = xmrig_summary(60, POOL);
        let stopped = Arc::clone(process);
        api.mock("GET", "/1/summary")
            .match_header("authorization", format!("Bearer {TOKEN}").as_str())
            .with_body_from_request(move |_| {
                let mut xmrig = stopped.lock().unwrap();
                xmrig.state = ProcessState::Alive;
                xmrig.signal = ProcessSignal::Stop;
                serde_json::to_vec(&summary).unwrap()
            })
            .create();
        let xmrig_img = ImgXmrig {
            api_port: api.socket_address().port(),
            token: TOKEN.to_string(),
            ..ImgXmrig::new()
        };
        watch_with(
            stand_in(until_ctrl_c()),
            process,
            xmrig_img,
            not_alive(ProcessName::P2pool),
        );
    }

    #[test]
    fn the_running_xmrig_gets_the_threads_change_and_keeps_its_pool() {
        let mut api = api();
        let taken = xmrig_receives(&mut api, mining_with(4));
        let process = xmrig();
        let mut slider = ThreadsGiven::default();
        slider.follow(8, &process);
        slider.follow(4, &process);
        watch_one_pass(&mut api, &process);
        taken.assert();
    }

    #[test]
    fn a_threads_change_waits_until_the_xmrig_api_answers() {
        // The summary fails, as it does while XMRig starts.
        let (api, asked) = unasked_api();
        let watchdog = ThreadsWatch::new(&api, Some(4));
        watchdog.process.lock().unwrap().state = ProcessState::NotMining;
        watchdog.pass_with(Err(anyhow::anyhow!("no answer")));
        asked.assert();
        let console = watchdog.console();
        assert!(!console.contains("Failure"), "{console}");
        assert_eq!(watchdog.change(), Some(4));
    }

    #[test]
    fn a_threads_change_waits_until_xmrig_mines() {
        let (api, asked) = unasked_api();
        let watchdog = ThreadsWatch::new(&api, Some(4));
        watchdog.process.lock().unwrap().state = ProcessState::NotMining;
        watchdog.pass();
        asked.assert();
        assert_eq!(watchdog.change(), Some(4));
    }

    #[test]
    fn a_threads_change_that_fails_while_xmrig_mines_is_reported() {
        // The summary fails, as it does when XMRig has no HTTP API.
        let (api, asked) = unasked_api();
        let watchdog = ThreadsWatch::new(&api, Some(4));
        watchdog.pass_with(Err(anyhow::anyhow!("no answer")));
        asked.assert();
        let console = watchdog.console();
        assert!(
            console.contains("Failure to set the threads of XMRig with its HTTP API."),
            "{console}"
        );
        assert_eq!(watchdog.change(), None);
    }

    #[test]
    fn a_threads_change_during_a_restart_is_kept_for_the_new_start() {
        let (api, asked) = unasked_api();
        let watchdog = ThreadsWatch::new(&api, Some(4));
        Process::raise(&watchdog.process, ProcessSignal::Restart);
        watchdog.pass();
        asked.assert();
        assert_eq!(watchdog.change(), Some(4));
    }

    #[test]
    fn a_restart_uses_the_threads_changed_while_it_waited() {
        let process = xmrig();
        process.lock().unwrap().threads = Some(4);
        let state = crate::disk::state::Xmrig {
            current_threads: 8,
            ..Default::default()
        };
        let restarted = Helper::restart_state(state, &process);
        assert_eq!(restarted.current_threads, 4);
        assert_eq!(process.lock().unwrap().threads, None);
    }

    #[test]
    fn an_unchanged_threads_slider_sends_nothing_to_xmrig() {
        let (api, asked) = unasked_api();
        ThreadsWatch::new(&api, None).pass();
        asked.assert();
    }

    #[test]
    fn the_status_tab_shows_the_threads_applied_by_xmrig() {
        let mut api = api();
        let taken = xmrig_receives(&mut api, mining_with(4));
        let watchdog = ThreadsWatch::new(&api, Some(4));
        watchdog.pass();
        taken.assert();
        assert_eq!(watchdog.status_tab_threads(), "4");
    }

    #[test]
    fn a_failed_threads_change_is_reported_once_and_keeps_the_status_tab_count() {
        let mut api = mockito::Server::new();
        // The XMRig answer when its custom start options have no --threads.
        let mut config = mining_with(8);
        config["cpu"].as_object_mut().unwrap().remove("*");
        let asked = xmrig_answers(&mut api, &config);
        let watchdog = ThreadsWatch::new(&api, Some(4));
        watchdog.pass();
        watchdog.pass();
        asked.assert();
        let console = watchdog.console();
        assert!(
            console.contains(
                "Failure to set the threads of XMRig with its HTTP API.\nError: Path /cpu/*/threads does not exist in worker config"
            ),
            "{console}"
        );
        assert_eq!(watchdog.status_tab_threads(), "8");
    }

    #[test]
    fn a_threads_change_refused_for_a_missing_token_reports_the_status() {
        let mut api = mockito::Server::new();
        // The XMRig answer to a request that lacks the required token.
        api.mock("GET", "/1/summary")
            .with_status(401)
            .with_body(r#"{"status":401,"error":"Unauthorized"}"#)
            .create();
        let summary = format!("{}/1/summary", api.url());
        let refused = block_on(PrivXmrigApi::request_xmrig_api(
            &local_client(),
            &summary,
            "",
        ));
        let watchdog = ThreadsWatch::new(&api, Some(4));
        watchdog.pass_with(refused.map(drop));
        let console = watchdog.console();
        assert!(console.contains("401 Unauthorized"), "{console}");
    }

    #[test]
    fn a_threads_change_that_cannot_connect_reports_the_cause() {
        let (api, asked) = unasked_api();
        let watchdog = ThreadsWatch::new(&api, Some(4));
        let unreached = anyhow::anyhow!("Connection refused").context("error sending request");
        watchdog.pass_with(Err(unreached));
        asked.assert();
        let console = watchdog.console();
        assert!(
            console.contains("error sending request: Connection refused"),
            "{console}"
        );
    }

    #[test]
    fn xmrig_output_keeps_a_stop_in_progress() {
        let process = xmrig();
        process.lock().unwrap().state = ProcessState::Middle;
        *process.lock().unwrap().output_parse.lock().unwrap() =
            "[2022-02-12 12:49:30.311]  net      new job from 192.168.2.1:3333 diff 402K algo rx/0 height 2241142 (11 tx)\n".to_string();
        PubXmrigApi::update_from_output(
            &mut PubXmrigApi::new(),
            Duration::ZERO,
            &mut process.lock().unwrap(),
            &not_alive(ProcessName::P2pool).lock().unwrap(),
            &not_alive(ProcessName::XmrigProxy).lock().unwrap(),
            &Arc::new(Mutex::new(ImgProxy::new())),
            &Arc::new(Mutex::new(ImgP2pool::new())),
            &XmrigProxy::default(),
            &P2pool::default(),
        );
        assert_eq!(process.lock().unwrap().state, ProcessState::Middle);
    }

    #[test]
    fn xmrig_shows_the_last_pool_of_a_second() {
        let process = xmrig();
        *process.lock().unwrap().output_parse.lock().unwrap() =
            "net      new job from eu.xmrvsbeast.com:4247 diff 402K algo rx/0 height 2241142\n\
             net      use pool 127.0.0.1:3333  127.0.0.1\n\
             net      new job from 127.0.0.1:3333 diff 402K algo rx/0 height 2241142\n"
                .to_string();
        let mut shown = PubXmrigApi::new();
        PubXmrigApi::update_from_output(
            &mut shown,
            Duration::ZERO,
            &mut process.lock().unwrap(),
            &not_alive(ProcessName::P2pool).lock().unwrap(),
            &not_alive(ProcessName::XmrigProxy).lock().unwrap(),
            &Arc::new(Mutex::new(ImgProxy::new())),
            &Arc::new(Mutex::new(ImgP2pool::new())),
            &XmrigProxy::default(),
            &P2pool::default(),
        );
        assert!(
            matches!(shown.pool, Some(Pool::P2pool(_))),
            "{:?}",
            shown.pool
        );
    }

    #[test]
    fn xmrig_shows_no_pool_once_it_lost_the_pool_of_its_last_job() {
        let process = xmrig();
        *process.lock().unwrap().output_parse.lock().unwrap() =
            "net      new job from eu.xmrvsbeast.com:4247 diff 402K algo rx/0 height 2241142\n\
             net      no active pools, stop mining\n"
                .to_string();
        let mut shown = PubXmrigApi::new();
        PubXmrigApi::update_from_output(
            &mut shown,
            Duration::ZERO,
            &mut process.lock().unwrap(),
            &not_alive(ProcessName::P2pool).lock().unwrap(),
            &not_alive(ProcessName::XmrigProxy).lock().unwrap(),
            &Arc::new(Mutex::new(ImgProxy::new())),
            &Arc::new(Mutex::new(ImgP2pool::new())),
            &XmrigProxy::default(),
            &P2pool::default(),
        );
        assert_eq!(shown.pool, None);
        assert_eq!(process.lock().unwrap().state, ProcessState::NotMining);
    }

    // Read from the console of XMRig 6.26.0, with the pool of these tests.
    const XVB_CONNECTION: &str =
        "[2026-12-07 22:06:23.238]  net      use pool eu.xmrvsbeast.com:4247  192.0.2.1\n";

    fn xvb(state: ProcessState) -> Arc<Mutex<Process>> {
        let xvb = not_alive(ProcessName::Xvb);
        xvb.lock().unwrap().state = state;
        xvb
    }

    // The console reader of XMRig over `lines`, while XMRig-Proxy is in the state `proxy`.
    fn read_console(
        lines: &str,
        xvb: &Arc<Mutex<Process>>,
        proxy: ProcessState,
        xvb_api: &Arc<Mutex<PubXvbApi>>,
    ) {
        let xmrig_proxy = not_alive(ProcessName::XmrigProxy);
        xmrig_proxy.lock().unwrap().state = proxy;
        Helper::read_pty_xmrig(
            Arc::new(Mutex::new(String::new())),
            Arc::new(Mutex::new(String::new())),
            Box::new(std::io::Cursor::new(lines.to_string())),
            Arc::clone(xvb),
            xmrig_proxy,
            not_alive(ProcessName::P2pool),
            xvb_api,
            &P2pool::default(),
            &Arc::new(Mutex::new(ImgP2pool::new())),
            &Arc::new(Mutex::new(ImgProxy::new())),
            &XmrigProxy::default(),
        );
    }

    #[test]
    fn xvb_forgets_the_pool_that_xmrig_left_for_one_that_refuses_it() {
        let (xvb, xvb_api) = (
            xvb(ProcessState::Alive),
            Arc::new(Mutex::new(PubXvbApi::new())),
        );
        read_console(XVB_CONNECTION, &xvb, ProcessState::Dead, &xvb_api);
        let shown = xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
        let refused = format!(
            "[2026-12-07 22:06:35.240]  net      127.0.0.1:{P2POOL_PORT} 127.0.0.1 connect error: \"connection refused\"\n"
        );
        read_console(&refused, &xvb, ProcessState::Dead, &xvb_api);
        assert_eq!(xvb_api.lock().unwrap().current_pool, None);
    }

    #[test]
    fn xvb_follows_the_console_of_xmrig_until_xmrig_proxy_provides_its_hashrate() {
        let xvb = xvb(ProcessState::Alive);
        // XMRig-Proxy has yet to receive its first job.
        let xvb_api = Arc::new(Mutex::new(PubXvbApi::new()));
        read_console(XVB_CONNECTION, &xvb, ProcessState::NotMining, &xvb_api);
        let shown = xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
        // XMRig-Proxy lost its pool.
        let xvb_api = Arc::new(Mutex::new(PubXvbApi {
            proxy_provides: true,
            ..PubXvbApi::new()
        }));
        read_console(XVB_CONNECTION, &xvb, ProcessState::NotMining, &xvb_api);
        assert_eq!(xvb_api.lock().unwrap().current_pool, None);
    }

    #[test]
    fn xvb_leaves_the_console_of_xmrig_until_it_changes_its_provider_from_a_stopped_xmrig_proxy() {
        let xvb_api = Arc::new(Mutex::new(PubXvbApi {
            proxy_provides: true,
            ..PubXvbApi::new()
        }));
        let xvb = xvb(ProcessState::Alive);
        read_console(XVB_CONNECTION, &xvb, ProcessState::Dead, &xvb_api);
        assert_eq!(xvb_api.lock().unwrap().current_pool, None);
    }

    #[test]
    fn xvb_sees_the_pool_that_xmrig_reaches_while_xvb_checks_its_pool() {
        let xvb_api = Arc::new(Mutex::new(PubXvbApi::new()));
        let checking = xvb(ProcessState::Waiting);
        read_console(XVB_CONNECTION, &checking, ProcessState::Dead, &xvb_api);
        let shown = xvb_api.lock().unwrap().current_pool.clone();
        assert!(matches!(shown, Some(Pool::XvBEurope(_))), "{shown:?}");
    }

    #[test]
    fn xmrig_lines_before_its_banner_are_shown() {
        let output_pub = Arc::new(Mutex::new(String::new()));
        Helper::read_pty_xmrig(
            Arc::new(Mutex::new(String::new())),
            Arc::clone(&output_pub),
            Box::new(std::io::Cursor::new(
                "Error: C:\\XMRig\\xmrig.exe: not found\r\n * ABOUT XMRig/6.22\r\n",
            )),
            not_alive(ProcessName::Xvb),
            not_alive(ProcessName::XmrigProxy),
            not_alive(ProcessName::P2pool),
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &P2pool::default(),
            &Arc::new(Mutex::new(ImgP2pool::new())),
            &Arc::new(Mutex::new(ImgProxy::new())),
            &XmrigProxy::default(),
        );
        assert_eq!(
            *output_pub.lock().unwrap(),
            "Error: C:\\XMRig\\xmrig.exe: not found\n * ABOUT XMRig/6.22\n"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn xmrig_ended_by_the_ctrl_c_of_a_stop_stopped_successfully() {
        // STATUS_CONTROL_C_EXIT
        let (child, stdin, _) = exited("exit -1073741510");
        let mut xmrig_run = XmrigChild { child, stdin };
        assert!(crate::helper::Kill::wait(&mut xmrig_run).unwrap().success());
    }

    // A FIFO, as the macOS start makes for the input of XMRig.
    #[cfg(unix)]
    fn fifo(dir: &tempfile::TempDir) -> PathBuf {
        let fifo = dir.path().join("xmrig_input");
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        fifo
    }

    // Opens the input of XMRig while `prompt` runs, as the macOS start does.
    #[cfg(unix)]
    fn open_input(
        dir: &tempfile::TempDir,
        mut prompt: Command,
        stopped: bool,
    ) -> (std::io::Result<Option<std::fs::File>>, Child) {
        let (input, log) = (dir.path().join("xmrig_input"), dir.path().join("log"));
        prompt.stderr(std::fs::File::create(&log).unwrap());
        let mut prompt = prompt.spawn().unwrap();
        within(move || {
            let opened = Helper::open_input(&input, &log, &mut prompt, "osascript", || stopped);
            (opened, prompt)
        })
    }

    #[cfg(unix)]
    #[test]
    fn xmrig_input_opens_once_xmrig_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut cat = Command::new("cat");
        cat.arg(fifo(&dir)).stdout(Stdio::null());
        let (opened, mut xmrig_run) = open_input(&dir, cat, false);
        assert!(opened.unwrap().is_some());
        xmrig_run.wait().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn xmrig_input_never_blocks_the_watchdog() {
        let dir = tempfile::tempdir().unwrap();
        // Opens the input for reading, then sleeps.
        let mut reader = Command::new("sh");
        reader
            .args(["-c", "exec 0<\"$0\"; exec sleep 30"])
            .arg(fifo(&dir));
        let (opened, mut reader) = open_input(&dir, reader, false);
        let mut input = opened.unwrap().unwrap();
        let full = within(move || input.write_all(&[0; 1 << 20]));
        assert_eq!(full.unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        reader.kill().unwrap();
        reader.wait().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn xmrig_input_shows_why_the_admin_prompt_failed() {
        let dir = tempfile::tempdir().unwrap();
        fifo(&dir);
        let mut prompt = Command::new("sh");
        prompt.args([
            "-c",
            "echo 'execution error: User canceled. (-128)' >&2; exit 1",
        ]);
        let error = open_input(&dir, prompt, false).0.unwrap_err().to_string();
        assert!(error.starts_with("osascript exited"), "{error}");
        assert!(error.ends_with("User canceled. (-128)"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn xmrig_input_waits_no_more_once_stopped() {
        let dir = tempfile::tempdir().unwrap();
        fifo(&dir);
        let mut sleep = Command::new("sleep");
        sleep.arg("30");
        let (opened, _) = open_input(&dir, sleep, true);
        assert!(opened.unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn each_start_names_its_own_input() {
        assert_ne!(Helper::input_name(), Helper::input_name());
    }

    #[cfg(unix)]
    #[test]
    fn a_cancelled_start_never_runs_xmrig() {
        let dir = tempfile::tempdir().unwrap();
        let ran = dir.path().join("ran");
        let xmrig_args = ["-c".to_string(), format!("touch '{}'", ran.display())];
        // Removed by the cancel.
        let input = dir.path().join("xmrig_input");
        let script = Helper::xmrig_script(Path::new("/bin/sh"), &xmrig_args, &input);
        let root_shell = Command::new("sh").arg("-c").arg(script).status().unwrap();
        assert!(!root_shell.success());
        assert!(!ran.exists());
        assert!(!input.exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_macos_root_shell_gives_xmrig_its_arguments_whole() {
        let dir = tempfile::tempdir().unwrap();
        // A shell, which writes the arguments after its script one per line.
        let xmrig = dir.path().join(r#"Jo's "xmrig" [x] $HOME"#);
        std::os::unix::fs::symlink("/bin/sh", &xmrig).unwrap();
        let written = dir.path().join("arguments");
        let args = [
            "--rig-id=Jo's rig",
            "a b",
            r#"x"y\z"#,
            "$HOME `id`",
            "--cuda-devices=0,1",
        ];
        let script = format!("printf '%s\\n' \"$@\" > '{}'", written.display());
        let mut xmrig_args = vec!["-c".to_string(), script, "xmrig".to_string()];
        xmrig_args.extend(args.map(String::from));
        let input = fifo(&dir);
        let mut root_shell = Command::new("sh")
            .arg("-c")
            .arg(Helper::xmrig_script(&xmrig, &xmrig_args, &input))
            .spawn()
            .unwrap();
        // Kept open until the root shell read "go", which a closed input would lose.
        let mut gupax_input = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&input)
            .unwrap();
        gupax_input.write_all(b"go\n").unwrap();
        assert!(root_shell.wait().unwrap().success());
        assert_eq!(
            std::fs::read_to_string(written).unwrap(),
            args.map(|arg| format!("{arg}\n")).concat()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_macos_admin_prompt_keeps_its_command_whole() {
        assert_eq!(
            Helper::admin_prompt(r#"'a "b"' \c"#),
            r#"do shell script "'a \"b\"' \\c" with administrator privileges"#
        );
    }

    // PowerShell starts the test binary again, which then runs as the elevated helper.
    #[cfg(target_os = "windows")]
    fn run_as_the_helper_when_started_with(variable: &str) {
        use clap::Parser;
        if std::env::var_os(variable).is_some() {
            crate::run_elevated_helper(elevated_helper::cli::Args::parse_from(
                std::env::args_os().skip_while(|arg| arg != "--").skip(1),
            ));
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn xmrig_starts_through_powershell_and_the_helper() {
        use super::super::elevated::{start, unelevated};
        const HELPER: &str = "GUPAX_TEST_HELPER";
        const TEST: &str =
            "helper::xrig::xmrig::tests::xmrig_starts_through_powershell_and_the_helper";
        run_as_the_helper_when_started_with(HELPER);
        let test = std::env::current_exe().unwrap();
        // A hard link needs the volume of the test binary.
        let dir = tempfile::Builder::new()
            .prefix("Jo O'Neil [x] ")
            .tempdir_in(test.parent().unwrap())
            .unwrap();
        let helper = dir.path().join("Gupax.exe");
        std::fs::hard_link(&test, &helper).unwrap();
        // Echoes the arguments as XMRig receives them.
        let xmrig_exe = dir.path().join("xmrig.exe");
        std::fs::copy(r"C:\windows\system32\cmd.exe", &xmrig_exe).unwrap();
        let args = [
            "/C",
            "echo",
            "--rig-id=Jo's rig",
            "--cuda-devices=0,1",
            "&",
            "exit",
            "3",
        ];
        let (powershell_run, stdin, output, status) = within(move || {
            let (mut powershell_run, stdin, mut stdout) = start(
                &xmrig_exe,
                &args.map(String::from),
                |_, command_line| {
                    let mut cmd = unelevated(&helper, &format!("--exact {TEST} -- {command_line}"));
                    cmd.env(HELPER, "1");
                    cmd
                },
                || false,
                false,
            )
            .unwrap()
            .unwrap();
            // The helper exits once its output was read, so the watchdog then sees
            // PowerShell exited on its first pass.
            let mut output = Vec::new();
            let _ = stdout.read_to_end(&mut output);
            let status = powershell_run.wait().unwrap();
            (powershell_run, stdin, output, status)
        });
        let console = watch(
            (
                powershell_run,
                Box::new(stdin),
                Box::new(std::io::Cursor::new(output)),
            ),
            &xmrig(),
        );
        assert!(
            console.contains(r#""--rig-id=Jo's rig" --cuda-devices=0,1"#),
            "{console}"
        );
        assert!(console.contains("Exit status: [Failed]"), "{console}");
        assert_eq!(status.code(), Some(3));
    }

    // Whether pkexec, played by `script`, started XMRig, and the output of XMRig then.
    #[cfg(target_os = "linux")]
    fn prompt_answered(script: &'static str, stopped: bool) -> std::io::Result<Option<String>> {
        within(move || {
            let (mut pkexec, _stdin, stdout) =
                crate::helper::spawn_piped(shell_command(script, script)).unwrap();
            let stdout = Helper::prompt_answered(&mut pkexec, stdout, || stopped)?;
            Ok(stdout.map(|stdout| std::io::read_to_string(stdout).unwrap()))
        })
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stop_cancels_the_admin_prompt_of_xmrig() {
        // Prints nothing, as pkexec while its prompt waits for an answer.
        assert_eq!(prompt_answered("exec sleep 30", true).unwrap(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn xmrig_output_starts_with_its_banner_once_the_prompt_is_answered() {
        let output = prompt_answered("echo ABOUT; echo next", false).unwrap();
        assert_eq!(output.unwrap(), "ABOUT\nnext\n");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_xmrig_that_left_pkexec_without_a_line_fails_its_start() {
        // As XMRig with --background: its fork keeps the output open and writes nothing.
        let error = prompt_answered("sleep 2 & exit 0", false).unwrap_err();
        assert!(error.to_string().starts_with("pkexec exited"), "{error}");
    }

    const PROXY_PORT: u16 = 3355;
    const P2POOL_PORT: u16 = 3333;

    // The summary of an XMRig up for `uptime` seconds, connected to `pool` or to none yet.
    fn xmrig_summary(uptime: u64, pool: &str) -> PrivXmrigApi {
        PrivXmrigApi {
            worker_id: "gupax".to_string(),
            uptime,
            resources: Resources {
                load_average: [Some(1.0); 3],
            },
            connection: Connection {
                pool: pool.to_string(),
                diff: 1,
                accepted: 0,
                rejected: 0,
            },
            hashrate: Hashrate {
                total: [Some(1.0); 3],
            },
        }
    }

    // Whether XMRig started on `url` is moved to P2Pool on port 3334, given its summary.
    fn start_pool_lost(url: &str, summary: PrivXmrigApi) -> bool {
        let api = Arc::new(Mutex::new(PubXmrigApi::new()));
        PubXmrigApi::update_from_priv(&api, summary);
        let overdue = api.lock().unwrap().connection_overdue;
        let start_pool = Helper::own_p2pool(url, PROXY_PORT);
        let pool = Helper::given_pool(None, start_pool.as_ref(), overdue);
        Helper::lost_local_pool(&mut None, None, pool, false, PROXY_PORT, 3334).is_some()
    }

    #[test]
    fn xmrig_that_never_connected_to_its_local_pool_is_moved_to_p2pool() {
        assert!(start_pool_lost("127.0.0.1:3333", xmrig_summary(60, "")));
    }

    #[test]
    fn xmrig_connected_to_another_local_pool_keeps_it() {
        let connected = xmrig_summary(60, "127.0.0.1:4444");
        assert!(!start_pool_lost("127.0.0.1:4444", connected));
    }

    #[test]
    fn xmrig_keeps_its_local_pool_during_its_first_seconds() {
        assert!(!start_pool_lost("127.0.0.1:3333", xmrig_summary(3, "")));
    }

    #[test]
    fn xmrig_keeps_a_remote_pool_it_never_connected_to() {
        let remote = "pool.example.com:3333";
        assert!(!start_pool_lost(remote, xmrig_summary(60, "")));
    }

    #[test]
    fn xmrig_started_on_xmrig_proxy_stays_on_it() {
        assert!(!start_pool_lost("127.0.0.1:3355", xmrig_summary(60, "")));
    }

    #[test]
    fn a_start_pool_written_with_a_scheme_is_recognised() {
        let with_scheme = "stratum+tcp://localhost:3333";
        assert!(start_pool_lost(with_scheme, xmrig_summary(60, "")));
    }

    #[test]
    fn a_start_pool_at_the_ipv6_loopback_address_is_the_local_p2pool() {
        assert!(start_pool_lost("[::1]:3333", xmrig_summary(60, "")));
    }

    // One watchdog pass of an XMRig whose first connection is overdue, with P2Pool on port
    // 3334 and a move that fails. Returns whether the move is tried.
    fn move_tried(start_pool: &mut Option<Pool>, p2pool_alive: bool) -> bool {
        let given = Helper::given_pool(None, start_pool.as_ref(), true);
        let lost = Helper::lost_local_pool(&mut None, None, given, false, PROXY_PORT, 3334);
        Helper::move_reason(lost, p2pool_alive, start_pool).is_some()
    }

    #[test]
    fn a_move_from_the_start_pool_is_tried_once() {
        let mut start_pool = Helper::own_p2pool("127.0.0.1:3333", PROXY_PORT);
        assert!(move_tried(&mut start_pool, true));
        assert!(!move_tried(&mut start_pool, true));
    }

    #[test]
    fn a_move_from_the_start_pool_waits_for_p2pool_to_run() {
        let mut start_pool = Helper::own_p2pool("127.0.0.1:3333", PROXY_PORT);
        assert!(!move_tried(&mut start_pool, false));
        assert!(move_tried(&mut start_pool, true));
    }

    #[test]
    fn a_pool_given_to_xmrig_counts_before_its_start_pool() {
        let start_pool = Some(Pool::P2pool(P2POOL_PORT));
        let sent_to = Some(Pool::XmrigProxy(PROXY_PORT));
        let given = Helper::given_pool(sent_to, start_pool.as_ref(), true);
        assert!(matches!(given, Some(Pool::XmrigProxy(PROXY_PORT))));
    }

    fn start_url(state: &crate::disk::state::Xmrig) -> String {
        let img = Mutex::new(ImgXmrig::new());
        Helper::mutate_img_xmrig(&img, state, P2POOL_PORT);
        img.into_inner().unwrap().url
    }

    #[test]
    fn an_advanced_xmrig_starts_on_the_pool_set_in_its_tab() {
        let advanced = crate::disk::state::Xmrig {
            simple: false,
            ..Default::default()
        };
        assert_eq!(start_url(&advanced), "127.0.0.1:3333");
    }

    #[test]
    fn custom_options_start_on_their_first_pool() {
        let options = custom_start_options("-o pool.example.com:3333 --url 127.0.0.1:3333");
        assert_eq!(start_url(&options), "pool.example.com:3333");
    }

    #[test]
    fn the_dev_donation_does_not_change_the_pool_xmrig_is_on() {
        let mut mined = Some(Pool::P2pool(P2POOL_PORT));
        let donation = Some(Pool::Custom("donate.ssl.xmrig.com".to_string(), 443));
        Helper::lost_local_pool(&mut mined, donation, None, false, PROXY_PORT, P2POOL_PORT);
        assert!(Helper::lost_local_pool(&mut mined, None, None, false, PROXY_PORT, 3334).is_some());
    }

    fn sent_to_xmrig_proxy() -> Mutex<ImgXmrig> {
        Mutex::new(ImgXmrig {
            sent_to: Some(Pool::XmrigProxy(PROXY_PORT)),
            ..ImgXmrig::new()
        })
    }

    #[test]
    fn an_advanced_start_clears_the_pool_xmrig_was_sent_to() {
        let img = sent_to_xmrig_proxy();
        let advanced = crate::disk::state::Xmrig {
            simple: false,
            ..Default::default()
        };
        Helper::mutate_img_xmrig(&img, &advanced, P2POOL_PORT);
        assert!(img.lock().unwrap().sent_to.is_none());
    }

    #[test]
    fn a_start_with_custom_options_clears_the_pool_xmrig_was_sent_to() {
        let img = sent_to_xmrig_proxy();
        let options = custom_start_options("-o pool.example.com:3333");
        Helper::mutate_img_xmrig(&img, &options, P2POOL_PORT);
        assert!(img.lock().unwrap().sent_to.is_none());
    }

    #[test]
    fn xmrig_leaves_a_stopped_xmrig_proxy_it_mined_on() {
        let mut mined = None;
        let proxy = Some(Pool::XmrigProxy(PROXY_PORT));
        assert!(
            Helper::lost_local_pool(&mut mined, proxy, None, true, PROXY_PORT, P2POOL_PORT)
                .is_none()
        );
        let lost = Helper::lost_local_pool(&mut mined, None, None, false, PROXY_PORT, P2POOL_PORT);
        assert_eq!(lost, Some("XMRig-Proxy is not alive"));
    }

    #[test]
    fn xmrig_leaves_an_xmrig_proxy_that_no_longer_takes_it_on_the_port_it_was_sent_to() {
        let sent_to = Some(Pool::XmrigProxy(PROXY_PORT));
        let lost = |proxy_port| {
            Helper::lost_local_pool(
                &mut None,
                None,
                sent_to.clone(),
                true,
                proxy_port,
                P2POOL_PORT,
            )
        };
        assert_eq!(lost(PROXY_PORT), None);
        let elsewhere = Some("XMRig-Proxy listens on another address");
        assert_eq!(lost(PROXY_PORT + 1), elsewhere);
        assert_eq!(lost(Pool::NO_PORT), elsewhere);
    }

    #[test]
    fn xmrig_keeps_an_xmrig_proxy_it_reaches_at_another_local_address() {
        let line = "net      use pool [::1]:3355  ::1";
        let shown = crate::regex::detect_pool_xmrig(line, PROXY_PORT, P2POOL_PORT);
        assert!(
            matches!(shown, Some(Pool::XmrigProxy(PROXY_PORT))),
            "{shown:?}"
        );
        let lost =
            Helper::lost_local_pool(&mut None, shown, None, true, Pool::NO_PORT, P2POOL_PORT);
        assert_eq!(lost, None);
    }

    #[test]
    fn xmrig_leaves_an_xmrig_proxy_that_stopped_before_the_first_job() {
        let mut mined = Some(Pool::P2pool(P2POOL_PORT));
        let sent_to = Some(Pool::XmrigProxy(PROXY_PORT));
        assert!(
            Helper::lost_local_pool(&mut mined, None, sent_to, false, PROXY_PORT, P2POOL_PORT)
                .is_some()
        );
    }

    #[test]
    fn xmrig_sent_back_to_p2pool_stays_on_it() {
        let mut mined = Some(Pool::XmrigProxy(PROXY_PORT));
        let sent_to = Some(Pool::P2pool(P2POOL_PORT));
        assert!(
            Helper::lost_local_pool(&mut mined, None, sent_to, false, PROXY_PORT, P2POOL_PORT)
                .is_none()
        );
    }

    #[test]
    fn xmrig_follows_p2pool_to_its_new_port() {
        let mut mined = Some(Pool::P2pool(P2POOL_PORT));
        let lost = Helper::lost_local_pool(&mut mined, None, None, false, PROXY_PORT, 3334);
        assert_eq!(lost, Some("p2pool listens on another port"));
    }

    #[test]
    fn xmrig_follows_p2pool_to_its_new_port_while_xmrig_proxy_runs() {
        let mut mined = Some(Pool::P2pool(P2POOL_PORT));
        assert!(Helper::lost_local_pool(&mut mined, None, None, true, PROXY_PORT, 3334).is_some());
    }

    #[test]
    fn xmrig_started_on_localhost_follows_p2pool_to_its_new_port() {
        let line = "net      new job from localhost:3333 diff 402K algo rx/0 height 2241142";
        let shown = crate::regex::detect_pool_xmrig(line, PROXY_PORT, P2POOL_PORT);
        let mut mined = None;
        Helper::lost_local_pool(&mut mined, shown, None, false, PROXY_PORT, P2POOL_PORT);
        let lost = Helper::lost_local_pool(&mut mined, None, None, false, PROXY_PORT, 3334);
        assert_eq!(lost, Some("p2pool listens on another port"));
    }

    #[test]
    fn a_simple_xmrig_follows_p2pool_to_its_port_before_its_first_job() {
        let img = Mutex::new(ImgXmrig::new());
        let simple = crate::disk::state::Xmrig::default();
        Helper::mutate_img_xmrig(&img, &simple, P2POOL_PORT);
        let sent_to = img.lock().unwrap().sent_to.clone();
        assert!(
            Helper::lost_local_pool(&mut None, None, sent_to, false, PROXY_PORT, 3334).is_some()
        );
    }

    #[test]
    fn xmrig_returns_to_p2pool_when_its_xvb_pool_gives_no_job() {
        let mut mined = None;
        let xvb = Some(Pool::XvBEurope(String::new()));
        let mining = Helper::lost_local_pool(
            &mut mined,
            xvb.clone(),
            xvb.clone(),
            false,
            PROXY_PORT,
            P2POOL_PORT,
        );
        assert!(mining.is_none());
        let lost = Helper::lost_local_pool(&mut mined, None, xvb, false, PROXY_PORT, P2POOL_PORT);
        assert_eq!(lost, Some("its XvB pool gives no job"));
    }

    #[test]
    fn xmrig_keeps_an_xvb_pool_set_in_its_start_options() {
        let mut mined = None;
        let own = Some(Pool::XvBEurope(String::new()));
        Helper::lost_local_pool(&mut mined, own, None, false, PROXY_PORT, P2POOL_PORT);
        assert!(
            Helper::lost_local_pool(&mut mined, None, None, false, PROXY_PORT, P2POOL_PORT)
                .is_none()
        );
    }

    #[test]
    fn xmrig_keeps_a_pool_set_in_its_start_options() {
        let mut mined = None;
        let own = Some(Pool::Custom("pool.example.com".to_string(), 3333));
        Helper::lost_local_pool(&mut mined, own, None, true, PROXY_PORT, P2POOL_PORT);
        assert!(
            Helper::lost_local_pool(&mut mined, None, None, false, PROXY_PORT, P2POOL_PORT)
                .is_none()
        );
    }

    // Whether XMRig goes back to P2Pool, `since_sent` seconds after it was sent to an XvB pool,
    // while its output shows `shown`.
    fn back_from_xvb(shown: Pool, since_sent: u64) -> bool {
        let xvb = Some(Pool::XvBEurope(String::new()));
        let since_sent = Duration::from_secs(since_sent);
        let shown = Helper::reached_pool(Some(shown), xvb.as_ref(), since_sent);
        Helper::lost_local_pool(&mut None, shown, xvb, false, PROXY_PORT, P2POOL_PORT).is_some()
    }

    #[test]
    fn xmrig_returns_to_p2pool_when_its_xvb_pool_never_answers() {
        assert!(back_from_xvb(Pool::P2pool(P2POOL_PORT), 10));
    }

    #[test]
    fn an_xvb_pool_gets_a_few_seconds_to_answer() {
        assert!(!back_from_xvb(Pool::P2pool(P2POOL_PORT), 3));
    }

    #[test]
    fn xmrig_stays_on_an_xvb_pool_that_gives_jobs() {
        assert!(!back_from_xvb(Pool::XvBEurope(String::new()), 60));
    }

    #[test]
    fn the_dev_donation_does_not_take_xmrig_from_its_xvb_pool() {
        let donation = Pool::Custom("donate.ssl.xmrig.com".to_string(), 443);
        assert!(!back_from_xvb(donation, 60));
    }

    #[test]
    fn only_an_xvb_pool_has_a_time_limit_to_answer() {
        let on_proxy = Some(Pool::XmrigProxy(PROXY_PORT));
        let reached = Helper::reached_pool(on_proxy, None, Duration::from_secs(60));
        assert!(reached.is_some());
    }

    fn custom_start_options(arguments: &str) -> crate::disk::state::Xmrig {
        crate::disk::state::Xmrig {
            simple: false,
            arguments: arguments.to_string(),
            token: "in the field".to_string(),
            ..Default::default()
        }
    }

    fn api_address(img: &Mutex<ImgXmrig>) -> String {
        let img = img.lock().unwrap();
        format!("{}:{}", img.api_host, img.api_port)
    }

    #[test]
    fn both_option_spellings_set_the_xmrig_api_address() {
        let img = Mutex::new(ImgXmrig::new());
        let options = custom_start_options(
            "--http-host=192.168.1.5 --http-port 18089 --http-access-token=old --http-access-token mine",
        );
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(api_address(&img), "192.168.1.5:18089");
        assert_eq!(img.lock().unwrap().token, "mine");
    }

    #[test]
    fn custom_options_without_host_or_token_use_localhost_and_no_token() {
        let img = Mutex::new(ImgXmrig {
            token: "of the last start".to_string(),
            ..ImgXmrig::new()
        });
        let options = custom_start_options("--http-port=18089");
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(api_address(&img), "127.0.0.1:18089");
        assert_eq!(img.lock().unwrap().token, "");
    }

    #[test]
    fn custom_options_without_api_options_use_the_default_api_address() {
        let img = Mutex::new(ImgXmrig::new());
        let options = custom_start_options("-c config.json");
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(api_address(&img), "127.0.0.1:18088");
    }

    #[test]
    fn an_advanced_xmrig_api_is_asked_on_the_address_set_in_its_tab() {
        let img = Mutex::new(ImgXmrig::new());
        let advanced = crate::disk::state::Xmrig {
            simple: false,
            api_ip: "192.168.1.5".to_string(),
            api_port: "18089".to_string(),
            ..Default::default()
        };
        Helper::mutate_img_xmrig(&img, &advanced, 3333);
        assert_eq!(api_address(&img), "192.168.1.5:18089");
    }

    #[test]
    fn a_simple_xmrig_api_is_asked_with_the_token_of_its_tab() {
        let img = Mutex::new(ImgXmrig::new());
        let simple = crate::disk::state::Xmrig {
            token: "in the field".to_string(),
            ..Default::default()
        };
        Helper::mutate_img_xmrig(&img, &simple, 3333);
        assert_eq!(img.lock().unwrap().token, "in the field");
    }

    #[test]
    fn custom_options_threads_are_shown_in_the_status_tab() {
        let img = Mutex::new(ImgXmrig {
            threads: "2".to_string(),
            ..ImgXmrig::new()
        });
        let options = custom_start_options("-o pool.example.com:3333 -t 6");
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(img.lock().unwrap().threads, "6");
    }

    #[test]
    fn custom_options_threads_attached_to_their_letter_are_shown_in_the_status_tab() {
        let img = Mutex::new(ImgXmrig::new());
        let options = custom_start_options("-o pool.example.com:3333 -t6");
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(img.lock().unwrap().threads, "6");
    }

    #[test]
    fn custom_options_without_threads_show_an_unknown_count() {
        let img = Mutex::new(ImgXmrig {
            threads: "2".to_string(),
            ..ImgXmrig::new()
        });
        Helper::mutate_img_xmrig(
            &img,
            &custom_start_options("-o pool.example.com:3333"),
            3333,
        );
        assert_eq!(img.lock().unwrap().threads, ImgXmrig::new().threads);
    }

    #[test]
    fn localhost_is_given_to_xmrig_as_an_address() {
        let options = custom_start_options("--http-host=localhost --http-port 18088");
        let args = Helper::build_xmrig_args(&options, StartOptionsMode::Custom, 3333);
        assert!(
            args.contains(&"--http-host=127.0.0.1".to_string()),
            "{args:?}"
        );
    }

    #[test]
    fn localhost_in_capitals_is_given_to_xmrig_as_an_address() {
        let options = crate::disk::state::Xmrig {
            simple: false,
            ip: "LocalHost".to_string(),
            port: "3333".to_string(),
            api_ip: "LocalHost".to_string(),
            ..Default::default()
        };
        let args = Helper::build_xmrig_args(&options, StartOptionsMode::Advanced, 3333);
        let value = |option| args.iter().skip_while(|arg| *arg != option).nth(1);
        assert_eq!(value("--url").map(String::as_str), Some("127.0.0.1:3333"));
        assert_eq!(value("--http-host").map(String::as_str), Some("127.0.0.1"));
        let img = Mutex::new(ImgXmrig::new());
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(img.lock().unwrap().url, "127.0.0.1:3333");
        assert_eq!(img.lock().unwrap().api_host, "127.0.0.1");
        let options = custom_start_options("--http-host LocalHost --rig-id localhost");
        let args = Helper::build_xmrig_args(&options, StartOptionsMode::Custom, 3333);
        assert_eq!(args, ["--http-host", "127.0.0.1", "--rig-id", "localhost"]);
    }

    #[test]
    fn ipv6_address_of_a_pool_given_to_xmrig_in_brackets() {
        for ip in ["2001:db8::5", "[2001:db8::5]"] {
            let options = crate::disk::state::Xmrig {
                simple: false,
                ip: ip.to_string(),
                port: "3333".to_string(),
                ..Default::default()
            };
            let args = Helper::build_xmrig_args(&options, StartOptionsMode::Advanced, 3333);
            let url = args.iter().skip_while(|arg| *arg != "--url").nth(1);
            assert_eq!(url.map(String::as_str), Some("[2001:db8::5]:3333"), "{ip}");
            let img = Mutex::new(ImgXmrig::new());
            Helper::mutate_img_xmrig(&img, &options, 3333);
            assert_eq!(img.lock().unwrap().url, "[2001:db8::5]:3333", "{ip}");
        }
    }

    fn solo_node(daemon: bool) -> crate::disk::state::Xmrig {
        crate::disk::state::Xmrig {
            simple: false,
            ip: "127.0.0.1".to_string(),
            port: "18081".to_string(),
            daemon,
            ..Default::default()
        }
    }

    #[test]
    fn a_solo_node_is_given_to_xmrig_as_a_daemon() {
        let daemon = [true, false].map(|daemon| {
            let args =
                Helper::build_xmrig_args(&solo_node(daemon), StartOptionsMode::Advanced, 3333);
            args.contains(&"--daemon".to_string())
        });
        assert_eq!(daemon, [true, false]);
    }

    #[test]
    fn a_solo_node_on_this_machine_is_not_the_local_p2pool() {
        let start_pool = |options: &crate::disk::state::Xmrig| {
            let img = Mutex::new(ImgXmrig::new());
            Helper::mutate_img_xmrig(&img, options, 3333);
            Helper::start_pool(&img.lock().unwrap(), PROXY_PORT).is_some()
        };
        let solo = [
            solo_node(true),
            custom_start_options("-o 127.0.0.1:18081 --daemon"),
        ];
        let pool = [solo_node(false), custom_start_options("-o 127.0.0.1:18081")];
        assert_eq!(
            (
                solo.each_ref().map(start_pool),
                pool.each_ref().map(start_pool)
            ),
            ([false; 2], [true; 2])
        );
    }

    #[test]
    fn no_token_is_sent_to_an_xmrig_api_without_token() {
        let mut api = mockito::Server::new();
        let asked = api
            .mock("GET", "/1/summary")
            .match_header("authorization", mockito::Matcher::Missing)
            .create();
        let summary = format!("{}/1/summary", api.url());
        let _ = block_on(PrivXmrigApi::request_xmrig_api(
            &local_client(),
            &summary,
            "",
        ));
        asked.assert();
    }

    #[test]
    fn an_xmrig_api_bound_to_every_address_is_asked_on_127_0_0_1() {
        let img = Mutex::new(ImgXmrig::new());
        let advanced = crate::disk::state::Xmrig {
            simple: false,
            api_ip: "0.0.0.0".to_string(),
            api_port: "18089".to_string(),
            ..Default::default()
        };
        Helper::mutate_img_xmrig(&img, &advanced, 3333);
        assert_eq!(api_address(&img), "127.0.0.1:18089");
        let options = custom_start_options("--http-host=:: --http-port 18089");
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(api_address(&img), "127.0.0.1:18089");
    }

    #[test]
    fn an_xmrig_api_on_an_ipv6_address_is_asked_on_that_address() {
        let img = Mutex::new(ImgXmrig::new());
        let options = custom_start_options("--http-host=fd00::5 --http-port 18089");
        Helper::mutate_img_xmrig(&img, &options, 3333);
        assert_eq!(api_address(&img), "[fd00::5]:18089");
    }

    #[test]
    fn pool_changes_use_the_api_host_of_the_xmrig_options() {
        let img = Arc::new(Mutex::new(ImgXmrig::new()));
        let options = custom_start_options("--http-host=192.168.1.5 --http-port 18089");
        Helper::mutate_img_xmrig(&img, &options, 3333);
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            img,
            local_client(),
        );
        assert_eq!(xmrig.url_api_config(), "http://192.168.1.5:18089/1/config");
    }

    // XMRig-Proxy started with these options listens on the port of P2Pool.
    fn proxy_without_bind() -> XmrigProxy {
        XmrigProxy {
            simple: false,
            arguments: "-o pool.example:3333 --user x".to_string(),
            ..XmrigProxy::default()
        }
    }

    fn process(name: ProcessName, state: ProcessState) -> Arc<Mutex<Process>> {
        let process = not_alive(name);
        process.lock().unwrap().state = state;
        process
    }

    // The states of P2Pool and of XMRig-Proxy, both set to the port of P2Pool, with the pool that
    // XMRig mines on there. An XMRig-Proxy without a pool job leaves XvB on the console of XMRig.
    fn on_shared_port() -> [(ProcessState, ProcessState, Pool); 4] {
        use ProcessState::{Alive, Dead, NotMining};
        let (p2pool, proxy) = (Pool::P2pool(P2POOL_PORT), Pool::XmrigProxy(P2POOL_PORT));
        [
            (Dead, Dead, p2pool.clone()),
            (Alive, Dead, p2pool),
            (Alive, NotMining, proxy.clone()),
            (Dead, NotMining, proxy),
        ]
    }

    fn proxy_on_p2pool_port() -> ImgProxy {
        ImgProxy {
            port: P2POOL_PORT,
            ..ImgProxy::new()
        }
    }

    #[test]
    fn xmrig_shows_xmrig_proxy_on_a_port_it_shares_with_p2pool_only_while_it_runs() {
        for (p2pool_state, proxy_state, pool) in on_shared_port() {
            let xmrig = xmrig();
            *xmrig.lock().unwrap().output_parse.lock().unwrap() =
                "net      use pool 127.0.0.1:3333  127.0.0.1\n\
                 net      new job from 127.0.0.1:3333 diff 402K algo rx/0 height 2241142\n"
                    .to_string();
            let p2pool = process(ProcessName::P2pool, p2pool_state);
            let proxy = process(ProcessName::XmrigProxy, proxy_state);
            let mut shown = PubXmrigApi::new();
            PubXmrigApi::update_from_output(
                &mut shown,
                Duration::ZERO,
                &mut xmrig.lock().unwrap(),
                &p2pool.lock().unwrap(),
                &proxy.lock().unwrap(),
                &Arc::new(Mutex::new(proxy_on_p2pool_port())),
                &Arc::new(Mutex::new(ImgP2pool::new())),
                &proxy_without_bind(),
                &P2pool::default(),
            );
            assert_eq!(shown.pool, Some(pool), "{p2pool_state:?} {proxy_state:?}");
        }
    }

    #[test]
    fn xvb_sees_xmrig_on_xmrig_proxy_on_a_port_it_shares_with_p2pool_only_while_it_runs() {
        for (p2pool_state, proxy_state, pool) in on_shared_port() {
            let xvb_api = Arc::new(Mutex::new(PubXvbApi::new()));
            let line = "[2026-12-07 22:06:23.238]  net      use pool 127.0.0.1:3333  127.0.0.1\n";
            Helper::read_pty_xmrig(
                Arc::new(Mutex::new(String::new())),
                Arc::new(Mutex::new(String::new())),
                Box::new(std::io::Cursor::new(line)),
                xvb(ProcessState::Alive),
                process(ProcessName::XmrigProxy, proxy_state),
                process(ProcessName::P2pool, p2pool_state),
                &xvb_api,
                &P2pool::default(),
                &Arc::new(Mutex::new(ImgP2pool::new())),
                &Arc::new(Mutex::new(proxy_on_p2pool_port())),
                &proxy_without_bind(),
            );
            let held = xvb_api.lock().unwrap().current_pool.clone();
            assert_eq!(held, Some(pool), "{p2pool_state:?} {proxy_state:?}");
        }
    }

    #[test]
    fn a_start_pool_on_the_port_of_xmrig_proxy_is_p2pool_while_the_proxy_is_stopped() {
        let (proxy, img) = (proxy_without_bind(), proxy_on_p2pool_port());
        let start_pool =
            |alive| Helper::own_p2pool("127.0.0.1:3333", proxy.pool_port(alive, &img, P2POOL_PORT));
        assert_eq!(start_pool(false), Some(Pool::P2pool(P2POOL_PORT)));
        assert_eq!(start_pool(true), None);
    }
}
