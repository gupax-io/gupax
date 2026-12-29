use crate::APP_DEFAULT_HEIGHT;
use crate::APP_DEFAULT_WIDTH;
use crate::GUPAX_TAB_ABOUT;
use crate::GUPAX_TAB_GUPAX;
use crate::GUPAX_TAB_NODE;
use crate::GUPAX_TAB_P2POOL;
use crate::GUPAX_TAB_STATUS;
use crate::GUPAX_TAB_XMRIG;
use crate::GUPAX_TAB_XMRIG_PROXY;
use crate::GUPAX_TAB_XVB;
use crate::GUPAX_VERSION;
use crate::NODE_EXTERNAL_BIND;
use crate::OS;
use crate::app::panels::middle::ThreadsGiven;
use crate::app::panels::middle::common::list_poolnode::follow_entry;
#[cfg(not(feature = "distro"))]
use crate::app::panels::middle::settings::changelog::Changelog;
use crate::cli::Cli;
use crate::cli::parse_args;
use crate::components::gupax::FileWindow;
use crate::components::node::Ping;
use crate::components::node::RemoteNodes;
use crate::components::update::Update;
use crate::disk::consts::GUPAX_P2POOL_API_DIRECTORY;
use crate::disk::consts::NODE_TOML;
use crate::disk::consts::POOL_TOML;
use crate::disk::consts::STATE_TOML;
use crate::disk::create_gupax_dir;
use crate::disk::create_gupax_p2pool_dir;
use crate::disk::errors::TomlError;
use crate::disk::get_gupax_data_path;
use crate::disk::gupax_p2pool_api::GupaxP2poolApi;
use crate::disk::node::Node;
use crate::disk::pool::Pool;
use crate::disk::state::GupaxTheme;
use crate::disk::state::State;
use crate::errors::ErrorButtons;
use crate::errors::ErrorFerris;
use crate::errors::ErrorState;
use crate::errors::NodeLaunch;
use crate::helper::Helper;
use crate::helper::Process;
use crate::helper::ProcessName;
use crate::helper::crawler::Crawler;
use crate::helper::node::ImgNode;
use crate::helper::node::PubNodeApi;
use crate::helper::notification::NotificationApi;
use crate::helper::p2pool::ImgP2pool;
use crate::helper::p2pool::PubP2poolApi;
use crate::helper::sys_info::Sys;
use crate::helper::xrig::xmrig::ImgXmrig;
use crate::helper::xrig::xmrig::PubXmrigApi;
use crate::helper::xrig::xmrig_proxy::ImgProxy;
use crate::helper::xrig::xmrig_proxy::PubXmrigProxyApi;
use crate::helper::xvb::PubXvbApi;
use crate::helper::xvb::algorithm::XvbMode;
use crate::inits::contrast_scroll_bars;
use crate::inits::init_passes;
use crate::inits::init_text_styles;
use crate::miscs::cmp_f64;
use crate::miscs::get_exe;
use crate::miscs::get_exe_dir;
use crate::utils::constants::VISUALS_GUPAX_DARK;
use crate::utils::constants::VISUALS_GUPAX_LIGHT;
use copy_dir::copy_dir;
use derive_more::derive::Display;
use eframe::CreationContext;
use eframe::Renderer;
use egui::Context;
use egui::Vec2;
use egui_commonmark::CommonMarkCache;
use log::debug;
use log::error;
use log::info;
use log::warn;
use panels::middle::common::list_poolnode::PoolNode;
use serde::Deserialize;
use serde::Serialize;
use std::cell::LazyCell;
use std::fs::remove_dir_all;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::Ipv6Addr;
use std::path::PathBuf;
use std::process::exit;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Instant;
use std::time::SystemTime;
use strum::EnumIter;

pub mod eframe_impl;
pub mod keys;
pub mod panels;
pub mod quit;
pub mod submenu_enum;
pub mod window;

use window::{FirstWindow, place_new_window};

pub type BackupNodes = Arc<Mutex<Vec<PoolNode>>>;
//---------------------------------------------------------------------------------------------------- Struct + Impl
// The state of the outer main [App].
// See the [State] struct in [state.rs] for the
// actual inner state of the tab settings.
/// `Clone` and `Send` handle to the [`App`], shared between threads.
/// `GuiApp` in [`eframe_impl`] uses it and holds the main-thread-only
/// state, the tray icon.
#[derive(Clone)]
pub struct AppEgui {
    pub inner: Arc<egui::mutex::Mutex<App>>,
}
/// State of the main window relative to the system tray.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WindowState {
    #[default]
    Visible,
    /// [--tray]: the first window is hidden once the tray icon exists
    /// (Linux creates no window, see
    /// [`crate::app::eframe_impl::start_in_tray`]).
    StartingInTray,
    /// On Linux no window exists.
    HiddenToTray,
}

/// Progress of a quit that has been asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum QuitPhase {
    #[default]
    None,
    /// The GUI thread has not started the quit yet.
    Asked,
    /// The children are being stopped, and Gupax exits after them.
    Stopping,
}

