use derive_more::Display;
use rand::{RngExt, distr::Alphanumeric, rng};
use strum::{EnumCount, EnumIter, IntoEnumIterator};

use super::*;
use crate::{
    app::{
        BackupNodes,
        submenu_enum::{SubmenuGupax, SubmenuP2pool, SubmenuStatus},
    },
    components::node::RemoteNode,
    disk::status::*,
    helper::{
        Helper, ProcessName,
        crawler::CrawlerRequirements,
        node::ImgNode,
        p2pool::{ImgP2pool, stratum_port_of},
        payout_sync::subaddress_ok,
        xrig::xmrig_proxy::ImgProxy,
        xvb::algorithm::{AlgoConfig, ManualDonationLevel, ManualDonationMetric, XvbModeChoice},
        xvb::nodes::Pool,
    },
};
//---------------------------------------------------------------------------------------------------- [State] Impl
impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub fn new() -> Self {
        let max_threads = benri::threads!() as u16;
        let current_threads = if max_threads == 1 { 1 } else { max_threads / 2 };
        Self {
            status: Status::default(),
            gupax: Gupax::default(),
            p2pool: P2pool::default(),
            xmrig: Xmrig::with_threads(max_threads, current_threads),
            xvb: Xvb::default(),
            xmrig_proxy: XmrigProxy::default(),
            node: Node::default(),
            version: Arc::new(Mutex::new(Version::default())),
        }
    }

    pub fn update_absolute_path(&mut self) -> Result<(), TomlError> {
        self.gupax.absolute_p2pool_path = into_absolute_path(self.gupax.p2pool_path.clone())?;
        self.gupax.absolute_xmrig_path = into_absolute_path(self.gupax.xmrig_path.clone())?;
        self.gupax.absolute_xp_path = into_absolute_path(self.gupax.xmrig_proxy_path.clone())?;
        self.gupax.absolute_node_path = into_absolute_path(self.gupax.node_path.clone())?;
        Ok(())
    }

    // Convert [&str] to [State]
    pub fn from_str(string: &str) -> Result<Self, TomlError> {
        match toml::de::from_str(string) {
            Ok(state) => {
                info!("State | Parse ... OK");
                print_dash(string);
                Ok(state)
            }
            Err(err) => {
                warn!("State | String -> State ... FAIL ... {err}");
                Err(TomlError::Deserialize(err))
            }
        }
    }

    // Convert [State] to [String]
    pub fn to_string(&self) -> Result<String, TomlError> {
        match toml::ser::to_string(&self.without_latency()) {
            Ok(s) => Ok(s),
            Err(e) => {
                error!("State | Couldn't serialize default file: {e}");
                Err(TomlError::Serialize(e))
            }
        }
    }

    // the latency of the selected remote node needs to be 0 because it won't be an up to date information at next restart
    fn without_latency(&self) -> Self {
        let mut state = self.clone();
        if let Some(node) = &mut state.p2pool.selected_remote_node {
            node.ms = 0;
        }
        state
    }

    // Combination of multiple functions:
    //   1. Attempt to read file from path into [String]
    //      |_ Create a default file if not found
    //   2. Deserialize [String] into a proper [Struct]
    //      |_ Attempt to merge if deserialization fails
    pub fn get(path: &PathBuf) -> Result<Self, TomlError> {
        // Read
        let string = read_or_create(File::State, path, Self::create_new)?;
        // Deserialize, attempt merge if failed
        match Self::from_str(&string) {
            Ok(s) => Ok(s),
            Err(_) => {
                warn!("State | Attempting merge...");
                match Self::merge(&string) {
                    Ok(mut new) => {
                        Self::save(&mut new, path)?;
                        Ok(new)
                    }
                    Err(e) => Err(e),
                }
            }
        }
        .and_then(|mut state| {
            // The Gupax folder can have moved since the state was saved.
            state.update_absolute_path()?;
            Ok(state)
        })
    }
    // To migrate from <v2 to v2, we need to get the version of
    // the current state without generating a new state if it failed
    // to serialize
    pub fn get_major_version(path: &PathBuf) -> Result<u8, TomlError> {
        let file = File::State;
        Ok(Self::from_str(&read_to_string(file, path)?)?
            .version
            .lock()
            .unwrap()
            .gupax
            .clone()
            .chars()
            .nth(1)
            .unwrap_or_default()
            .to_string()
            .parse::<u8>()
            .unwrap_or_default())
    }

    // Completely overwrite current [state.toml]
    // with a new default version, and return [Self].
    pub fn create_new(path: &PathBuf) -> Result<Self, TomlError> {
        info!("State | Creating new default...");
        let new = Self::new();
        let string = Self::to_string(&new)?;
        fs::write(path, string)?;
        info!("State | Write ... OK");
        Ok(new)
    }

    // Save [State] onto disk file [gupax.toml]
    pub fn save(&mut self, path: &PathBuf) -> Result<(), TomlError> {
        info!("State | Saving to disk...");
        self.update_absolute_path()?;
        let string = match toml::ser::to_string(&self.without_latency()) {
            Ok(string) => {
                info!("State | Parse ... OK");
                print_dash(&string);
                string
            }
            Err(err) => {
                error!("State | Couldn't parse TOML into string ... FAIL");
                return Err(TomlError::Serialize(err));
            }
        };
        match fs::write(path, string) {
            Ok(_) => {
                info!("State | Save ... OK");
                Ok(())
            }
            Err(err) => {
                error!("State | Couldn't overwrite TOML file ... FAIL");
                Err(TomlError::Io(err))
            }
        }
    }
    // Take [String] as input, merge it with whatever the current [default] is,
    // leaving behind old keys+values and updating [default] with old valid ones.
    pub fn merge(old: &str) -> Result<Self, TomlError> {
        let default = toml::ser::to_string(&Self::new()).unwrap();
        let new: Self = match Figment::from(Toml::string(&default))
            .merge(Toml::string(old))
            .extract()
        {
            Ok(new) => {
                info!("State | TOML merge ... OK");
                new
            }
            Err(err) => {
                error!("State | Couldn't merge default + old TOML");
                return Err(TomlError::Merge(err));
            }
        };
        Ok(new)
    }
}
//---------------------------------------------------------------------------------------------------- [State] Struct
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct State {
    pub status: Status,
    pub gupax: Gupax,
    pub p2pool: P2pool,
    pub xmrig: Xmrig,
    pub xmrig_proxy: XmrigProxy,
    pub xvb: Xvb,
    pub node: Node,
    pub version: Arc<Mutex<Version>>,
}

