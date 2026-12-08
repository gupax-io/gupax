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
use tokio::spawn;

use crate::{
    GUPAX_VERSION_UNDERSCORE, XVB_NODE_EU, XVB_NODE_NA, XVB_NODE_PORT,
    components::node::TIMEOUT_NODE_PING,
    disk::state::{P2pool, Xvb},
    helper::{
        Process, ProcessName, ProcessSignal, ProcessState, p2pool::ImgP2pool, xvb::output_console,
    },
    utils::{
        node_latency::port_ping,
        regex::{contains_error, contains_timeout, contains_usepool, detect_pool_xmrig},
    },
};

use super::PubXvbApi;
#[derive(Clone, Debug, Display, Deserialize, Default)]
pub enum Pool {
    #[display("XvB North America Pool")]
    XvBNorthAmerica(String),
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
            Self::XvBNorthAmerica(_) => String::from(XVB_NODE_NA),
            Self::XvBEurope(_) => String::from(XVB_NODE_EU),
            Self::P2pool(_) => String::from("127.0.0.1"),
            Self::XmrigProxy(_) => String::from("127.0.0.1"),
            Self::Custom(url, _) => url.clone(),
            _ => "???".to_string(),
        }
    }
    pub fn port(&self) -> String {
        match self {
            Self::XvBNorthAmerica(_) | Self::XvBEurope(_) => String::from(XVB_NODE_PORT),
            Self::P2pool(port) => port.to_string(),
            Self::XmrigProxy(port) => port.to_string(),
            Self::Custom(_, port) => port.to_string(),
            _ => "???".to_string(),
        }
    }
    pub fn user(&self) -> String {
        match self {
            Self::XvBNorthAmerica(address) => address.chars().take(8).collect(),
            Self::XvBEurope(address) => address.chars().take(8).collect(),
            _ => GUPAX_VERSION_UNDERSCORE.to_string(),
        }
    }
    pub fn tls(&self) -> bool {
        match self {
            Self::XvBNorthAmerica(_) => true,
            Self::XvBEurope(_) => true,
            Self::P2pool(_) => false,
            Self::XmrigProxy(_) => false,
            Self::Custom(_, _) => false,
            _ => false,
        }
    }
    pub fn keepalive(&self) -> bool {
        match self {
            Self::XvBNorthAmerica(_) => true,
            Self::XvBEurope(_) => true,
            Self::P2pool(_) => false,
            Self::XmrigProxy(_) => false,
            Self::Custom(_, _) => false,
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_fastest_pool(
        pub_api_xvb: &Arc<Mutex<PubXvbApi>>,
        gui_api_xvb: &Arc<Mutex<PubXvbApi>>,
        process_xvb: &Arc<Mutex<Process>>,
        process_p2pool: &Arc<Mutex<Process>>,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
        p2pool_state: &P2pool,
        xvb_state: &Xvb,
    ) {
        // ping XvB nodes, or only one if set manual
        let address = p2pool_state.address.clone();
        let xvb_pools_to_ping = if xvb_state.manual_pool_enabled {
            if xvb_state.manual_pool_eu {
                vec![Pool::XvBEurope(address)]
            } else {
                vec![Pool::XvBNorthAmerica(address)]
            }
        } else {
            vec![
                Pool::XvBNorthAmerica(address.clone()),
                Pool::XvBEurope(address),
            ]
        };

        // prepare the ping job
        let mut handles = vec![];
        for pool in xvb_pools_to_ping.clone() {
            info!("XvB | ping {pool} XvB pool");
            handles.push(spawn(async move {
                (ping(&format!("{}:{}", pool.url(), pool.port())).await, pool)
            }));
        }
        // ping pools at the same time
        let mut results = vec![];
        for handle in handles {
            let result = handle.await.ok().unwrap_or_else(|| {
                (
                    Err(anyhow::Error::msg("")),
                    Pool::XvBEurope(p2pool_state.address.clone()),
                )
            });
            results.push((result.0.ok(), result.1));
        }

        // filter and return the lowest latency pool
        let pool = results
            .into_iter()
            .filter_map(|(ms, pool)| ms.map(|ms| (ms, pool)))
            .min_by_key(|(ms, _)| *ms);

        let chosen_pool = if let Some(fastest_pool) = pool {
            fastest_pool.1
        } else {
            Pool::P2pool(p2pool_state.current_port(
                process_p2pool.lock().unwrap().is_alive(),
                &p2pool_img.lock().unwrap(),
            ))
        };

        if chosen_pool
            == Pool::P2pool(p2pool_state.current_port(
                process_p2pool.lock().unwrap().is_alive(),
                &p2pool_img.lock().unwrap(),
            ))
        {
            xvb_pools_to_ping
                .iter()
                .for_each(|p| warn!("ping for {p} failed !"));
            // if both nodes are dead, then the state of the process must be NodesOffline
            warn!("XvB node ping, all offline or ping failed, switching back to local p2pool",);
            output_console(
                &mut gui_api_xvb.lock().unwrap().output,
                "XvB node ping, all offline or ping failed, switching back to local p2pool",
                ProcessName::Xvb,
            );
            process_xvb.lock().unwrap().state = ProcessState::Unresponsive;
        } else {
            info!("XvB pool ping, chosen pool is {}", chosen_pool.url());
            // set a different message if the user manually selected the pool
            if xvb_state.manual_pool_enabled {
                output_console(
                    &mut gui_api_xvb.lock().unwrap().output,
                    &format!(
                        "XvB Pool ping, {chosen_pool} has been manually selected and is online."
                    ),
                    ProcessName::Xvb,
                );
            } else {
                output_console(
                    &mut gui_api_xvb.lock().unwrap().output,
                    &format!("XvB Pool ping, {chosen_pool} is selected as the fastest."),
                    ProcessName::Xvb,
                );
            }
            info!("ProcessState to Syncing after finding joinable node");
            // could be used by xmrig who signal that a node is not joignable
            // or by the start of xvb
            // next iteration of the loop of XvB process will verify if all conditions are met to be alive.
            if process_xvb.lock().unwrap().state != ProcessState::Syncing {
                process_xvb.lock().unwrap().state = ProcessState::Syncing;
            }
        }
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
        if contains_error(line) || contains_timeout(line) {
            let current_node = pub_api_xvb.lock().unwrap().current_pool.clone();
            if let Some(current_node) = current_node {
                // updating current node to None, will stop sending signal of FailedNode until new node is set
                // send signal to update node.
                warn!("{process} PTY Parse | pool is offline, sending signal to update nodes.");
                if current_node != Pool::P2pool(p2pool_port) {
                    process_xvb.lock().unwrap().signal = ProcessSignal::UpdatePools(current_node);
                }
                pub_api_xvb.lock().unwrap().current_pool = None;
            }
        }
        if contains_usepool(line) {
            // need to update current pool because it was updated.
            // if custom pool made by user, it is not supported because algo is deciding which pool to use.
            let pool = detect_pool_xmrig(line, proxy_port, p2pool_port);

            if pool.is_none() {
                error!("{process} PTY Parse | pool is not understood, switching to backup.");
                // update with default will choose which XvB to prefer. Will update XvB to use p2pool.
                process_xvb.lock().unwrap().signal =
                    ProcessSignal::UpdatePools(Pool::XvBEurope(address));
            } else if
            // if pool detected is different than current pool known by XvB
            pool != pub_api_xvb.lock().unwrap().current_pool {
                info!("XMRig PTY Parse | new pool detected");
                pub_api_xvb.lock().unwrap().current_pool = pool;
            }
        }
    }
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

    #[tokio::test]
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
