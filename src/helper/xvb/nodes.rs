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

use std::time::Instant;
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use derive_more::Display;
use futures::future::select_ok;
use log::{error, info, warn};
use serde::Deserialize;
use tokio::net::lookup_host;

use crate::{
    GUPAX_VERSION_UNDERSCORE, XVB_NODE_EU, XVB_NODE_PORT,
    components::node::TIMEOUT_NODE_PING,
    disk::state::P2pool,
    helper::{
        Process, ProcessName, ProcessSignal, ProcessState, p2pool::ImgP2pool, xvb::output_console,
    },
    utils::{
        node_latency::port_ping,
        regex::{XMRIG_REGEX, contains_usepool, detect_pool_xmrig},
    },
};

use super::PubXvbApi;
#[derive(Clone, Debug, Display, Deserialize, Default)]
pub enum Pool {
    #[display("XvB European Pool")]
    XvBEurope(String),
    #[display("Local P2pool")]
    P2pool(u16),
    #[display("Xmrig Proxy")]
    XmrigProxy(u16),
    #[display("Custom Pool")]
    Custom(String, u16),
    #[display("Not connected to any pool")]
    #[default]
    Unknown,
}

impl Pool {
    pub fn url(&self) -> String {
        match self {
            Self::XvBEurope(_) => String::from(XVB_NODE_EU),
            Self::P2pool(_) => String::from("127.0.0.1"),
            Self::XmrigProxy(_) => String::from("127.0.0.1"),
            Self::Custom(url, _) => url.clone(),
            _ => "???".to_string(),
        }
    }
    pub fn port(&self) -> String {
        match self {
            Self::XvBEurope(_) => String::from(XVB_NODE_PORT),
            Self::P2pool(port) => port.to_string(),
            Self::XmrigProxy(port) => port.to_string(),
            Self::Custom(_, port) => port.to_string(),
            _ => "???".to_string(),
        }
    }
    pub fn user(&self) -> String {
        match self {
            Self::XvBEurope(address) => address.chars().take(8).collect(),
            _ => GUPAX_VERSION_UNDERSCORE.to_string(),
        }
    }
    pub fn tls(&self) -> bool {
        match self {
            Self::XvBEurope(_) => true,
            Self::P2pool(_) => false,
            Self::XmrigProxy(_) => false,
            Self::Custom(_, _) => false,
            _ => false,
        }
    }
    pub fn keepalive(&self) -> bool {
        match self {
            Self::XvBEurope(_) => true,
            Self::P2pool(_) => false,
            Self::XmrigProxy(_) => false,
            Self::Custom(_, _) => false,
            _ => false,
        }
    }

    // [Pool] compares by kind: pools are told apart by their address.
    pub fn same_as(&self, other: &Self) -> bool {
        (self.url(), self.port()) == (other.url(), other.port())
    }

    pub async fn check_xvb_pool(
        pub_api_xvb: &Arc<Mutex<PubXvbApi>>,
        gui_api_xvb: &Arc<Mutex<PubXvbApi>>,
        process_xvb: &Arc<Mutex<Process>>,
        process_p2pool: &Arc<Mutex<Process>>,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
        p2pool_state: &P2pool,
    ) {
        let xvb_pool = Pool::XvBEurope(p2pool_state.address.clone());
        info!("XvB | ping {xvb_pool} XvB pool");
        let online = ping(&format!("{}:{}", xvb_pool.url(), xvb_pool.port()))
            .await
            .is_ok();
        let p2pool = Pool::P2pool(p2pool_state.current_port(
            process_p2pool.lock().unwrap().is_alive(),
            &p2pool_img.lock().unwrap(),
        ));
        Self::after_ping(
            online,
            xvb_pool,
            p2pool,
            pub_api_xvb,
            gui_api_xvb,
            process_xvb,
        );
    }