#[derive(Clone, PartialEq, Debug, Deserialize, Serialize)]
pub struct Status {
    pub submenu: SubmenuStatus,
    pub payout_view: PayoutView,
    pub monero_enabled: bool,
    pub manual_hash: bool,
    pub hashrate: f64,
    pub hash_metric: Hash,
}

#[derive(Clone, PartialEq, Debug, Deserialize, Serialize)]
pub struct Gupax {
    pub submenu: SubmenuGupax,
    pub auto: AutoEnabled,
    pub p2pool_path: String,
    pub node_path: String,
    pub xmrig_path: String,
    pub xmrig_proxy_path: String,
    pub absolute_p2pool_path: PathBuf,
    pub absolute_node_path: PathBuf,
    pub absolute_xmrig_path: PathBuf,
    pub absolute_xp_path: PathBuf,
    pub selected_width: u16,
    pub selected_height: u16,
    pub selected_scale: f32,
    pub tab: Tab,
    pub ratio: Ratio,
    pub show_processes: Vec<ProcessName>,
    pub notifications: Vec<Notification>,
    pub theme: GupaxTheme,
    pub renderer_use_glow: bool,
    pub updates: UpdateSettings,
    #[serde(default)]
    pub asked_close_to_tray: bool,
    #[serde(default)]
    pub notified_hidden_to_tray: bool,
}

impl Gupax {
    pub fn path_by_name(&self, name: &str) -> &Path {
        match name {
            "p2pool" => &self.absolute_p2pool_path,
            "xmrig" => &self.absolute_xmrig_path,
            "xmrig-proxy" => &self.absolute_xp_path,
            "monerod" => &self.absolute_node_path,
            _ => panic!("unrecognized name"),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Deserialize, Serialize)]
pub struct UpdateSettings {
    pub gupax_version: String,
    pub gupax_source: String,
    pub node_version: String,
    pub node_source: String,
    pub p2pool_version: String,
    pub p2pool_source: String,
    pub xmrig_version: String,
    pub xmrig_source: String,
    pub proxy_version: String,
    pub proxy_source: String,
    pub ask_download_start: bool,
    pub notification_update: bool,
    pub automatic_update: bool,
    pub automatic_restart: bool,
    pub beta: bool,
}

impl UpdateSettings {
    pub fn selected_version_by_name(&self, name: &str) -> &str {
        match name {
            "gupax" => &self.gupax_version,
            "p2pool" => &self.p2pool_version,
            "xmrig" => &self.xmrig_version,
            "xmrig-proxy" => &self.proxy_version,
            "monerod" => &self.node_version,
            _ => panic!("unrecognized name"),
        }
    }
    #[cfg(not(feature = "distro"))]
    pub fn selected_version_by_name_mut(&mut self, name: &str) -> &mut String {
        match name {
            "gupax" => &mut self.gupax_version,
            "p2pool" => &mut self.p2pool_version,
            "xmrig" => &mut self.xmrig_version,
            "xmrig-proxy" => &mut self.proxy_version,
            "monerod" => &mut self.node_version,
            _ => panic!("unrecognized name"),
        }
    }
    pub fn source_by_name(&self, name: &str) -> &str {
        match name {
            "gupax" => &self.gupax_source,
            "p2pool" => &self.p2pool_source,
            "xmrig" => &self.xmrig_source,
            "xmrig-proxy" => &self.proxy_source,
            "monerod" => &self.node_source,
            _ => panic!("unrecognized name"),
        }
    }
    #[cfg(not(feature = "distro"))]
    pub fn source_by_name_mut(&mut self, name: &str) -> &mut String {
        match name {
            "gupax" => &mut self.gupax_source,
            "p2pool" => &mut self.p2pool_source,
            "xmrig" => &mut self.xmrig_source,
            "xmrig-proxy" => &mut self.proxy_source,
            "monerod" => &mut self.node_source,
            _ => panic!("unrecognized name"),
        }
    }
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            gupax_version: "v2.0.0".to_owned(),
            gupax_source: "github.com/gupax-io/gupax".to_owned(),
            node_version: "v0.18.4.5".to_owned(),
            node_source: "github.com/monero-project/monero".to_owned(),
            p2pool_version: "v4.14".to_owned(),
            p2pool_source: "github.com/SChernykh/p2pool".to_owned(),
            xmrig_version: "v6.25.0".to_owned(),
            xmrig_source: "github.com/xmrig/xmrig".to_owned(),
            proxy_version: "v6.24.0".to_owned(),
            proxy_source: "github.com/xmrig/xmrig-proxy".to_owned(),
            ask_download_start: true,
            notification_update: true,
            automatic_update: false,
            automatic_restart: false,
            beta: false,
        }
    }
}