#[allow(unused)]
pub struct App {
    // Misc state
    pub tab: Tab, // What tab are we on?
    // This is a one time trigger so [init_text_styles()] isn't
    // called 60x a second when resizing the window. Instead,
    // it only gets called if this bool is true and the user
    // is hovering over egui (ctx.is_pointer_over_area()).
    pub must_resize: bool, // Sets the flag so we know to [init_text_styles()]
    // State
    pub og: Arc<Mutex<State>>, // og = Old state to compare against
    pub state: State,          // state = Working state (current settings)
    pub update: Update,        // State for update data [update.rs]
    pub file_window: Arc<Mutex<FileWindow>>, // State for the path selector in [Gupax]
    pub ping: Arc<Mutex<Ping>>, // Ping data found in [node.rs]
    pub og_node_vec: Vec<(String, PoolNode)>, // Manual Node database
    pub node_vec: Vec<(String, PoolNode)>, // Manual Node database
    pub og_pool_vec: Vec<(String, PoolNode)>, // Manual Pool database
    pub pool_vec: Vec<(String, PoolNode)>, // Manual Pool database
    pub diff: bool,            // This bool indicates state changes
    // Restart state:
    // If Gupax updated itself, this represents that the
    // user should (but isn't required to) restart Gupax.
    pub restart: Arc<Mutex<bool>>,
    // Error State:
    // These values are essentially global variables that
    // indicate if an error message needs to be displayed
    // (it takes up the whole screen with [error_msg] and buttons for ok/quit/etc)
    pub error_state: ErrorState,
    // Messages about the files moved aside at start.
    notices: Vec<String>,
    // Helper/API State:
    // This holds everything related to the data processed by the "helper thread".
    // This includes the "helper" threads public P2Pool/XMRig's API.
    pub helper: Arc<Mutex<Helper>>, // [Helper] state, mostly for Gupax uptime
    pub pub_sys: Arc<Mutex<Sys>>,   // [Sys] state, read by [Status], mutated by [Helper]
    pub node: Arc<Mutex<Process>>,  // [Node] process state
    pub p2pool: Arc<Mutex<Process>>, // [P2Pool] process state
    pub xmrig: Arc<Mutex<Process>>, // [XMRig] process state
    pub xmrig_proxy: Arc<Mutex<Process>>, // [XMRig-Proxy] process state
    pub xvb: Arc<Mutex<Process>>,   // [Xvb] process state
    pub node_api: Arc<Mutex<PubNodeApi>>, // Public ready-to-print node API made by the "helper" thread
    pub p2pool_api: Arc<Mutex<PubP2poolApi>>, // Public ready-to-print P2Pool API made by the "helper" thread
    pub xmrig_api: Arc<Mutex<PubXmrigApi>>, // Public ready-to-print XMRig API made by the "helper" thread
    pub xmrig_proxy_api: Arc<Mutex<PubXmrigProxyApi>>, // Public ready-to-print XMRigProxy API made by the "helper" thread
    pub xvb_api: Arc<Mutex<PubXvbApi>>,                // Public XvB API
    pub notifications_api: Arc<Mutex<NotificationApi>>, // Public XvB API
    pub node_img: Arc<Mutex<ImgNode>>,
    pub p2pool_img: Arc<Mutex<ImgP2pool>>, // A one-time snapshot of what data P2Pool started with
    pub xmrig_img: Arc<Mutex<ImgXmrig>>,
    pub proxy_img: Arc<Mutex<ImgProxy>>,
    pub ip_local: Arc<Mutex<Option<IpAddr>>>,
    pub ip_public: Arc<Mutex<Option<Ipv4Addr>>>,
    pub ip_public_v6: Arc<Mutex<Option<Ipv6Addr>>>,
    pub proxy_port_reachable: Arc<Mutex<bool>>, // is the proxy port reachable from public ip ?
    pub proxy_port_reachable_v6: Arc<Mutex<bool>>,
    pub crawler: Arc<Mutex<Crawler>>,
    // STDIN Buffer
    pub node_stdin: String, // The buffer between the node console and the [Helper]
    pub p2pool_stdin: String, // The buffer between the p2pool console and the [Helper]
    pub xmrig_stdin: String, // The buffer between the xmrig console and the [Helper]
    pub xmrig_proxy_stdin: String, // The buffer between the xmrig-proxy console and the [Helper]
    pub xmrig_threads: ThreadsGiven,
    // Stratum port of the P2Pool settings, with the settings and P2Pool path it was read for, and
    // the time of the read.
    pub p2pool_settings_port: Option<(crate::disk::state::P2pool, PathBuf, Instant, u16)>,
    // State from [--flags]
    pub no_startup: bool,
    pub daemon: bool,
    pub start_in_tray_flag: bool,
    pub window_state: WindowState,
    /// A close that hides to the tray was sent and is not processed yet.
    pub hide_close_pending: bool,
    /// Size of the window, for a window re-created from the tray.
    pub last_window_size: Option<Vec2>,
    pub quit_phase: QuitPhase,
    pub first_window: FirstWindow,
    /// The scale of the window, and the frame that set it.
    pub scale_set: (f32, u64),
    /// The last size given to the window, and the frame that set it.
    pub size_set: Option<(Vec2, u64)>,
    // Gupax-P2Pool API
    // Gupax's P2Pool API (e.g: ~/.local/share/gupax/p2pool/)
    // This is a file-based API that contains data for permanent stats.
    // The below struct holds everything needed for it, the paths, the
    // actual stats, and all the functions needed to mutate them.
    pub gupax_p2pool_api: Arc<Mutex<GupaxP2poolApi>>,
    // Static stuff
    pub benchmarks: Vec<Benchmark>,     // XMRig CPU benchmarks
    pub pid: sysinfo::Pid,              // Gupax's PID
    pub max_threads: u16,               // Max amount of detected system threads
    pub now: Instant,                   // Internal timer
    pub exe: String,                    // Path for [Gupax] binary
    pub dir: String,                    // Directory [Gupax] binary is in
    pub resolution: Vec2,               // Frame resolution
    pub os: &'static str,               // OS
    pub admin: bool,                    // Are we admin? (for Windows)
    pub os_data_path: PathBuf,          // OS data path (e.g: ~/.local/share/gupax/)
    pub gupax_p2pool_api_path: PathBuf, // Gupax-P2Pool API path (e.g: ~/.local/share/gupax/p2pool/)
    pub state_path: PathBuf,            // State file path
    pub node_path: PathBuf,             // Node file path
    pub pool_path: PathBuf,             // Pool file path
    pub backup_hosts: BackupNodes,      // P2Pool backup nodes
    pub name_version: String,           // [Gupax vX.X.X]
    pub binaries_version: BinariesVersion,
    #[cfg(target_os = "windows")]
    pub xmrig_outside_warning_acknowledge: bool,
    #[cfg(target_os = "windows")]
    xmrig_outside_scanned: Option<Instant>,
    pub ask_download_start_acknowledge: bool,
    pub markdown_cache: LazyCell<CommonMarkCache>,
    #[cfg(not(feature = "distro"))]
    pub changelog_selected: Option<Changelog>,
}
#[derive(Clone)]
pub struct BinariesVersion {
    pub gupax_version: &'static str,
    pub node_version: String,
    pub p2pool_version: String,
    pub xmrig_version: String,
    pub proxy_version: String,
}

impl Default for BinariesVersion {
    fn default() -> Self {
        Self {
            gupax_version: GUPAX_VERSION,
            node_version: String::new(),
            p2pool_version: String::new(),
            xmrig_version: String::new(),
            proxy_version: String::new(),
        }
    }
}

impl BinariesVersion {
    pub fn version_by_name(&self, name: &str) -> &str {
        match name {
            "p2pool" => &self.p2pool_version,
            "xmrig" => &self.xmrig_version,
            "xmrig-proxy" => &self.proxy_version,
            "monerod" => &self.node_version,
            "gupax" => GUPAX_VERSION,
            _ => panic!("unknown name"),
        }
    }
}

impl AppEgui {
    pub fn new(now: Instant, args: &Cli) -> Self {
        let inner = App::new(now, args);
        Self {
            inner: Arc::new(egui::mutex::Mutex::new(inner)),
        }
    }
    #[cold]
    #[inline(never)]
    pub fn cc(cc: &CreationContext<'_>, resolution: Vec2, app: Self) -> Self {
        init_passes(&cc.egui_ctx);
        if cfg!(windows)
            && app.inner.lock().first_window == FirstWindow::New
            && let Some(window) = cc.winit_window()
        {
            place_new_window(window);
        }
        init_text_styles(
            &cc.egui_ctx,
            crate::miscs::clamp_scale(app.inner.lock().state.gupax.selected_scale),
        );
        app.inner.lock().set_theme(&cc.egui_ctx);
        app.inner.lock().resolution = resolution;
        app
    }
}

impl App {
    pub fn set_theme(&self, ctx: &Context) {
        match self.state.gupax.theme {
            GupaxTheme::Dark => ctx.set_visuals(VISUALS_GUPAX_DARK.clone()),
            GupaxTheme::Light => ctx.set_visuals(VISUALS_GUPAX_LIGHT.clone()),
            GupaxTheme::System => {
                if let Some(system_theme) = ctx.system_theme() {
                    ctx.set_theme(system_theme);
                } else {
                    ctx.set_visuals(VISUALS_GUPAX_DARK.clone());
                }
            }
        };
        ctx.all_styles_mut(contrast_scroll_bars);
    }

    #[cold]
    #[inline(never)]
    pub fn save_before_quit(&mut self) {
        if let Err(e) = State::save(&mut self.state, &self.state_path) {
            error!("State file: {e}");
        }
        if let Err(e) = Node::save(&self.node_vec, &self.node_path) {
            error!("Node list: {e}");
        }
        if let Err(e) = Pool::save(&self.pool_vec, &self.pool_path) {
            error!("Pool list: {e}");
        }
    }