    fn after_ping(
        online: bool,
        xvb_pool: Pool,
        p2pool: Pool,
        pub_api_xvb: &Mutex<PubXvbApi>,
        gui_api_xvb: &Mutex<PubXvbApi>,
        process_xvb: &Mutex<Process>,
    ) {
        let chosen_pool = if online {
            info!("XvB | pool ping, chosen pool is {}", xvb_pool.url());
            output_console(
                &mut gui_api_xvb.lock().unwrap().output,
                &format!("XvB Pool ping, {xvb_pool} is online."),
                ProcessName::Xvb,
            );
            info!("XvB | ProcessState to Syncing after finding joinable node");
            // could be used by xmrig who signal that a node is not joignable
            // or by the start of xvb
            // next iteration of the loop of XvB process will verify if all conditions are met to be alive.
            set_state(process_xvb, ProcessState::Syncing);
            xvb_pool
        } else {
            warn!("XvB | ping for {xvb_pool} failed !");
            warn!("XvB | XvB pool ping failed, switching back to local P2Pool");
            output_console(
                &mut gui_api_xvb.lock().unwrap().output,
                "XvB pool ping failed, switching back to local P2Pool",
                ProcessName::Xvb,
            );
            set_state(process_xvb, ProcessState::Unresponsive);
            p2pool
        };
        pub_api_xvb.lock().unwrap().stats_priv.pool = chosen_pool;
    }
    pub fn update_current_pool(
        line: &str,
        proxy_port: u16,
        p2pool_port: u16,
        process_xvb: &Arc<Mutex<Process>>,
        pub_api_xvb: &Arc<Mutex<PubXvbApi>>,
        process: ProcessName,
        address: String,
    ) {
        // A local pool read before P2Pool gave its port is held as a custom pool.
        let p2pool = Pool::P2pool(p2pool_port);
        if let Some(held @ Pool::Custom(..)) = &mut pub_api_xvb.lock().unwrap().current_pool
            && held.same_as(&p2pool)
        {
            info!("{process} PTY Parse | new pool detected");
            *held = p2pool;
        }
        if XMRIG_REGEX.failure(line) {
            let (held, selected, checked, timeframe) = {
                let xvb = pub_api_xvb.lock().unwrap();
                (
                    xvb.current_pool.clone(),
                    xvb.stats_priv.pool.clone(),
                    xvb.pool_checked,
                    xvb.algo_config.timeframe,
                )
            };
            let lost = held.as_ref().is_some_and(|held| {
                XMRIG_REGEX.lost_pool(line, Some(held), proxy_port, p2pool_port)
            });
            // A pool that the algorithm sends the hashrate to, which the miner fails to reach.
            let unreached = XMRIG_REGEX
                .failed_pool(line, proxy_port, p2pool_port)
                .filter(|failed| *failed == selected || *failed == Pool::P2pool(p2pool_port));
            if lost {
                warn!("{process} PTY Parse | pool is offline.");
            }
            // XMRig leaves its pool for the one it is sent to.
            if lost || (process == ProcessName::Xmrig && unreached.is_some()) {
                pub_api_xvb.lock().unwrap().current_pool = None;
            }
            if let Some(failed) = if lost { held } else { unreached }
                && matches!(failed, Pool::XvBEurope(_))
                && !checked_lately(checked, Instant::now(), timeframe)
            {
                pub_api_xvb.lock().unwrap().pool_checked = Some(Instant::now());
                if raise_pool_check(process_xvb, failed.clone()) {
                    warn!("{process} PTY Parse | sending signal to update nodes for {failed}.");
                }
            }
        }
        if contains_usepool(line) {
            // need to update current pool because it was updated.
            // if custom pool made by user, it is not supported because algo is deciding which pool to use.
            let pool = detect_pool_xmrig(line, proxy_port, p2pool_port);
            let held = pub_api_xvb.lock().unwrap().current_pool.clone();

            if pool.is_none() {
                error!("{process} PTY Parse | pool is not understood, switching to backup.");
                // update with default will check the XvB pool. Will update XvB to use p2pool.
                raise_pool_check(process_xvb, Pool::XvBEurope(address));
            } else if
            // if pool detected is different than current pool known by XvB
            pool
                .as_ref()
                .zip(held.as_ref())
                .is_none_or(|(pool, held)| pool != held || !pool.same_as(held))
            {
                info!("{process} PTY Parse | new pool detected");
                let mut xvb = pub_api_xvb.lock().unwrap();
                if matches!(pool, Some(Pool::XvBEurope(_))) {
                    xvb.pool_checked = None;
                }
                xvb.current_pool = pool;
            }
        }
    }
}