#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Debug)]
pub enum GupaxTheme {
    // Dark theme of Gupax, default to give the app a style recognizable
    #[default]
    Dark,
    Light,
    // Theme given by the system
    System,
}

impl GupaxTheme {
    pub fn helper(&self) -> &str {
        match self {
            GupaxTheme::Dark => Self::HELPER_DARK,
            GupaxTheme::Light => Self::HELPER_LIGHT,
            GupaxTheme::System => Self::HELPER_SYSTEM,
        }
    }
    const HELPER_DARK: &str = "Dark theme of Gupax";
    const HELPER_LIGHT: &str = "Light theme of Gupax";
    const HELPER_SYSTEM: &str =
        "Theme of the System\nIf the system theme is not detected, the dark theme will be used";
}

#[derive(
    Clone, PartialEq, Debug, Deserialize, Serialize, EnumIter, PartialOrd, Display, Ord, Eq,
)]
pub enum Notification {
    // A new payout occurred
    Payout,
    // Gupax found a share on p2pool for the first time
    #[display("First P2Pool Share")]
    FirstP2poolShare,
    // A service is not in the green state anymore without a user intervention
    #[display("Failed Service")]
    FailedService,
    // miner is disconnected from proxy
    #[display("Disconnected Miner")]
    DisconnectedMiner,
}

impl Notification {
    pub fn help_msg(&self) -> &str {
        match self {
            Notification::Payout => {
                "Send a notification when you receive a payout.\nA payout occurs when you have one share or more in the current PPLNS window (current shares) and your P2Pool sidechain finds a block"
            }
            Notification::FirstP2poolShare => {
                "Send a notification when Gupax finds a share for the first time since P2Pool has been started."
            }
            Notification::FailedService => {
                "Send a notification when one of the running service start to fail without the user intervention"
            }
            Notification::DisconnectedMiner => {
                "Send a notification when one of the miner connected to the proxy does not send new hash"
            }
        }
    }
}

#[derive(Clone, PartialEq, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AutoEnabled {
    pub update: bool,
    pub crawl: bool,
    pub ask_before_quit: bool,
    pub save_before_quit: bool,
    pub hide_to_tray: bool,
    pub start_with_tray: bool,
    pub processes: Vec<ProcessName>,
}
impl AutoEnabled {
    pub fn enable(&mut self, auto: &AutoStart, enable: bool) {
        match auto {
            AutoStart::Update => self.update = enable,
            AutoStart::Crawl => self.crawl = enable,
            AutoStart::AskBeforeQuit => self.ask_before_quit = enable,
            AutoStart::SaveBeforequit => self.save_before_quit = enable,
            AutoStart::HideToTray => self.hide_to_tray = enable,
            AutoStart::StartWithTray => self.start_with_tray = enable,
            AutoStart::Process(p) => {
                let processes = &mut self.processes;
                if !processes.iter().any(|a| a == p) && enable {
                    self.processes.push(*p);
                } else if let Some(i) = processes.iter().position(|a| a == p)
                    && !enable
                {
                    processes.remove(i);
                }
            }
        }
    }
    pub fn is_enabled(&self, auto: &AutoStart) -> bool {
        match auto {
            AutoStart::Update => self.update,
            AutoStart::Crawl => self.crawl,
            AutoStart::AskBeforeQuit => self.ask_before_quit,
            AutoStart::SaveBeforequit => self.save_before_quit,
            AutoStart::HideToTray => self.hide_to_tray,
            AutoStart::StartWithTray => self.start_with_tray,
            AutoStart::Process(p) => self.processes.iter().any(|a| a == p),
        }
    }
}
#[derive(PartialEq, strum::Display, EnumCount, EnumIter)]
pub enum AutoStart {
    #[strum(to_string = "Auto-Update")]
    Update,
    #[strum(to_string = "Crawler")]
    Crawl,
    #[strum(to_string = "Confirm quit")]
    AskBeforeQuit,
    #[strum(to_string = "Save on exit")]
    SaveBeforequit,
    #[strum(to_string = "Close to tray")]
    HideToTray,
    #[strum(to_string = "Start with Tray")]
    StartWithTray,
    #[strum(to_string = "Auto-{0}")]
    Process(ProcessName),
}
impl AutoStart {
    pub const fn help_msg(&self) -> &str {
        match self {
            AutoStart::Update => GUPAX_AUTO_UPDATE,
            AutoStart::Crawl => GUPAX_AUTO_CRAWL,
            AutoStart::AskBeforeQuit => GUPAX_ASK_BEFORE_QUIT,
            AutoStart::SaveBeforequit => GUPAX_SAVE_BEFORE_QUIT,
            AutoStart::HideToTray => GUPAX_HIDE_TO_TRAY,
            AutoStart::StartWithTray => GUPAX_START_WITH_TRAY,
            AutoStart::Process(p) => p.msg_auto_help(),
        }
    }
    // todo: generate as const with all process in middle ?
    // Would necessities unstable feature https://github.com/rust-lang/rust/issues/87575
    pub const ALL: &[AutoStart] = &[
        AutoStart::Update,
        AutoStart::Crawl,
        AutoStart::Process(ProcessName::Node),
        AutoStart::Process(ProcessName::P2pool),
        AutoStart::Process(ProcessName::Xmrig),
        AutoStart::Process(ProcessName::XmrigProxy),
        AutoStart::Process(ProcessName::Xvb),
        AutoStart::AskBeforeQuit,
        AutoStart::SaveBeforequit,
        AutoStart::HideToTray,
        AutoStart::StartWithTray,
    ];
    // non const:
    // let mut autos = AutoStart::iter().collect::<Vec<_>>();
    // // remove ProcessName default
    // autos.remove(AutoStart::COUNT - 1);
    // // insert ProcessName before AskBeforeQuit
    // let before_quit_index = autos
    //     .iter()
    //     .position(|a| *a == AutoStart::AskBeforeQuit)
    //     .expect("Before quit should be in iter");
    // ProcessName::iter()
    //     .rev()
    //     .for_each(|p| autos.insert(before_quit_index, AutoStart::Process(p)));
    // autos
}
/// Some value must be String because they are used directly in editable fields in the UI
#[derive(Clone, Eq, PartialEq, Debug, Deserialize, Serialize)]
pub struct P2pool {
    pub submenu: SubmenuP2pool,
    pub local_node: bool,
    pub chain: P2poolChain,
    pub auto_ping: bool,
    pub backup_host: bool,
    pub out_peers: u16,
    pub in_peers: u16,
    pub log_level: u16,
    pub selected_remote_node: Option<RemoteNode>,
    pub arguments: String,
    pub address: String,
    #[serde(default)]
    pub subaddress: String,
    pub name: String,
    pub ip: String,
    pub rpc: String,
    pub zmq: String,
    #[serde(deserialize_with = "stratum_port_or_default")]
    pub stratum_port: u16,
    pub selected_node: SelectedPoolNode,
    pub prefer_local_node: bool,
    pub console_height: u32,
    pub crawl_settings: CrawlerRequirements,
    #[serde(default)]
    pub observers: Vec<Observer>,
    // [arguments] with those of their --params-file.
    #[serde(skip)]
    pub read_arguments: Option<Vec<String>>,
}