    #[cold]
    #[inline(never)]
    fn in_memory(now: Instant, sysinfo: sysinfo::System, benchmarks: Vec<Benchmark>) -> Self {
        info!("App Init | P2Pool & XMRig processes...");
        let p2pool = Arc::new(Mutex::new(Process::new(
            ProcessName::P2pool,
            String::new(),
            PathBuf::new(),
        )));
        let xmrig = Arc::new(Mutex::new(Process::new(
            ProcessName::Xmrig,
            String::new(),
            PathBuf::new(),
        )));
        let xmrig_proxy = Arc::new(Mutex::new(Process::new(
            ProcessName::XmrigProxy,
            String::new(),
            PathBuf::new(),
        )));
        let xvb = Arc::new(Mutex::new(Process::new(
            ProcessName::Xvb,
            String::new(),
            PathBuf::new(),
        )));
        let node = Arc::new(Mutex::new(Process::new(
            ProcessName::Node,
            String::new(),
            PathBuf::new(),
        )));
        let p2pool_api = Arc::new(Mutex::new(PubP2poolApi::new()));
        let xmrig_api = Arc::new(Mutex::new(PubXmrigApi::new()));
        let xmrig_proxy_api = Arc::new(Mutex::new(PubXmrigProxyApi::new()));
        let xvb_api = Arc::new(Mutex::new(PubXvbApi::new()));
        let node_api = Arc::new(Mutex::new(PubNodeApi::new()));
        let node_img = Arc::new(Mutex::new(ImgNode::default()));
        let p2pool_img = Arc::new(Mutex::new(ImgP2pool::new()));
        let xmrig_img = Arc::new(Mutex::new(ImgXmrig::new()));
        let proxy_img = Arc::new(Mutex::new(ImgProxy::new()));
        let ip_local = Arc::new(Mutex::new(None));
        let ip_public = Arc::new(Mutex::new(None));
        let ip_public_v6 = Arc::new(Mutex::new(None));
        let proxy_port_reachable = Arc::new(Mutex::new(false));
        let proxy_port_reachable_v6 = Arc::new(Mutex::new(false));
        let ports_detected_local_node = Arc::new(Mutex::new(None));
        let notifications_api = Arc::new(Mutex::new(NotificationApi {
            notifications: vec![],
        }));

        let pid = match sysinfo::get_current_pid() {
            Ok(pid) => pid,
            Err(e) => {
                error!("App Init | Failed to get sysinfo PID: {e}");
                exit(1)
            }
        };
        let pub_sys = Arc::new(Mutex::new(Sys::new()));

        info!("App Init | The rest of the [App]...");
        let sysinfo = Arc::new(Mutex::new(sysinfo));
        Self {
            tab: Tab::default(),
            ping: Arc::new(Mutex::new(Ping::new(RemoteNodes::default()))),
            must_resize: true,
            og: Arc::new(Mutex::new(State::new())),
            state: State::new(),
            update: Update::new(),
            file_window: FileWindow::new(),
            og_node_vec: Node::new_vec(),
            node_vec: Node::new_vec(),
            og_pool_vec: Pool::new_vec(),
            pool_vec: Pool::new_vec(),
            restart: Arc::new(Mutex::new(false)),
            diff: false,
            error_state: ErrorState::new(),
            notices: Vec::new(),
            helper: Arc::new(Mutex::new(Helper::new(
                now,
                pub_sys.clone(),
                p2pool.clone(),
                xmrig.clone(),
                xmrig_proxy.clone(),
                xvb.clone(),
                node.clone(),
                p2pool_api.clone(),
                xmrig_api.clone(),
                xvb_api.clone(),
                xmrig_proxy_api.clone(),
                node_api.clone(),
                node_img.clone(),
                p2pool_img.clone(),
                xmrig_img.clone(),
                proxy_img.clone(),
                Arc::new(Mutex::new(GupaxP2poolApi::new())),
                ip_local.clone(),
                ip_public.clone(),
                ip_public_v6.clone(),
                proxy_port_reachable.clone(),
                proxy_port_reachable_v6.clone(),
                ports_detected_local_node.clone(),
                sysinfo.clone(),
                notifications_api.clone(),
            ))),
            node,
            p2pool,
            xmrig,
            xmrig_proxy,
            xvb,
            node_api,
            p2pool_api,
            xvb_api,
            xmrig_api,
            xmrig_proxy_api,
            crawler: Crawler::new(),
            node_img,
            p2pool_img,
            xmrig_img,
            proxy_img,
            node_stdin: String::with_capacity(10),
            p2pool_stdin: String::with_capacity(10),
            xmrig_stdin: String::with_capacity(10),
            xmrig_proxy_stdin: String::with_capacity(10),
            xmrig_threads: ThreadsGiven::default(),
            p2pool_settings_port: None,
            no_startup: false,
            daemon: false,
            start_in_tray_flag: false,
            window_state: WindowState::default(),
            hide_close_pending: false,
            last_window_size: None,
            quit_phase: QuitPhase::default(),
            first_window: FirstWindow::default(),
            scale_set: (0.0, 0),
            size_set: None,
            gupax_p2pool_api: Arc::new(Mutex::new(GupaxP2poolApi::new())),
            pub_sys,
            benchmarks,
            pid,
            max_threads: benri::threads!() as u16,
            now,
            admin: false,
            exe: String::new(),
            dir: String::new(),
            resolution: Vec2::new(APP_DEFAULT_HEIGHT, APP_DEFAULT_WIDTH),
            os: OS,
            os_data_path: PathBuf::new(),
            gupax_p2pool_api_path: PathBuf::new(),
            state_path: PathBuf::new(),
            node_path: PathBuf::new(),
            pool_path: PathBuf::new(),
            backup_hosts: Arc::new(Mutex::new(vec![])),
            name_version: format!("Gupax {GUPAX_VERSION}"),
            ip_local,
            ip_public,
            ip_public_v6,
            proxy_port_reachable,
            proxy_port_reachable_v6,
            notifications_api,
            #[cfg(target_os = "windows")]
            xmrig_outside_warning_acknowledge: false,
            #[cfg(target_os = "windows")]
            xmrig_outside_scanned: None,
            ask_download_start_acknowledge: false,
            binaries_version: BinariesVersion::default(),
            markdown_cache: LazyCell::new(CommonMarkCache::default),
            #[cfg(not(feature = "distro"))]
            changelog_selected: None,
        }
    }