// The loop reads a stop or a restart in the state that raising it set.
pub(super) fn set_state(process_xvb: &Mutex<Process>, state: ProcessState) {
    let mut xvb = process_xvb.lock().unwrap();
    let stopping = matches!(xvb.signal, ProcessSignal::Stop | ProcessSignal::Restart);
    // The checks of an offline XvB pool go on until it answers.
    let offline = xvb.state == ProcessState::Unresponsive && state == ProcessState::Failed;
    if !stopping && !offline {
        xvb.state = state;
    }
}

// Keeps a stop or a restart that XvB has yet to carry out. Tells whether XvB will check its pool.
pub(super) fn raise_pool_check(process_xvb: &Mutex<Process>, failed: Pool) -> bool {
    let mut xvb = process_xvb.lock().unwrap();
    let free = xvb.signal == ProcessSignal::None;
    if free {
        xvb.signal = ProcessSignal::UpdatePools(failed);
    }
    free
}

// A check of the pool restarts the run of the algorithm: XvB checks its pool once per
// [timeframe] while the pool fails for the miner, until the miner reaches it.
fn checked_lately(checked: Option<Instant>, now: Instant, timeframe: Duration) -> bool {
    checked.is_some_and(|at| now.duration_since(at) < timeframe)
}

async fn in_time<T>(
    limit: Duration,
    ping: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    tokio::time::timeout(limit, ping).await?
}

// [TIMEOUT_NODE_PING] covers the resolution of the name of the pool with the connection.
async fn ping(address: &str) -> anyhow::Result<u64> {
    in_time(TIMEOUT_NODE_PING, async {
        first_answer(lookup_host(address).await?).await
    })
    .await
}

// A host may lack a route to some addresses of the pool.
async fn first_answer(addresses: impl Iterator<Item = SocketAddr>) -> anyhow::Result<u64> {
    let pings: Vec<_> = addresses
        .map(|pool| Box::pin(port_ping(pool, TIMEOUT_NODE_PING)))
        .collect();
    anyhow::ensure!(!pings.is_empty(), "the pool has no address");
    Ok(select_ok(pings).await?.0)
}