// A state file can hold port 0, which P2Pool rejects.
fn stratum_port_or_default<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u16, D::Error> {
    let port = u16::deserialize(deserializer)?;
    Ok(if port == 0 { P2POOL_PORT_DEFAULT } else { port })
}

// compatible for P2Pool and Xmrig/Proxy
#[derive(Clone, Eq, PartialEq, Debug, Deserialize, Serialize)]
pub struct SelectedPoolNode {
    pub index: usize,
    pub name: String,
    pub ip: String,
    pub rpc: String,
    pub zmq_rig: String,
}

#[derive(Clone, Eq, PartialEq, Debug, Deserialize, Serialize)]
pub struct Node {
    pub simple: bool,
    pub api_ip: String,
    pub api_port: String,
    pub out_peers: u16,
    pub in_peers: u16,
    #[serde(deserialize_with = "node_log_level")]
    pub log_level: u16,
    pub arguments: String,
    pub zmq_ip: String,
    pub zmq_port: String,
    pub pruned: bool,
    pub dns_blocklist: bool,
    pub ban_list: bool,
    pub disable_dns_checkpoint: bool,
    pub path_db: String,
    pub full_memory: bool,
    pub console_height: u32,
    // Asked once, for any RPC bind address outside this machine.
    #[serde(default)]
    pub confirmed_external_bind: bool,
}

// monerod keeps its default level, 0, for a level above its highest.
fn node_log_level<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    let level = u16::deserialize(deserializer)?;
    Ok(if level > NODE_LOG_LEVEL_MAX { 0 } else { level })
}