    #[cold]
    #[inline(never)]
    pub fn new(now: Instant, args: &Cli) -> Self {
        info!("Initializing App Struct...");
        info!("App Init | Sysinfo...");
        // We give this to the [Helper] thread.
        //

        let mut sysinfo = sysinfo::System::new_with_specifics(
            sysinfo::RefreshKind::nothing()
                .with_cpu(sysinfo::CpuRefreshKind::everything())
                .with_processes(sysinfo::ProcessRefreshKind::nothing().with_cpu())
                .with_memory(sysinfo::MemoryRefreshKind::everything()),
        );
        sysinfo.refresh_all();

        // CPU Benchmark data initialization.
        info!("App Init | Initializing CPU benchmarks...");
        let benchmarks: Vec<Benchmark> = {
            let cpu = sysinfo.cpus()[0].brand();
            let mut json: Vec<Benchmark> =
                serde_json::from_slice(include_bytes!("../../assets/cpu.json")).unwrap();
            json.sort_by(|a, b| cmp_f64(strsim::jaro(&b.cpu, cpu), strsim::jaro(&a.cpu, cpu)));
            json
        };
        info!("App Init | Assuming user's CPU is: {}", benchmarks[0].cpu);

        let mut app = Self::in_memory(now, sysinfo, benchmarks);
        //---------------------------------------------------------------------------------------------------- App init data that *could* panic
        info!("App Init | Getting EXE path...");
        let mut panic = String::new();
        // Get exe path
        app.exe = match get_exe() {
            Ok(exe) => exe,
            Err(e) => {
                panic = format!("get_exe(): {e}");
                app.error_state
                    .set(panic.clone(), ErrorFerris::Panic, ErrorButtons::Quit);
                String::new()
            }
        };
        // Get exe directory path
        app.dir = match get_exe_dir() {
            Ok(dir) => dir,
            Err(e) => {
                panic = format!("get_exe_dir(): {e}");
                app.error_state
                    .set(panic.clone(), ErrorFerris::Panic, ErrorButtons::Quit);
                String::new()
            }
        };
        // Get OS data path
        app.os_data_path = match get_gupax_data_path() {
            Ok(dir) => dir,
            Err(e) => {
                panic = format!("get_os_data_path(): {e}");
                app.error_state
                    .set(panic.clone(), ErrorFerris::Panic, ErrorButtons::Quit);
                PathBuf::new()
            }
        };

        info!("App Init | Setting TOML path...");
        // Set [*.toml] path
        app.state_path.clone_from(&app.os_data_path);
        app.state_path.push(STATE_TOML);
        app.node_path.clone_from(&app.os_data_path);
        app.node_path.push(NODE_TOML);
        app.pool_path.clone_from(&app.os_data_path);
        app.pool_path.push(POOL_TOML);
        // Set GupaxP2poolApi path
        app.gupax_p2pool_api_path = crate::disk::get_gupax_p2pool_path(&app.os_data_path);
        app.gupax_p2pool_api
            .lock()
            .unwrap()
            .fill_paths(&app.gupax_p2pool_api_path);

        // Apply arg state
        // It's not safe to [--reset] if any of the previous variables
        // are unset (null path), so make sure we just abort if the [panic] String contains something.
        info!("App Init | Applying argument state...");
        let mut app = parse_args(app, args, panic);

        use crate::disk::errors::TomlError::*;

        // need to upgrade old Gupax state file that is still using a node by the name.
        app.migrate_gupaxx_gupax();
        // if none exist, create:
        if !app.os_data_path.exists() {
            if let Err(e) = create_gupax_dir(&app.os_data_path) {
                panic = format!("get_os_data_path(): {e}");
                app.error_state
                    .set(panic.clone(), ErrorFerris::Panic, ErrorButtons::Quit);
            }
            let mut gupax_p2pool_dir = app.os_data_path.to_path_buf();
            gupax_p2pool_dir.push(GUPAX_P2POOL_API_DIRECTORY);
            if let Err(e) = create_gupax_p2pool_dir(&gupax_p2pool_dir) {
                panic = format!("get_os_data_path(): {e}");
                app.error_state
                    .set(panic.clone(), ErrorFerris::Panic, ErrorButtons::Quit);
            }
        }

        // Read disk state
        info!("App Init | Reading disk state...");
        app.state = match default_if_not_utf8(
            &mut app.notices,
            "State file",
            &app.state_path,
            State::get,
            State::new,
        ) {
            Ok(toml) => toml,
            Err(err) => {
                error!("State ... {err}");
                let set = match err {
                    Io(e) => Some((e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit)),
                    Path(e) => Some((e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit)),
                    Serialize(e) => Some((e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit)),
                    Deserialize(e) => Some((e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit)),
                    Merge(e) => Some((e.to_string(), ErrorFerris::Error, ErrorButtons::ResetState)),
                    _ => None,
                };
                if let Some((e, ferris, button)) = set {
                    app.error_state.set(format!("State file: {}\n\nTry deleting: {}\n\n(Warning: this will delete your Gupax settings)\n\n", e, app.state_path.display()), ferris, button);
                }

                State::new()
            }
        };

        // Clamp window resolution scaling values.
        app.state.gupax.selected_scale = crate::miscs::clamp_scale(app.state.gupax.selected_scale);
        app.fit_threads();

        app.og = Arc::new(Mutex::new(app.state.clone()));
        // Read node list
        info!("App Init | Reading node list...");
        app.node_vec = match default_if_not_utf8(
            &mut app.notices,
            "Node list",
            &app.node_path,
            Node::get,
            Node::new_vec,
        ) {
            Ok(toml) => toml,
            Err(err) => {
                error!("Node ... {err}");
                let (e, ferris, button) = match err {
                    Io(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Path(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Serialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Deserialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Merge(e) => (e.to_string(), ErrorFerris::Error, ErrorButtons::ResetState),
                    Parse(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                };
                app.error_state.set(format!("Node list: {}\n\nTry deleting: {}\n\n(Warning: this will delete your custom node list)\n\n", e, app.node_path.display()), ferris, button);
                Node::new_vec()
            }
        };
        app.og_node_vec.clone_from(&app.node_vec);
        debug!("Node Vec:");
        debug!("{:#?}", app.node_vec);
        // Read pool list
        info!("App Init | Reading pool list...");
        app.pool_vec = match default_if_not_utf8(
            &mut app.notices,
            "Pool list",
            &app.pool_path,
            Pool::get,
            Pool::new_vec,
        ) {
            Ok(toml) => toml,
            Err(err) => {
                error!("Pool ... {err}");
                let (e, ferris, button) = match err {
                    Io(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Path(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Serialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Deserialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Merge(e) => (e.to_string(), ErrorFerris::Error, ErrorButtons::ResetState),
                    Parse(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                };
                app.error_state.set(format!("Pool list: {}\n\nTry deleting: {}\n\n(Warning: this will delete your custom pool list)\n\n", e, app.pool_path.display()), ferris, button);
                Pool::new_vec()
            }
        };
        app.og_pool_vec.clone_from(&app.pool_vec);
        debug!("Pool Vec:");
        debug!("{:#?}", app.pool_vec);

        //----------------------------------------------------------------------------------------------------
        // Read [GupaxP2poolApi] disk files
        let mut gupax_p2pool_api = app.gupax_p2pool_api.lock().unwrap();
        match GupaxP2poolApi::create_all_files(&app.gupax_p2pool_api_path) {
            Ok(_) => info!("App Init | Creating Gupax-P2Pool API files ... OK"),
            Err(err) => {
                error!("GupaxP2poolApi ... {err}");
                let (e, ferris, button) = match err {
                    Io(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Path(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Serialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Deserialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Merge(e) => (e.to_string(), ErrorFerris::Error, ErrorButtons::ResetState),
                    Parse(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                };
                app.error_state.set(format!("Gupax P2Pool Stats: {}\n\nTry deleting: {}\n\n(Warning: this will delete your P2Pool payout history...!)\n\n", e, app.gupax_p2pool_api_path.display()), ferris, button);
            }
        }
        info!("App Init | Reading Gupax-P2Pool API files...");
        match gupax_p2pool_api.read_all_files_and_update() {
            Ok(_) => {
                info!(
                    "GupaxP2poolApi ... Payouts: {} | XMR (atomic-units): {}",
                    gupax_p2pool_api.payout, gupax_p2pool_api.xmr,
                );
            }
            Err(err) => {
                error!("GupaxP2poolApi ... {err}");
                let (e, ferris, button) = match err {
                    Io(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Path(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Serialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Deserialize(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                    Merge(e) => (e.to_string(), ErrorFerris::Error, ErrorButtons::ResetState),
                    Parse(e) => (e.to_string(), ErrorFerris::Panic, ErrorButtons::Quit),
                };
                app.error_state.set(format!("Gupax P2Pool Stats: {}\n\nTry deleting: {}\n\n(Warning: this will delete your P2Pool payout history...!)\n\n", e, app.gupax_p2pool_api_path.display()), ferris, button);
            }
        };
        drop(gupax_p2pool_api);
        app.helper.lock().unwrap().gupax_p2pool_api = Arc::clone(&app.gupax_p2pool_api);

        //----------------------------------------------------------------------------------------------------
        let og = app.og.lock().unwrap(); // Lock [og]

        // Apply TOML values to [Update]
        app.update = Update::new();

        // Set state version as compiled in version
        info!("App Init | Setting state Gupax version...");
        og.version.lock().unwrap().gupax = GUPAX_VERSION.to_string();
        app.state.version.lock().unwrap().gupax = GUPAX_VERSION.to_string();

        // Set saved [Tab], only if it is not hidden
        info!("App Init | Setting saved [Tab]...");
        if Tab::from_show_processes(&app.state.gupax.show_processes).contains(&app.state.gupax.tab)
        {
            app.tab = app.state.gupax.tab
        }

        // Set saved prefer local node to runtime
        app.p2pool_api.lock().unwrap().prefer_local_node = app.state.p2pool.prefer_local_node;

        // Set saved observers to runtime
        app.gupax_p2pool_api
            .lock()
            .unwrap()
            .observers
            .clone_from(&app.state.p2pool.observers);

        // Set saved choice for notifications
        app.notifications_api.lock().unwrap().notifications = app.state.gupax.notifications.clone();

        // Set saved XvB settings to XvB API
        // Need to save to pub as we read it as instant data
        debug!("Setting runtime_mode & runtime_manual_amount");
        app.xvb_api.lock().unwrap().algo_config = app.state.xvb.algo_config.clone();
        app.xvb_api.lock().unwrap().runtime_mode = XvbMode::from(&app.state.xvb);

        drop(og); // Unlock [og]

        // Save the new version in the state file
        // Before the privilege checks, whose errors are about the launch of Gupax.
        app.save_at_start();

        // Spawn the "Helper" thread.
        info!("Helper | Spawning helper thread...");
        Helper::spawn_helper(&app.helper, app.pid, app.max_threads);
        info!("Helper ... OK");

        // Gupax runs as a regular user and elevates only XMRig, where that speeds it up.
        info!("App Init | Checking for privilege level...");
        #[cfg(target_os = "windows")]
        if is_elevated::is_elevated() {
            app.admin = true;
            warn!("Windows | Admin user detected!");
        }
        #[cfg(target_family = "unix")]
        if sudo_check::check() != sudo_check::RunningAs::User {
            let id = sudo_check::check();
            error!("Unix | Regular user not detected: [{id:?}]");
            app.error_state.set(format!("Gupax was launched as: [{id:?}]\nPlease launch Gupax with regular user permissions."), ErrorFerris::Panic, ErrorButtons::Quit);
        }
        // macOS re-locates "dangerous" applications into some read-only "/private" directory.
        // It _seems_ to be fixed by moving [Gupax.app] into "/Applications".
        // So, detect if we are in in "/private" and warn the user.
        #[cfg(target_os = "macos")]
        if app.exe.starts_with("/private") {
            app.error_state.set(format!("macOS thinks Gupax is a virus!\n(macOS has relocated Gupax for security reasons)\n\nThe directory: [{}]\nSince this is a private read-only directory, it causes issues with updates and correctly locating P2Pool/XMRig. Please move Gupax into the [Applications] directory, this lets macOS relax a little.\n", app.exe), ErrorFerris::Panic, ErrorButtons::Quit);
        }
        // After the other errors of the start, each of which replaces the message on screen.
        app.show_start_warnings();
        // An error stops the auto-start, so a [--tray] start shows the window
        // with the error.
        if app.error_state.error {
            app.show_tray_start_window();
        }

        info!("App ... OK");

        // refresh version of binaries
        match Update::get_version_binary(&app.state.gupax.absolute_node_path) {
            Ok(v) => app.binaries_version.node_version = v,
            Err(e) => warn!("Updating Node version failed: {e}"),
        };
        match Update::get_version_binary(&app.state.gupax.absolute_p2pool_path) {
            Ok(v) => app.binaries_version.p2pool_version = v,
            Err(e) => warn!("Updating p2pool version failed: {e}"),
        };
        match Update::get_version_binary(&app.state.gupax.absolute_xmrig_path) {
            Ok(v) => app.binaries_version.xmrig_version = v,
            Err(e) => warn!("Updating xmrig version failed: {e}"),
        };
        match Update::get_version_binary(&app.state.gupax.absolute_xp_path) {
            Ok(v) => app.binaries_version.proxy_version = v,
            Err(e) => warn!("Updating proxy version failed: {e}"),
        };
        app
    }
    fn save_at_start(&mut self) {
        // After an error at start, the state or a list can hold the defaults of a file that failed
        // to load.
        if self.error_state.error {
            return;
        }
        if !self.notices.is_empty() {
            return;
        }
        // The saved state then holds selections found in their lists.
        info!("App Init | Selecting the saved node and pools in their lists...");
        self.follow_entries();
        if let Err(e) = State::save(&mut self.state, &self.state_path) {
            error!("State file: {e}");
        }
    }
    // A daemon has no window to show them, and an error stops the auto-start.
    fn show_start_warnings(&mut self) {
        if self.daemon {
            return;
        }
        for notice in &self.notices {
            self.error_state
                .add(notice.as_str(), ErrorFerris::Error, ErrorButtons::Okay);
        }
        // After the notices, which then keep the general error screen.
        #[cfg(target_os = "windows")]
        if self.admin {
            self.error_state.add(
                "Gupax was launched as Administrator!\nThis is not useful since Gupax v2.0.0",
                ErrorFerris::Admin,
                ErrorButtons::WindowsAdmin,
            );
        }
    }
    // A state file saved on another machine holds the thread count of that machine.
    fn fit_threads(&mut self) {
        info!("App Init | Handling max thread overflow...");
        let xmrig = &mut self.state.xmrig;
        xmrig.max_threads = self.max_threads;
        xmrig.current_threads = xmrig.current_threads.min(self.max_threads);
    }
    fn show_tray_start_window(&mut self) {
        if self.window_state == WindowState::StartingInTray {
            self.window_state = WindowState::Visible;
            self.start_in_tray_flag = false;
        }
    }
    pub fn launch_node(&mut self, launch: NodeLaunch) {
        if self.state.node.unconfirmed_external_bind() {
            // A daemon has no window to ask in.
            if self.daemon {
                warn!(
                    "Gupax | Node RPC bind IP [api_ip] is outside this machine! This RPC has no restriction: anyone who can reach this address can control the Node. Set [confirmed_external_bind = true] under [node] in the state file to allow it. Skipping the Node..."
                );
                return;
            }
            let warning = ErrorButtons::ConfirmExternalBind(launch);
            self.error_state
                .set(NODE_EXTERNAL_BIND, ErrorFerris::Cute, warning);
            self.show_tray_start_window();
            return;
        }
        let (helper, path) = (&self.helper, &self.state.gupax.absolute_node_path);
        match launch {
            NodeLaunch::Start => {
                Helper::start_node(helper, &self.state.node, path, &self.os_data_path)
            }
            NodeLaunch::Restart => {
                Helper::restart_node(helper, &self.state.node, path, &self.os_data_path);
            }
            NodeLaunch::None => (),
        }
    }
    pub fn confirm_external_bind(&mut self) {
        self.persist_flag(|state| state.node.confirmed_external_bind = true);
    }
    // [og] follows its saved lists, so that only a change of the user shows as unsaved.
    pub fn follow_entries(&mut self) {
        let mut og = self.og.lock().unwrap();
        let (nodes, pools) = (&self.og_node_vec, &self.og_pool_vec);
        follow_entry("Saved P2Pool node", &mut og.p2pool.selected_node, nodes);
        follow_entry("Saved XMRig pool", &mut og.xmrig.selected_pool, pools);
        follow_entry(
            "Saved XMRig-Proxy pool",
            &mut og.xmrig_proxy.selected_pool,
            pools,
        );
        let (state, nodes, pools) = (&mut self.state, &self.node_vec, &self.pool_vec);
        follow_entry("P2Pool node", &mut state.p2pool.selected_node, nodes);
        follow_entry("XMRig pool", &mut state.xmrig.selected_pool, pools);
        follow_entry(
            "XMRig-Proxy pool",
            &mut state.xmrig_proxy.selected_pool,
            pools,
        );
    }
    fn migrate_gupaxx_gupax(&mut self) {
        // check if gupax and gupaxx state path both exist
        let mut gupaxx_path = self.os_data_path.to_path_buf();
        gupaxx_path.pop();
        gupaxx_path.push("gupaxx");
        let mut gupaxx_state_path = gupaxx_path.to_path_buf();
        gupaxx_state_path.push(STATE_TOML);
        if gupaxx_state_path.exists() {
            if self.os_data_path.exists() {
                // check which one was used last
                // Some peoples may have installed gupaxx but for some reason keep to use gupax
                // We need to still use the settings from gupax in these case

                // We compare the last time gupax/gupaxx was used. If gupax is used more recently than gupaxx, we keep the settings of gupax.
                // accessed metadata is better but it's not a certain value. modified is used in backup.
                // Must be done before anything read the state file, else the result would be useless
                let mut time_modified_gupax = SystemTime::now();
                let mut time_accessed_gupax = None;
                if let Ok(metadata) = std::fs::metadata(&self.state_path) {
                    if let Ok(time) = metadata.accessed() {
                        time_accessed_gupax = Some(time)
                    }
                    if let Ok(time) = metadata.modified() {
                        time_modified_gupax = time
                    }
                }
                let mut time_modified_gupaxx = SystemTime::now();
                let mut time_accessed_gupaxx = None;
                if let Ok(metadata) = std::fs::metadata(&gupaxx_state_path) {
                    if let Ok(time) = metadata.accessed() {
                        time_accessed_gupaxx = Some(time)
                    }
                    if let Ok(time) = metadata.modified() {
                        time_modified_gupaxx = time
                    }
                }
                // do not migrate if gupax is already at v2
                let gupax_version = State::get_major_version(&self.state_path).unwrap_or_default();
                if gupax_version >= 2 {
                    return;
                }

                // if gupax state is not yet upgraded and gupaxx was accessed more recently, backup gupax and move gupaxx to gupax.
                let gupaxx_more_recent_access = if let Some(accessed_time_gupax) =
                    time_accessed_gupax
                    && let Some(accessed_time_gupaxx) = time_accessed_gupaxx
                    && let Ok(gupax_accessed) = accessed_time_gupax.elapsed()
                    && let Ok(gupaxx_accessed) = accessed_time_gupaxx.elapsed()
                    && gupax_accessed > gupaxx_accessed
                {
                    true
                } else {
                    false
                };
                let gupaxx_more_recent_modification = if let Ok(gupax_modified) =
                    time_modified_gupax.elapsed()
                    && let Ok(gupaxx_modified) = time_modified_gupaxx.elapsed()
                    && gupax_modified > gupaxx_modified
                {
                    true
                } else {
                    false
                };

                if gupaxx_more_recent_access || gupaxx_more_recent_modification {
                    info!(" App Init | Migration of gupaxx local data to replace gupax");
                    // backup gupax local data
                    let mut backup_path = self.os_data_path.to_path_buf();
                    backup_path.pop();
                    backup_path.push("gupax_v1");
                    if backup_path.exists() {
                        warn!(
                            "backup path of gupax exists, but this is a new migration. Replacing backup."
                        );
                        if let Err(e) = remove_dir_all(&backup_path) {
                            warn!("error while removing backup path: {e}")
                        }
                    }

                    if let Err(e) = copy_dir(&self.os_data_path, backup_path) {
                        warn!(
                            "Gupax local data was attempted to be backup to gupax_v1, but this error occurred: {e}"
                        );
                    }
                    // copy gupaxx local data to gupax
                    if let Err(e) = remove_dir_all(&self.os_data_path) {
                        warn!("error while removing gupax path: {e}")
                    }
                    if let Err(e) = copy_dir(gupaxx_path, &self.os_data_path) {
                        warn!(
                            "Gupaxx local data was attempted to be moved to gupax, but this error occurred: {e}"
                        );
                    }
                }
            } else {
                // gupax does not exist but gupaxx is
                // copy gupaxx local data to gupax
                info!(" App Init | Migration of gupaxx local data to gupax");
                if let Err(e) = copy_dir(gupaxx_path, &self.os_data_path) {
                    warn!(
                        "Gupaxx local data was attempted to be moved to gupax, but this error occurred: {e}"
                    );
                }
            }
        }
    }
    pub fn current_renderer(&self) -> Renderer {
        if self.state.gupax.renderer_use_glow {
            eframe::Renderer::Glow
        } else {
            eframe::Renderer::Wgpu
        }
    }
}

// A save replaces the file, so one that is not UTF-8 is moved aside.
fn default_if_not_utf8<T>(
    notices: &mut Vec<String>,
    file: &str,
    path: &PathBuf,
    get: fn(&PathBuf) -> Result<T, TomlError>,
    default: fn() -> T,
) -> Result<T, TomlError> {
    match get(path) {
        Err(TomlError::Io(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            match crate::disk::move_aside(path) {
                Ok(to) => {
                    let notice = format!(
                        "{file} could not be read: {e}\n\nIt was moved to: {}\nGupax started with the default one. To restore it, quit Gupax first.",
                        to.display()
                    );
                    warn!("{notice}");
                    notices.push(notice);
                    Ok(default())
                }
                Err(move_error) => {
                    error!("{file} | Move aside ... FAIL ... {move_error}");
                    Err(TomlError::Io(e))
                }
            }
        }
        read => read,
    }
}
//---------------------------------------------------------------------------------------------------- [Tab] Enum + Impl
// The tabs inside [App].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Display, EnumIter, Default)]
pub enum Tab {
    #[default]
    About,
    Status,
    Settings,
    Node,
    P2pool,
    Xmrig,
    #[display("Proxy")]
    XmrigProxy,
    Xvb,
}

impl Tab {
    pub fn linked_process(&self) -> Option<ProcessName> {
        match self {
            Tab::About => None,
            Tab::Status => None,
            Tab::Settings => None,
            Tab::Node => Some(ProcessName::Node),
            Tab::P2pool => Some(ProcessName::P2pool),
            Tab::Xmrig => Some(ProcessName::Xmrig),
            Tab::XmrigProxy => Some(ProcessName::XmrigProxy),
            Tab::Xvb => Some(ProcessName::Xvb),
        }
    }
    pub fn msg_default_tab(&self) -> &str {
        match self {
            Tab::About => GUPAX_TAB_ABOUT,
            Tab::Status => GUPAX_TAB_STATUS,
            Tab::Settings => GUPAX_TAB_GUPAX,
            Tab::Node => GUPAX_TAB_NODE,
            Tab::P2pool => GUPAX_TAB_P2POOL,
            Tab::Xmrig => GUPAX_TAB_XMRIG,
            Tab::XmrigProxy => GUPAX_TAB_XMRIG_PROXY,
            Tab::Xvb => GUPAX_TAB_XVB,
        }
    }
    pub fn from_process_name(process: &ProcessName) -> Self {
        match process {
            ProcessName::Node => Tab::Node,
            ProcessName::P2pool => Tab::P2pool,
            ProcessName::Xmrig => Tab::Xmrig,
            ProcessName::XmrigProxy => Tab::XmrigProxy,
            ProcessName::Xvb => Tab::Xvb,
        }
    }
    pub fn from_show_processes(processes: &[ProcessName]) -> Vec<Self> {
        // tabs that can not be hidden
        let mut tabs = vec![Self::About, Self::Status, Self::Settings];
        processes
            .iter()
            .for_each(|p| tabs.push(Tab::from_process_name(p)));
        tabs
    }
}
//---------------------------------------------------------------------------------------------------- CPU Benchmarks.
#[derive(Debug, Serialize, Deserialize)]
pub struct Benchmark {
    pub cpu: String,
    pub rank: u16,
    pub percent: f32,
    pub benchmarks: u16,
    pub average: f32,
    pub high: f32,
    pub low: f32,
}
// The click on the button or the checkbox `label` that `tree` shows.
#[cfg(test)]
pub(crate) fn click_on(tree: &egui::accesskit::TreeUpdate, label: &str) -> egui::Event {
    use egui::accesskit::Role;

    let (button, _) = (tree.nodes.iter())
        .filter(|(_, node)| matches!(node.role(), Role::Button | Role::CheckBox))
        .find(|(_, node)| node.label() == Some(label))
        .unwrap();
    click_node(*button)
}
#[cfg(test)]
pub(crate) fn click_node(target_node: egui::accesskit::NodeId) -> egui::Event {
    node_event(egui::accesskit::Action::Click, target_node)
}
#[cfg(test)]
pub(crate) fn node_event(
    action: egui::accesskit::Action,
    target_node: egui::accesskit::NodeId,
) -> egui::Event {
    use egui::accesskit::{ActionRequest, TreeId};

    egui::Event::AccessKitActionRequest(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node,
        data: None,
    })
}
#[cfg(test)]
mod test {
    use super::App;
    use crate::miscs::cmp_f64;
    use std::path::PathBuf;
    use std::time::Instant;

    #[test]
    fn an_app_in_memory_holds_no_user_file_path() {
        let app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        let files = [
            app.os_data_path,
            app.state_path,
            app.node_path,
            app.pool_path,
            app.gupax_p2pool_api_path,
        ];
        assert_eq!(files, <[PathBuf; 5]>::default());
    }

    #[test]
    fn state_file_is_kept_after_an_error_at_start() {
        use crate::disk::state::State;
        use crate::errors::{ErrorButtons, ErrorFerris};

        let dir = tempfile::tempdir().unwrap();
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state_path = dir.path().join("state.toml");
        std::fs::write(&app.state_path, "unread settings").unwrap();
        let error = "State file: unread settings";
        app.error_state
            .set(error, ErrorFerris::Error, ErrorButtons::ResetState);
        app.save_at_start();
        let saved = std::fs::read_to_string(&app.state_path).unwrap();
        assert_eq!(saved, "unread settings");
        app.error_state.reset();
        app.save_at_start();
        let saved = std::fs::read_to_string(&app.state_path).unwrap();
        assert!(State::from_str(&saved).is_ok());
    }

    #[test]
    fn list_file_that_is_not_utf8_starts_as_the_default() {
        use super::default_if_not_utf8;
        use crate::disk::node::Node;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.toml");
        std::fs::write(&path, [0xff]).unwrap();
        let mut notices = Vec::new();
        let nodes = default_if_not_utf8(&mut notices, "Node list", &path, Node::get, Node::new_vec);
        assert_eq!(nodes.unwrap(), Node::new_vec());
        let backup = dir.path().join("node.toml.bak");
        assert_eq!(std::fs::read(&backup).unwrap(), [0xff]);
        let [notice] = &notices[..] else {
            panic!("{notices:?}");
        };
        assert!(notice.contains(&backup.display().to_string()), "{notice}");
        assert!(notice.contains("quit Gupax first"), "{notice}");
    }

    #[test]
    fn list_file_that_cannot_be_read_otherwise_stays() {
        use super::default_if_not_utf8;
        use crate::disk::errors::TomlError;
        use crate::disk::node::Node;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.toml");
        std::fs::create_dir(&path).unwrap();
        let mut notices = Vec::new();
        let nodes = default_if_not_utf8(&mut notices, "Node list", &path, Node::get, Node::new_vec);
        assert!(matches!(nodes, Err(TomlError::Io(_))), "{nodes:?}");
        assert!(path.is_dir());
        assert!(notices.is_empty());
    }

    #[test]
    fn notices_follow_the_errors_of_the_start() {
        use crate::errors::{ErrorButtons, ErrorFerris};

        let notices = || vec!["State file moved".to_string()];
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.error_state
            .set("Node list: parse", ErrorFerris::Panic, ErrorButtons::Quit);
        app.notices = notices();
        app.show_start_warnings();
        assert_eq!(app.error_state.msg, "Node list: parse\n\nState file moved");
        assert_eq!(app.error_state.buttons, ErrorButtons::Quit);
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.daemon = true;
        app.notices = notices();
        app.show_start_warnings();
        assert!(!app.error_state.error);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn admin_warning_keeps_an_error_of_the_start() {
        use crate::errors::{ErrorButtons, ErrorFerris};

        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.admin = true;
        let merge = "State file: merge";
        app.error_state
            .set(merge, ErrorFerris::Error, ErrorButtons::ResetState);
        app.show_start_warnings();
        assert_eq!(app.error_state.buttons, ErrorButtons::ResetState);
        let msg = &app.error_state.msg;
        assert!(msg.starts_with(merge), "{msg}");
        assert!(msg.contains("Administrator"), "{msg}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn admin_warning_follows_the_notices() {
        use crate::errors::{ErrorButtons, ErrorFerris};

        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.admin = true;
        app.notices = vec!["State file moved".to_string()];
        app.show_start_warnings();
        assert_eq!(app.error_state.ferris, ErrorFerris::Error);
        assert_eq!(app.error_state.buttons, ErrorButtons::Okay);
        let msg = &app.error_state.msg;
        assert!(msg.starts_with("State file moved"), "{msg}");
        assert!(msg.contains("Administrator"), "{msg}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn admin_warning_keeps_the_auto_start_of_a_daemon() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.admin = true;
        app.daemon = true;
        app.show_start_warnings();
        assert!(!app.error_state.error);
    }

    #[test]
    fn state_file_is_kept_after_a_list_moved_aside_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state_path = dir.path().join("state.toml");
        std::fs::write(&app.state_path, "saved settings").unwrap();
        app.notices.push("Node list moved".to_string());
        app.save_at_start();
        let saved = std::fs::read_to_string(&app.state_path).unwrap();
        assert_eq!(saved, "saved settings");
    }

    #[test]
    fn threads_of_a_state_saved_on_another_machine_fit_this_one() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.max_threads = 8;
        for (saved, fitted) in [((32, 16), (8, 8)), ((4, 2), (8, 2))] {
            let xmrig = &mut app.state.xmrig;
            (xmrig.max_threads, xmrig.current_threads) = saved;
            app.fit_threads();
            let xmrig = &app.state.xmrig;
            assert_eq!((xmrig.max_threads, xmrig.current_threads), fitted);
        }
    }

    #[test]
    fn saved_and_current_selections_follow_their_own_lists() {
        use crate::disk::{node::Node, pool::Pool, state::State};

        let pool = |name: &str| (name.to_string(), Pool::p2pool());
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.og_pool_vec = vec![pool("A"), pool("B"), pool("C")];
        // A deleted, not saved yet.
        app.pool_vec = vec![pool("B"), pool("C")];
        let state = &mut app.state;
        state.p2pool.selected_node.index = 1;
        state.xmrig.selected_pool.index = 2;
        state.xmrig.selected_pool.name = "C".to_string();
        state.xmrig_proxy.selected_pool.name = "A".to_string();
        *app.og.lock().unwrap() = app.state.clone();
        app.follow_entries();
        let selected = |state: &State| {
            let node = &state.p2pool.selected_node;
            let xmrig = &state.xmrig.selected_pool;
            let proxy = &state.xmrig_proxy.selected_pool;
            [node, xmrig, proxy].map(|selected| (selected.index, selected.name.clone()))
        };
        let entry = |index, name: &str| (index, name.to_string());
        let node = || entry(0, &Node::new_vec()[0].0);
        let og = selected(&app.og.lock().unwrap());
        assert_eq!(og, [node(), entry(2, "C"), entry(0, "A")]);
        assert_eq!(selected(&app.state), [node(), entry(1, "C"), entry(0, "B")]);
    }

    #[test]
    fn state_saved_at_start_holds_selections_found_in_their_lists() {
        use crate::disk::{pool::Pool, state::State};

        let dir = tempfile::tempdir().unwrap();
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state_path = dir.path().join("state.toml");
        app.state.xmrig.selected_pool.name = "Removed".to_string();
        app.save_at_start();
        let saved = State::get(&app.state_path).unwrap();
        assert_eq!(saved.xmrig.selected_pool.name, Pool::new_vec()[0].0);
    }

    #[test]
    fn detect_benchmark_cpu() {
        use crate::app::Benchmark;
        let cpu = "AMD Ryzen 9 5950X 16-Core Processor";

        let benchmarks: Vec<Benchmark> = {
            let mut json: Vec<Benchmark> =
                serde_json::from_slice(include_bytes!("../../assets/cpu.json")).unwrap();
            json.sort_by(|a, b| cmp_f64(strsim::jaro(&b.cpu, cpu), strsim::jaro(&a.cpu, cpu)));
            json
        };

        assert!(benchmarks[0].cpu == "AMD Ryzen 9 5950X 16-Core Processor");
    }

    #[cfg(not(feature = "distro"))]
    #[test]
    fn missing_binaries_prompt_waits_for_the_error_on_screen() {
        use crate::errors::{ErrorButtons, ErrorFerris};

        let dir = tempfile::tempdir().unwrap();
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state.gupax.updates.ask_download_start = true;
        app.state.gupax.absolute_p2pool_path = dir.path().join("p2pool");
        let moved = "State file moved";
        app.error_state
            .set(moved, ErrorFerris::Error, ErrorButtons::Okay);
        app.ask_download_binaries();
        assert_eq!(app.error_state.msg, moved);
        app.error_state.reset();
        app.ask_download_binaries();
        let buttons = &app.error_state.buttons;
        assert!(
            matches!(buttons, ErrorButtons::WarnUpdate(_)),
            "{buttons:?}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn xmrig_outside_warning_waits_for_the_error_on_screen() {
        use crate::errors::{ErrorButtons, ErrorFerris};

        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        let moved = "State file moved";
        app.error_state
            .set(moved, ErrorFerris::Error, ErrorButtons::Okay);
        let mut scanned = false;
        app.warn_xmrig_outside(|| {
            scanned = true;
            true
        });
        assert!(!scanned);
        assert_eq!(app.error_state.msg, moved);
        app.error_state.reset();
        app.warn_xmrig_outside(|| true);
        let msg = &app.error_state.msg;
        assert!(msg.contains("outside of Gupax"), "{msg}");
        app.error_state.reset();
        app.xmrig_outside_scanned = Instant::now().checked_sub(crate::SECOND);
        app.warn_xmrig_outside(|| {
            scanned = true;
            true
        });
        assert!(!scanned);
        assert!(!app.error_state.error);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn xmrig_outside_scan_runs_once_a_second_at_most() {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.warn_xmrig_outside(|| false);
        let mut scanned = false;
        app.warn_xmrig_outside(|| {
            scanned = true;
            false
        });
        assert!(!scanned);
        app.xmrig_outside_scanned = Instant::now().checked_sub(crate::SECOND);
        app.warn_xmrig_outside(|| {
            scanned = true;
            false
        });
        assert!(scanned);
    }

    // An empty file that the auto-start takes for the binary of `name`.
    fn executable(dir: &std::path::Path, name: crate::helper::ProcessName) -> PathBuf {
        let binary = dir.join(name.binary_name());
        std::fs::write(&binary, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let rights = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&binary, rights).unwrap();
        }
        binary
    }

    #[test]
    fn p2pool_auto_starts_with_no_remote_node_selected_when_it_can_get_a_node() {
        use crate::app::submenu_enum::SubmenuP2pool;
        use crate::disk::state::AutoStart;
        use crate::helper::{ProcessName, ProcessState};
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let binary = executable(dir.path(), ProcessName::P2pool);
        let auto_start = |setup: fn(&mut App)| {
            let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
            app.state.gupax.auto.crawl = false;
            app.state.gupax.updates.notification_update = false;
            let p2pool = AutoStart::Process(ProcessName::P2pool);
            app.state.gupax.auto.enable(&p2pool, true);
            app.state.gupax.p2pool_path = binary.display().to_string();
            // The start of P2Pool fails at once.
            app.state.gupax.absolute_p2pool_path = dir.path().join("missing");
            app.state.p2pool.address = "44hintoFpuo3ugKfcqJvh5BmrsTRpnTasJmetKC4VXCt6QDtbHVuixdTtsm6Ptp7Y8haXnJ6j8Gj2dra8CKy5ewz7Vi9CYW".to_string();
            app.state.p2pool.auto_ping = false;
            app.state.p2pool.submenu = SubmenuP2pool::Simple;
            app.state.p2pool.local_node = false;
            app.state.p2pool.selected_remote_node = None;
            setup(&mut app);
            let holders = std::sync::Arc::strong_count(&app.helper);
            // Whatever runs on this machine.
            crate::inits::init_auto(&mut app, |_| false);
            let p2pool = std::sync::Arc::clone(&app.helper.lock().unwrap().p2pool);
            let start = Instant::now();
            // P2Pool starts on a thread of its own, which holds the helper until it ends.
            let started = loop {
                let starting = std::sync::Arc::strong_count(&app.helper) > holders;
                if p2pool.lock().unwrap().state != ProcessState::Dead {
                    break true;
                }
                if !starting {
                    break false;
                }
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(1));
            };
            app.crawler.lock().unwrap().crawling = false;
            started
        };
        assert!(auto_start(|app| app.state.p2pool.local_node = true));
        assert!(auto_start(
            |app| app.state.p2pool.submenu = SubmenuP2pool::Advanced
        ));
        // As the auto-crawl leaves it.
        assert!(auto_start(|app| app.crawler.lock().unwrap().crawling = true));
        assert!(!auto_start(|_| ()));
    }

    // An advanced Node bound to `api_ip`, whose start fails at once.
    fn node_bound_to(api_ip: &str, dir: &std::path::Path) -> App {
        let mut app = App::in_memory(Instant::now(), sysinfo::System::new(), vec![]);
        app.state.node.simple = false;
        app.state.node.api_ip = api_ip.to_string();
        app.state.gupax.absolute_node_path = dir.join("missing");
        // An empty data folder puts the ban list of a node start in the crate folder.
        app.os_data_path = dir.to_path_buf();
        app
    }

    fn node_started(app: &App) -> bool {
        app.node.lock().unwrap().state != crate::helper::ProcessState::Dead
    }

    #[test]
    fn node_bound_on_this_machine_or_by_other_options_starts_without_the_warning() {
        use crate::errors::NodeLaunch;

        let dir = tempfile::tempdir().unwrap();
        let setups: [fn(&mut App); 3] = [
            |app| app.state.node.api_ip = "LocalHost".to_string(),
            |app| app.state.node.simple = true,
            |app| app.state.node.arguments = "--confirm-external-bind".to_string(),
        ];
        for setup in setups {
            let mut app = node_bound_to("192.168.1.6", dir.path());
            setup(&mut app);
            app.launch_node(NodeLaunch::Start);
            assert!(!app.error_state.error);
            assert!(node_started(&app));
        }
    }

    // One pass of the error screen.
    fn error_screen(
        ctx: &egui::Context,
        app: &mut App,
        events: Vec<egui::Event>,
        key: crate::app::keys::KeyPressed,
    ) -> egui::accesskit::TreeUpdate {
        ctx.enable_accesskit();
        let states = crate::app::eframe_impl::ProcessStatesGui::new(app);
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.quit_error_panel(ui, &states, &key));
        let tree = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        tree
    }

    fn click(app: &mut App, label: &str, key: crate::app::keys::KeyPressed) {
        use crate::app::keys::KeyPressed;

        let ctx = egui::Context::default();
        let tree = error_screen(&ctx, app, Vec::new(), KeyPressed::None);
        let events = vec![super::click_on(&tree, label)];
        error_screen(&ctx, app, events, key);
    }

    #[test]
    fn acknowledged_warning_goes_on_with_the_start_it_held() {
        use crate::app::keys::KeyPressed;
        use crate::errors::NodeLaunch;

        let dir = tempfile::tempdir().unwrap();
        // [Esc] in the pass of the click leaves the answer to the click.
        for key in [KeyPressed::None, KeyPressed::Esc] {
            let mut app = node_bound_to("192.168.1.6", dir.path());
            app.launch_node(NodeLaunch::Start);
            click(&mut app, "Bind the RPC outside this machine", key);
            assert!(!app.error_state.error);
            assert!(app.state.node.confirmed_external_bind);
            assert_eq!(app.state.node.api_ip, "192.168.1.6");
            assert!(node_started(&app));
        }
    }

    #[test]
    fn acknowledged_warning_goes_on_with_the_restart_it_held() {
        use crate::app::keys::KeyPressed;
        use crate::errors::NodeLaunch;
        use crate::helper::{ProcessSignal, ProcessState};

        let dir = tempfile::tempdir().unwrap();
        let mut app = node_bound_to("192.168.1.6", dir.path());
        app.node.lock().unwrap().state = ProcessState::Alive;
        app.launch_node(NodeLaunch::Restart);
        click(
            &mut app,
            "Bind the RPC outside this machine",
            KeyPressed::None,
        );
        assert_eq!(app.node.lock().unwrap().signal, ProcessSignal::Restart);
        // Ends the thread of the restart.
        app.node.lock().unwrap().state = ProcessState::Waiting;
    }

    #[test]
    fn acknowledged_warning_of_a_left_field_starts_nothing() {
        use crate::app::keys::KeyPressed;
        use crate::errors::NodeLaunch;

        let dir = tempfile::tempdir().unwrap();
        let mut app = node_bound_to("192.168.1.6", dir.path());
        app.launch_node(NodeLaunch::None);
        click(
            &mut app,
            "Bind the RPC outside this machine",
            KeyPressed::None,
        );
        assert!(app.state.node.confirmed_external_bind);
        assert!(!node_started(&app));
    }

    #[test]
    fn cancelled_warning_binds_the_rpc_on_this_machine_without_a_start() {
        use crate::app::keys::KeyPressed;
        use crate::errors::NodeLaunch;

        let dir = tempfile::tempdir().unwrap();
        let cancels: [fn(&mut App); 2] = [
            |app| click(app, "Cancel", KeyPressed::None),
            |app| {
                error_screen(&egui::Context::default(), app, Vec::new(), KeyPressed::Esc);
            },
        ];
        for cancel in cancels {
            let mut app = node_bound_to("192.168.1.6", dir.path());
            app.launch_node(NodeLaunch::Start);
            cancel(&mut app);
            assert!(!app.error_state.error);
            assert!(!app.state.node.confirmed_external_bind);
            assert_eq!(app.state.node.api_ip, "127.0.0.1");
            assert!(!node_started(&app));
        }
    }

    #[test]
    fn acknowledged_warning_is_saved_at_once_without_the_unsaved_settings() {
        use crate::disk::state::State;

        let dir = tempfile::tempdir().unwrap();
        let mut app = node_bound_to("192.168.1.6", dir.path());
        app.state_path = dir.path().join("state.toml");
        State::save(&mut State::new(), &app.state_path).unwrap();
        app.confirm_external_bind();
        assert!(app.state.node.confirmed_external_bind);
        assert!(app.og.lock().unwrap().node.confirmed_external_bind);
        let saved = State::get(&app.state_path).unwrap();
        assert!(saved.node.confirmed_external_bind);
        assert_eq!(saved.node.api_ip, "127.0.0.1");
    }

    #[test]
    fn auto_start_of_a_node_bound_outside_this_machine_waits_for_the_warning() {
        use crate::disk::state::AutoStart;
        use crate::errors::{ErrorButtons, NodeLaunch};
        use crate::helper::ProcessName;

        let dir = tempfile::tempdir().unwrap();
        let binary = executable(dir.path(), ProcessName::Node);
        for confirmed in [false, true] {
            let mut app = node_bound_to("192.168.1.6", dir.path());
            app.state.gupax.auto.crawl = false;
            app.state.gupax.updates.notification_update = false;
            app.state
                .gupax
                .auto
                .enable(&AutoStart::Process(ProcessName::Node), true);
            app.state.gupax.node_path = binary.display().to_string();
            app.state.node.confirmed_external_bind = confirmed;
            crate::inits::init_auto(&mut app, |_| false);
            let warning = ErrorButtons::ConfirmExternalBind(NodeLaunch::Start);
            assert_eq!(app.error_state.buttons == warning, !confirmed);
            assert_eq!(node_started(&app), confirmed);
        }
    }

    #[test]
    fn daemon_starts_a_node_bound_outside_this_machine_only_once_acknowledged() {
        use crate::errors::NodeLaunch;

        let dir = tempfile::tempdir().unwrap();
        for confirmed in [false, true] {
            let mut app = node_bound_to("192.168.1.6", dir.path());
            app.daemon = true;
            app.state.node.confirmed_external_bind = confirmed;
            app.launch_node(NodeLaunch::Start);
            assert!(!app.error_state.error);
            assert_eq!(node_started(&app), confirmed);
        }
    }

    #[test]
    fn warning_held_by_a_start_in_the_tray_shows_the_window() {
        use crate::app::WindowState;
        use crate::errors::NodeLaunch;

        let dir = tempfile::tempdir().unwrap();
        for confirmed in [false, true] {
            let mut app = node_bound_to("192.168.1.6", dir.path());
            app.window_state = WindowState::StartingInTray;
            app.start_in_tray_flag = true;
            app.state.node.confirmed_external_bind = confirmed;
            app.launch_node(NodeLaunch::Start);
            assert_eq!(app.window_state == WindowState::Visible, !confirmed);
            assert_eq!(app.start_in_tray_flag, confirmed);
        }
    }
}