impl PartialEq for Pool {
    fn eq(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_pool_that_does_not_answer_within_the_limit_fails_its_ping() {
        let silent = std::future::pending::<anyhow::Result<()>>();
        let ping = in_time(Duration::from_millis(10), silent);
        let ping = tokio::time::timeout(Duration::from_secs(5), ping).await;
        assert!(ping.expect("the ping is still waiting").is_err());
    }

    #[tokio::test]
    async fn a_pool_whose_address_does_not_resolve_fails_its_ping() {
        // An address that lacks its port is refused before any request to a resolver.
        assert!(ping("xvb pool").await.is_err());
    }

    fn after_ping(online: bool) -> (Pool, String, ProcessState) {
        let api = Mutex::new(PubXvbApi::new());
        let gui = Mutex::new(PubXvbApi::new());
        let xvb = Mutex::new(Process::new(
            ProcessName::Xvb,
            String::new(),
            std::path::PathBuf::new(),
        ));
        // The state of XvB as it starts.
        xvb.lock().unwrap().state = ProcessState::Middle;
        let xvb_pool = Pool::XvBEurope(String::new());
        Pool::after_ping(online, xvb_pool, Pool::P2pool(3333), &api, &gui, &xvb);
        let pool = api.lock().unwrap().stats_priv.pool.clone();
        let console = gui.lock().unwrap().output.clone();
        let state = xvb.lock().unwrap().state;
        (pool, console, state)
    }

    #[test]
    fn xvb_sends_its_hashrate_to_its_pool_when_the_pool_answers() {
        let (pool, console, state) = after_ping(true);
        assert_eq!(pool, Pool::XvBEurope(String::new()));
        assert!(console.contains("XvB European Pool is online"), "{console}");
        assert_eq!(state, ProcessState::Syncing);
    }

    #[test]
    fn xvb_sends_its_hashrate_to_p2pool_while_its_pool_is_offline() {
        let (pool, console, state) = after_ping(false);
        assert_eq!(pool, Pool::P2pool(3333));
        assert!(
            console.contains("switching back to local P2Pool"),
            "{console}"
        );
        assert_eq!(state, ProcessState::Unresponsive);
    }

    #[test]
    fn a_stop_or_a_restart_of_xvb_keeps_its_state_when_a_check_of_the_pool_ends() {
        for signal in [ProcessSignal::Stop, ProcessSignal::Restart] {
            for online in [true, false] {
                let mut xvb =
                    Process::new(ProcessName::Xvb, String::new(), std::path::PathBuf::new());
                xvb.signal = signal.clone();
                xvb.state = ProcessState::Middle;
                let xvb = Mutex::new(xvb);
                let api = Mutex::new(PubXvbApi::new());
                let xvb_pool = Pool::XvBEurope(String::new());
                Pool::after_ping(online, xvb_pool, Pool::P2pool(3333), &api, &api, &xvb);
                assert_eq!(xvb.lock().unwrap().state, ProcessState::Middle);
            }
        }
    }

    #[test]
    fn xvb_checks_its_pool_once_per_run_while_the_pool_fails() {
        let now = Instant::now();
        let timeframe = Duration::from_mins(1);
        let before_the_end = now + timeframe - Duration::from_secs(1);
        assert!(checked_lately(Some(now), before_the_end, timeframe));
        assert!(!checked_lately(Some(now), now + timeframe, timeframe));
        assert!(!checked_lately(None, now, timeframe));
    }

    #[test]
    fn xvb_checks_its_pool_again_once_the_timeframe_set_by_the_user_has_passed() {
        let xvb = Process::new(ProcessName::Xvb, String::new(), std::path::PathBuf::new());
        let xvb = Arc::new(Mutex::new(xvb));
        let mut api = PubXvbApi::new();
        api.current_pool = Some(Pool::XvBEurope(String::new()));
        api.algo_config.timeframe = Duration::from_mins(1);
        api.pool_checked = Instant::now().checked_sub(Duration::from_mins(2));
        let api = Arc::new(Mutex::new(api));
        // Format held by the XMRig-Proxy binary.
        let line = "[eu.xmrvsbeast.com:4247] timeout";
        let reader = ProcessName::XmrigProxy;
        Pool::update_current_pool(line, 3355, 3333, &xvb, &api, reader, String::new());
        let signal = xvb.lock().unwrap().signal.clone();
        assert!(
            matches!(signal, ProcessSignal::UpdatePools(_)),
            "{signal:?}"
        );
    }

    #[test]
    fn xvb_holds_the_custom_pool_that_its_miner_changed_to() {
        let xvb = Process::new(ProcessName::Xvb, String::new(), std::path::PathBuf::new());
        let xvb = Arc::new(Mutex::new(xvb));
        let api = Arc::new(Mutex::new(PubXvbApi {
            current_pool: Some(Pool::Custom("a.example".to_string(), 3333)),
            ..PubXvbApi::new()
        }));
        let line = "net      use pool b.example:3333 TLSv1.3 192.0.2.1";
        let reader = ProcessName::Xmrig;
        Pool::update_current_pool(line, 3355, 3333, &xvb, &api, reader, String::new());
        let held = api.lock().unwrap().current_pool.clone();
        assert!(
            matches!(&held, Some(Pool::Custom(host, 3333)) if host == "b.example"),
            "{held:?}"
        );
    }

    #[test]
    fn xvb_holds_the_port_of_p2pool_that_its_miner_changed_to() {
        let xvb = Process::new(ProcessName::Xvb, String::new(), std::path::PathBuf::new());
        let xvb = Arc::new(Mutex::new(xvb));
        let api = Arc::new(Mutex::new(PubXvbApi {
            current_pool: Some(Pool::P2pool(3333)),
            ..PubXvbApi::new()
        }));
        let line = "net      use pool 127.0.0.1:3334  127.0.0.1";
        let reader = ProcessName::Xmrig;
        Pool::update_current_pool(line, 3355, 3334, &xvb, &api, reader, String::new());
        let held = api.lock().unwrap().current_pool.clone();
        assert!(matches!(held, Some(Pool::P2pool(3334))), "{held:?}");
    }

    #[test]
    fn xvb_holds_a_local_pool_as_custom_once_p2pool_listens_on_another_port() {
        let xvb = Process::new(ProcessName::Xvb, String::new(), std::path::PathBuf::new());
        let xvb = Arc::new(Mutex::new(xvb));
        let api = Arc::new(Mutex::new(PubXvbApi {
            current_pool: Some(Pool::P2pool(3334)),
            ..PubXvbApi::new()
        }));
        let line = "net      use pool 127.0.0.1:3334  127.0.0.1";
        let reader = ProcessName::Xmrig;
        Pool::update_current_pool(line, 3355, 3333, &xvb, &api, reader, String::new());
        let held = api.lock().unwrap().current_pool.clone();
        assert!(
            matches!(&held, Some(Pool::Custom(host, 3334)) if host == "127.0.0.1"),
            "{held:?}"
        );
    }

    #[test]
    fn xvb_holds_a_custom_pool_as_p2pool_once_p2pool_listens_on_its_port() {
        let xvb = Process::new(ProcessName::Xvb, String::new(), std::path::PathBuf::new());
        let xvb = Arc::new(Mutex::new(xvb));
        let api = Arc::new(Mutex::new(PubXvbApi {
            current_pool: Some(Pool::Custom("127.0.0.1".to_string(), 3334)),
            ..PubXvbApi::new()
        }));
        let line = "miner    speed 10s/60s/15m 1000.0 1000.0 n/a H/s max 1000.0 H/s";
        let reader = ProcessName::Xmrig;
        Pool::update_current_pool(line, 3355, 3333, &xvb, &api, reader, String::new());
        let held = api.lock().unwrap().current_pool.clone();
        assert!(matches!(held, Some(Pool::Custom(_, 3334))), "{held:?}");
        Pool::update_current_pool(line, 3355, 3334, &xvb, &api, reader, String::new());
        let held = api.lock().unwrap().current_pool.clone();
        assert!(matches!(held, Some(Pool::P2pool(3334))), "{held:?}");
    }

    #[tokio::test]
    async fn a_pool_that_accepts_the_connection_answers_its_ping() {
        let pool = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = pool.local_addr().unwrap().to_string();
        assert!(ping(&address).await.is_ok());
    }

    #[tokio::test]
    async fn a_pool_answers_its_ping_through_any_of_its_addresses() {
        let open = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // The port of a listener that is dropped.
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let addresses = [closed, open.local_addr().unwrap()];
        assert!(first_answer(addresses.into_iter()).await.is_ok());
    }

    #[tokio::test]
    async fn a_pool_without_address_fails_its_ping() {
        assert!(first_answer(std::iter::empty()).await.is_err());
    }
}