impl Default for Node {
    fn default() -> Self {
        Self {
            simple: true,
            api_ip: String::from("127.0.0.1"),
            api_port: 18081.to_string(),
            out_peers: 8,
            in_peers: 16,
            log_level: 0,
            arguments: String::new(),
            zmq_ip: String::from("127.0.0.1"),
            zmq_port: 18083.to_string(),
            pruned: true,
            dns_blocklist: true,
            ban_list: true,
            disable_dns_checkpoint: true,
            path_db: String::new(),
            full_memory: false,
            console_height: APP_DEFAULT_CONSOLE_HEIGHT,
            confirmed_external_bind: false,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug, Deserialize, Serialize)]
pub struct Xmrig {
    pub simple: bool,
    pub pause: u16,
    pub simple_rig: String,
    pub arguments: String,
    pub tls: bool,
    pub keepalive: bool,
    pub max_threads: u16,
    pub current_threads: u16,
    pub address: String,
    pub api_ip: String,
    pub api_port: String,
    pub name: String,
    pub rig: String,
    pub ip: String,
    pub port: String,
    pub selected_pool: SelectedPoolNode,
    pub token: String,
    pub console_height: u32,
}

// present for future.
#[derive(Clone, Deserialize, Serialize, Debug, PartialEq)]
pub struct XmrigProxy {
    pub simple: bool,
    pub arguments: String,
    pub simple_rig: String,
    pub tls: bool,
    pub keepalive: bool,
    pub address: String,
    pub name: String,
    pub rig: String,
    pub ip: String,
    pub port: String,
    pub api_ip: String,
    pub api_port: String,
    pub p2pool_ip: String,
    pub p2pool_port: String,
    pub selected_pool: SelectedPoolNode,
    pub token: String,
    pub redirect_local_xmrig: bool,
    pub console_height: u32,
}

impl Gupax {
    pub fn path_binary(&mut self, process: &BundledProcess) -> &mut String {
        match process {
            BundledProcess::Node => &mut self.node_path,
            BundledProcess::P2Pool => &mut self.p2pool_path,
            BundledProcess::Xmrig => &mut self.xmrig_path,
            BundledProcess::XmrigProxy => &mut self.xmrig_proxy_path,
        }
    }
}

// do not include process that are from Gupax
#[derive(EnumIter)]
pub enum BundledProcess {
    Node,
    P2Pool,
    Xmrig,
    XmrigProxy,
}
impl BundledProcess {
    pub fn process_name(&self) -> ProcessName {
        match self {
            BundledProcess::Node => ProcessName::Node,
            BundledProcess::P2Pool => ProcessName::P2pool,
            BundledProcess::Xmrig => ProcessName::Xmrig,
            BundledProcess::XmrigProxy => ProcessName::XmrigProxy,
        }
    }
}

impl Default for XmrigProxy {
    fn default() -> Self {
        XmrigProxy {
            simple: true,
            arguments: Default::default(),
            token: rng()
                .sample_iter(Alphanumeric)
                .take(16)
                .map(char::from)
                .collect(),
            redirect_local_xmrig: true,
            address: String::with_capacity(96),
            name: "Local P2Pool".to_string(),
            rig: GUPAX_VERSION_UNDERSCORE.to_string(),
            simple_rig: String::with_capacity(30),
            ip: "0.0.0.0".to_string(),
            port: "3355".to_string(),
            p2pool_ip: "localhost".to_string(),
            p2pool_port: "3333".to_string(),
            selected_pool: SelectedPoolNode {
                index: 0,
                name: "Local P2Pool".to_string(),
                ip: "localhost".to_string(),
                rpc: "3333".to_string(),
                zmq_rig: GUPAX_VERSION_UNDERSCORE.to_string(),
            },
            api_ip: "localhost".to_string(),
            api_port: "18089".to_string(),
            tls: false,
            keepalive: false,
            console_height: APP_DEFAULT_CONSOLE_HEIGHT,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Deserialize, Serialize)]
pub struct Xvb {
    pub simple: bool,
    pub simple_hero_mode: bool,
    pub mode: XvbModeChoice,
    pub manual_xvb_donation_metric: ManualDonationMetric,
    pub manual_p2pool_donation_metric: ManualDonationMetric,
    pub manual_xvb_slider_amount: f32,
    pub manual_p2pool_slider_amount: f32,
    pub manual_donation_level: ManualDonationLevel,
    pub manual_timeframe_minutes: u32,
    pub console_height: u32,
    pub algo_config: AlgoConfig,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Version {
    pub gupax: String,
}

//---------------------------------------------------------------------------------------------------- [State] Defaults
impl Default for AutoEnabled {
    fn default() -> Self {
        Self {
            update: false,
            crawl: true,
            ask_before_quit: true,
            save_before_quit: true,
            hide_to_tray: false,
            start_with_tray: true,
            processes: Vec::new(),
        }
    }
}
impl Default for Status {
    fn default() -> Self {
        Self {
            submenu: SubmenuStatus::default(),
            payout_view: PayoutView::default(),
            monero_enabled: false,
            manual_hash: false,
            hashrate: 1.0,
            hash_metric: Hash::default(),
        }
    }
}

impl Default for Gupax {
    fn default() -> Self {
        Self {
            submenu: SubmenuGupax::Simple,
            auto: AutoEnabled::default(),
            p2pool_path: DEFAULT_P2POOL_PATH.to_string(),
            xmrig_path: DEFAULT_XMRIG_PATH.to_string(),
            node_path: DEFAULT_NODE_PATH.to_string(),
            xmrig_proxy_path: DEFAULT_XMRIG_PROXY_PATH.to_string(),
            absolute_p2pool_path: into_absolute_path(DEFAULT_P2POOL_PATH.to_string()).unwrap(),
            absolute_xmrig_path: into_absolute_path(DEFAULT_XMRIG_PATH.to_string()).unwrap(),
            absolute_xp_path: into_absolute_path(DEFAULT_XMRIG_PROXY_PATH.to_string()).unwrap(),
            absolute_node_path: into_absolute_path(DEFAULT_NODE_PATH.to_string()).unwrap(),
            selected_width: APP_DEFAULT_WIDTH as u16,
            selected_height: APP_DEFAULT_HEIGHT as u16,
            selected_scale: APP_DEFAULT_SCALE,
            ratio: Ratio::Width,
            tab: Tab::Xvb,
            // show minimal services that are required to mine on p2pool, to remove complexity to new users
            show_processes: vec![ProcessName::P2pool, ProcessName::Xmrig],
            notifications: Notification::iter().collect(),
            theme: GupaxTheme::default(),
            renderer_use_glow: false,
            updates: UpdateSettings::default(),
            asked_close_to_tray: false,
            notified_hidden_to_tray: false,
        }
    }
}

impl Default for P2pool {
    fn default() -> Self {
        Self {
            submenu: SubmenuP2pool::default(),
            local_node: false,
            chain: P2poolChain::Nano,
            auto_ping: true,
            backup_host: true,
            out_peers: 10,
            in_peers: 10,
            log_level: 3,
            selected_remote_node: None,
            arguments: String::new(),
            address: String::with_capacity(96),
            subaddress: String::new(),
            name: "Local Monero Node".to_string(),
            ip: "localhost".to_string(),
            rpc: "18081".to_string(),
            zmq: "18083".to_string(),
            stratum_port: P2POOL_PORT_DEFAULT,
            selected_node: SelectedPoolNode {
                index: 0,
                name: "Local Monero Node".to_string(),
                ip: "localhost".to_string(),
                rpc: "18081".to_string(),
                zmq_rig: "18083".to_string(),
            },
            prefer_local_node: true,
            console_height: APP_DEFAULT_CONSOLE_HEIGHT,
            crawl_settings: CrawlerRequirements::default(),
            observers: Vec::new(),
            read_arguments: None,
        }
    }
}

#[derive(
    Clone, Eq, PartialEq, Debug, Deserialize, Serialize, Display, Default, EnumIter, EnumCount,
)]
pub enum P2poolChain {
    #[default]
    Nano,
    Mini,
    Main,
}

impl P2poolChain {
    pub fn public_observer(&self) -> &'static str {
        match self {
            P2poolChain::Nano => "https://nano.p2pool.observer",
            P2poolChain::Mini => "https://mini.p2pool.observer",
            P2poolChain::Main => "https://p2pool.observer",
        }
    }
}

// P2Pool observer of a chain, which lists the payouts of an address.
#[derive(Clone, Eq, PartialEq, Debug, Default, Deserialize, Serialize)]
pub struct Observer {
    pub chain: Option<P2poolChain>,
    pub url: String,
}

impl TryFrom<String> for P2poolChain {
    type Error = ();
    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "Nano" | "nano" | "NANO" => Ok(P2poolChain::Nano),
            "Mini" | "mini" | "MINI" => Ok(P2poolChain::Mini),
            "Main" | "main" | "MAIN" => Ok(P2poolChain::Main),
            _ => Err(()),
        }
    }
}

impl Xmrig {
    fn with_threads(max_threads: u16, current_threads: u16) -> Self {
        let xmrig = Self::default();
        Self {
            max_threads,
            current_threads,
            ..xmrig
        }
    }
}
impl Default for Xmrig {
    fn default() -> Self {
        Self {
            simple: true,
            pause: 0,
            simple_rig: String::with_capacity(30),
            arguments: String::with_capacity(300),
            address: String::with_capacity(96),
            name: "Local P2Pool".to_string(),
            rig: GUPAX_VERSION_UNDERSCORE.to_string(),
            ip: "localhost".to_string(),
            port: "3333".to_string(),
            api_ip: "localhost".to_string(),
            api_port: XMRIG_API_PORT_DEFAULT.to_string(),
            tls: false,
            keepalive: false,
            current_threads: 1,
            max_threads: 1,
            selected_pool: SelectedPoolNode {
                index: 0,
                name: "Local P2Pool".to_string(),
                ip: "localhost".to_string(),
                rpc: "3333".to_string(),
                zmq_rig: GUPAX_VERSION_UNDERSCORE.to_string(),
            },
            token: rng()
                .sample_iter(Alphanumeric)
                .take(16)
                .map(char::from)
                .collect(),
            console_height: APP_DEFAULT_CONSOLE_HEIGHT,
        }
    }
}

impl Default for Xvb {
    fn default() -> Self {
        Self {
            simple: true,
            simple_hero_mode: Default::default(),
            mode: Default::default(),
            manual_donation_level: Default::default(),
            manual_xvb_donation_metric: Default::default(),
            manual_p2pool_donation_metric: Default::default(),
            manual_timeframe_minutes: 5,
            algo_config: AlgoConfig::default(),
            console_height: APP_DEFAULT_CONSOLE_HEIGHT,
            manual_xvb_slider_amount: 0.0,
            manual_p2pool_slider_amount: 0.0,
        }
    }
}

impl Default for Version {
    fn default() -> Self {
        Self {
            gupax: GUPAX_VERSION.to_string(),
        }
    }
}

// Get the process for the state
impl Node {
    pub const fn process_name() -> ProcessName {
        ProcessName::Node
    }
    pub fn start_options(&self, mode: StartOptionsMode) -> String {
        Helper::build_node_args(self, mode).join(" ")
    }
    pub fn unconfirmed_external_bind(&self) -> bool {
        let advanced = !self.simple && self.arguments.is_empty();
        advanced
            && !self.confirmed_external_bind
            && crate::helper::node::external_bind(&self.api_ip)
    }
    /// Return rpc port, zmq port from state
    pub fn ports(&self) -> (u16, u16) {
        let mut zmq_port = NODE_ZMQ_PORT_DEFAULT;
        let mut rpc_port;
        if self.simple {
            zmq_port = NODE_ZMQ_PORT_DEFAULT;
            rpc_port = NODE_RPC_PORT_DEFAULT;
        } else if !self.arguments.is_empty() {
            // monerod listens on the RPC port of its network when --rpc-bind-port is missing.
            let network_rpc_port = (self.arguments.split_whitespace())
                .find_map(|arg| match arg {
                    "--testnet" => Some(28081),
                    "--stagenet" => Some(38081),
                    _ => None,
                })
                .unwrap_or(NODE_RPC_PORT_DEFAULT);
            rpc_port = network_rpc_port;
            for (option, arg) in option_values(&self.arguments) {
                match option {
                    // monerod publishes on each --zmq-pub, and an ipc:// one has no port.
                    "--zmq-pub" => {
                        if let Some(Ok(port)) = arg.split(":").last().map(str::parse) {
                            zmq_port = port;
                        }
                    }
                    "--rpc-bind-port" => rpc_port = arg.parse().unwrap_or(network_rpc_port),
                    _ => (),
                }
            }
        } else {
            zmq_port = if self.zmq_port.is_empty() {
                NODE_ZMQ_PORT_DEFAULT
            } else {
                self.zmq_port.parse().unwrap_or(NODE_ZMQ_PORT_DEFAULT)
            };
            rpc_port = if self.api_port.is_empty() {
                NODE_RPC_PORT_DEFAULT
            } else {
                self.api_port.parse().unwrap_or(NODE_RPC_PORT_DEFAULT)
            };
        }
        (rpc_port, zmq_port)
    }
    /// get the ports that the node process is currently using or that it will use if started with current settings
    pub fn current_ports(&self, alive: bool, img_node: &ImgNode) -> (u16, u16) {
        if alive {
            (img_node.rpc_port, img_node.zmq_port)
        } else {
            self.ports()
        }
    }
}
impl P2pool {
    pub const fn process_name() -> ProcessName {
        ProcessName::P2pool
    }
    // A local node, or the node set in the advanced mode, takes the place of a remote node.
    pub fn lacks_remote_node(&self) -> bool {
        !self.local_node
            && self.selected_remote_node.is_none()
            && self.submenu != SubmenuP2pool::Advanced
    }
    // A subaddress the advanced settings would give P2Pool, but not a valid one.
    pub fn subaddress_given_wrong(&self) -> bool {
        self.submenu == SubmenuP2pool::Advanced
            && self.arguments.is_empty()
            && !self.subaddress.is_empty()
            && !subaddress_ok(&self.subaddress)
    }
    // The advanced mode sets its node itself.
    pub fn uses_local_node(&self) -> bool {
        self.local_node && self.submenu != SubmenuP2pool::Advanced
    }
    pub fn start_options(
        &self,
        path: &Path,
        backup_nodes: &BackupNodes,
        mode: StartOptionsMode,
        local_node_zmq_port: u16,
        local_node_rpc_port: u16,
    ) -> String {
        Helper::build_p2pool_args(
            self,
            path,
            &backup_nodes.lock().unwrap(),
            false,
            local_node_zmq_port,
            local_node_rpc_port,
            mode,
        )
        .join(" ")
    }
    pub fn with_params_file(&self, p2pool_path: &Path) -> Self {
        let args: Vec<String> = self
            .arguments
            .split_whitespace()
            .map(String::from)
            .collect();
        let dir = p2pool_path.parent().unwrap_or(p2pool_path);
        // Simple mode ignores [arguments].
        let advanced = self.submenu == SubmenuP2pool::Advanced;
        Self {
            read_arguments: advanced
                .then(|| Helper::try_read_params_file(&args, dir).ok())
                .flatten(),
            ..self.clone()
        }
    }
    /// get the port that the p2pool process would use for stratum if it were using the current settings
    pub fn stratum_port(&self) -> u16 {
        // If in the crawler tab, it means the use does not use advanced tab because he won't set a custom node.
        let simple = self.submenu != SubmenuP2pool::Advanced;
        if simple {
            P2POOL_PORT_DEFAULT
        } else if !self.arguments.is_empty() {
            let args: Vec<&str> = match &self.read_arguments {
                Some(args) => args.iter().map(String::as_str).collect(),
                None => self.arguments.split_whitespace().collect(),
            };
            args.windows(2)
                .rfind(|pair| pair[0] == "--stratum")
                .map_or(P2POOL_PORT_DEFAULT, |pair| stratum_port_of(pair[1]))
        } else {
            self.stratum_port
        }
    }

    /// get the stratum port that the P2Pool process is currently using or that it will use if started with current settings
    pub fn current_port(&self, alive: bool, img_p2pool: &ImgP2pool) -> u16 {
        if alive {
            img_p2pool.stratum_port
        } else {
            self.stratum_port()
        }
    }
}
impl Xmrig {
    pub const fn process_name() -> ProcessName {
        ProcessName::Xmrig
    }
    pub fn start_options(&self, mode: StartOptionsMode, p2pool_stratum_port: u16) -> String {
        Helper::build_xmrig_args(self, mode, p2pool_stratum_port).join(" ")
    }
}
impl XmrigProxy {
    pub const fn process_name() -> ProcessName {
        ProcessName::XmrigProxy
    }
    pub fn start_options(&self, mode: StartOptionsMode, p2pool_stratum_port: u16) -> String {
        Helper::build_xp_args(self, mode, p2pool_stratum_port).join(" ")
    }
    // With custom start options, XMRig-Proxy gets only these and uses the last token in them.
    pub fn api_token(&self) -> &str {
        if self.simple || self.arguments.is_empty() {
            return &self.token;
        }
        values(&self.arguments, &["--http-access-token"])
            .last()
            .unwrap_or_default()
    }
    pub fn api_host(&self) -> String {
        let ip = if self.simple {
            "127.0.0.1"
        } else if !self.arguments.is_empty() {
            values(&self.arguments, &["--http-host"])
                .last()
                .unwrap_or_default()
        } else {
            &self.api_ip
        };
        crate::helper::xrig::reachable_host(ip)
    }
    /// get the API port that would be used if xmrig was started with the current settings
    pub fn api_port(&self) -> u16 {
        if self.simple {
            PROXY_API_PORT_DEFAULT
        } else if !self.arguments.is_empty() {
            values(&self.arguments, &["--http-port"])
                .last()
                .and_then(|port| port.parse().ok())
                .unwrap_or(PROXY_API_PORT_DEFAULT)
        } else {
            self.api_port.parse().unwrap_or(PROXY_API_PORT_DEFAULT)
        }
    }
    /// get the port that would be used if xmrig was started with the current settings
    pub fn bind_port(&self) -> u16 {
        if self.simple {
            PROXY_PORT_DEFAULT
        } else if !self.arguments.is_empty() {
            // XMRig-Proxy listens on every --bind address. The local XMRig uses the first one.
            values(&self.arguments, &["--bind", "-b"])
                .next()
                .and_then(|bind| bind.split(':').next_back()?.parse().ok())
                // XMRig-Proxy listens on port 3333 without a --bind address.
                .unwrap_or(3333)
        } else {
            self.port.parse().unwrap_or(PROXY_PORT_DEFAULT)
        }
    }
    pub fn redirects_local_xmrig(&self) -> bool {
        self.redirect_local_xmrig && self.listens_on_localhost()
    }
    // Gupax sends the local XMRig to 127.0.0.1. XMRig-Proxy binds an IPv6 address for IPv6 only.
    pub fn listens_on_localhost(&self) -> bool {
        use std::net::Ipv4Addr;
        let ipv4 = |host: &str| host.parse::<Ipv4Addr>().ok();
        // Linux refuses a wildcard bind on a port that XMRig-Proxy listens on already.
        let takes = |ip: Ipv4Addr, first_on_port: bool| {
            ip == Ipv4Addr::LOCALHOST
                || ip.is_unspecified() && (first_on_port || !cfg!(target_os = "linux"))
        };
        if self.simple {
            true
        } else if !self.arguments.is_empty() {
            let port = self.bind_port();
            let mut binds = values(&self.arguments, &["--bind", "-b"]).peekable();
            let on_port = |bind: &str| {
                let (host, bind_port) = bind.rsplit_once(':')?;
                ipv4(host).filter(|_| bind_port.parse() == Ok(port))
            };
            binds.peek().is_none()
                || (binds.filter_map(on_port).enumerate()).any(|(i, ip)| takes(ip, i == 0))
        } else {
            let ip = ipv4(crate::helper::localhost_ip(&self.ip));
            self.ip.is_empty() || ip.is_some_and(|ip| takes(ip, true))
        }
    }
    /// get the port that proxy process is currently using or that it will use if started with current settings
    /// return (bind port, api port)
    pub fn current_ports(&self, alive: bool, img_proxy: &ImgProxy) -> (u16, u16) {
        if alive {
            (img_proxy.port, img_proxy.api_port)
        } else {
            (self.bind_port(), self.api_port())
        }
    }
    // The port of XMRig-Proxy in the pools that XMRig names. A stopped XMRig-Proxy leaves the
    // port it shares with P2Pool to P2Pool.
    pub fn pool_port(&self, alive: bool, img_proxy: &ImgProxy, p2pool_port: u16) -> u16 {
        match self.current_ports(alive, img_proxy).0 {
            port if !alive && port == p2pool_port => Pool::NO_PORT,
            port => port,
        }
    }
}

// monerod, XMRig and XMRig-Proxy accept a long option value after `=` or as the next argument.
pub fn option_values(arguments: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut last = "";
    arguments.split_whitespace().flat_map(move |arg| {
        let option_value = match arg.split_once('=') {
            Some(option_value) if arg.starts_with("--") => option_value,
            _ => (last, arg),
        };
        // XMRig and XMRig-Proxy also read a short option value attached to its letter, except in an
        // argument that can be the value of the option before it.
        let value_of_last = last.starts_with('-')
            && (last.len() == 2 || last.starts_with("--") && !last.contains('='));
        last = arg;
        let short = arg.starts_with('-') && !arg.starts_with("--") && !value_of_last;
        let attached = (arg.char_indices().nth(2))
            .filter(|_| short)
            .map(|(value_at, _)| arg.split_at(value_at));
        std::iter::once(option_value).chain(attached)
    })
}

pub fn values<'a>(arguments: &'a str, names: &'a [&str]) -> impl Iterator<Item = &'a str> {
    option_values(arguments)
        .filter(move |(option, _)| names.contains(option))
        .map(|(_, value)| value)
}
// impl Xvb {
//     pub const fn process_name() -> ProcessName {
//         ProcessName::Xvb
//     }
// }
//
#[derive(PartialEq)]
pub enum StartOptionsMode {
    Simple,
    Advanced,
    Custom,
}

impl ProcessName {
    pub fn having_tab() -> Vec<ProcessName> {
        vec![
            ProcessName::Node,
            ProcessName::P2pool,
            ProcessName::Xmrig,
            ProcessName::XmrigProxy,
            ProcessName::Xvb,
        ]
    }
}
