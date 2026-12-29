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

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use crate::XMRIG_API_CONFIG_ENDPOINT;
use crate::helper::Helper;
use crate::helper::Pool;
use crate::helper::localhost_ip;
use crate::helper::xrig::xmrig::PubXmrigApi;
use crate::helper::xrig::xmrig_proxy::PubXmrigProxyApi;
use anyhow::Result;
use derive_more::Display;
use log::info;
use reqwest_middleware::ClientWithMiddleware as Client;
use reqwest_middleware::RequestBuilder;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;
use xmrig::ImgXmrig;
use xmrig_proxy::ImgProxy;

#[cfg(any(target_os = "windows", test))]
mod elevated;
pub mod xmrig;
pub mod xmrig_proxy;

// Waits for what `child` starts, until `ready` returns something else than WouldBlock. A Stop
// kills `child` and ends the wait with None.
fn wait_ready<T>(
    child: &mut std::process::Child,
    mut ready: impl FnMut() -> std::io::Result<T>,
    stopped: impl Fn() -> bool,
    program: &str,
    awaited: &str,
) -> std::io::Result<Option<T>> {
    let mut exited = None;
    loop {
        match ready() {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            ready => return ready.map(Some),
        }
        // The kill fails on a child that got more rights than Gupax, whose wait goes on.
        if stopped()
            && child
                .kill()
                .inspect_err(|e| log::warn!("XMRig | Could not kill {program}: {e}"))
                .is_ok()
        {
            child.wait()?;
            return Ok(None);
        }
        if let Some(status) = exited {
            return Err(std::io::Error::other(format!(
                "{program} exited ({status}) before {awaited}"
            )));
        }
        // Seen one pass before it fails the wait, so that `ready` finds what the child left.
        exited = child.try_wait()?;
        std::thread::sleep(super::START_POLL);
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
struct Hashrate {
    total: [Option<f32>; 3],
}

#[derive(Display, Clone, Debug)]
pub enum HashrateProvider {
    #[display("XMRig")]
    Xmrig(Arc<Mutex<PubXmrigApi>>, Arc<Mutex<ImgXmrig>>, Client),
    #[display("XMRig-Proxy")]
    Proxy(Arc<Mutex<PubXmrigProxyApi>>, Arc<Mutex<ImgProxy>>, Client),
}

impl HashrateProvider {
    // get the current HR of xmrig or xmrig-proxy
    // will get a longer average HR since it will be more accurate. Shorter timeframe can induce volatility.
    pub fn current_controllable_hr(&self) -> f32 {
        match self {
            Self::Xmrig(api, _, _) => {
                let guard = api.lock().unwrap();
                if guard.hashrate_raw_15m > 0.0 {
                    guard.hashrate_raw_15m
                } else if guard.hashrate_raw_1m > 0.0 {
                    guard.hashrate_raw_1m
                } else {
                    guard.hashrate_raw
                }
            }
            Self::Proxy(api, _, _) => {
                let guard = api.lock().unwrap();
                if guard.hashrate_10m > 0.0 {
                    guard.hashrate_10m
                } else {
                    guard.hashrate_1m
                }
            }
        }
    }

    fn url_api_config(&self) -> String {
        match self {
            Self::Xmrig(_, img, _) => {
                let img = img.lock().unwrap();
                url_api_xrig(&img.api_host, img.api_port, XMRIG_API_CONFIG_ENDPOINT)
            }
            Self::Proxy(_, img, _) => {
                let img = img.lock().unwrap();
                url_api_xrig(&img.api_host, img.api_port, XMRIG_API_CONFIG_ENDPOINT)
            }
        }
    }
    fn client(&self) -> &Client {
        match self {
            Self::Xmrig(_, _, client) => client,
            Self::Proxy(_, _, client) => client,
        }
    }

    // The console shows a pool once connected to it: the pool is unknown from a change until the
    // console shows it, and while changes to several pools are on record.
    pub fn current_pool(&self) -> Option<Pool> {
        let shown = match self {
            Self::Xmrig(api, _, _) => api.lock().unwrap().pool.clone(),
            Self::Proxy(api, _, _) => api.lock().unwrap().pool.clone(),
        };
        let mut sent = self.may_be_on().into_iter().map(|(pool, _)| pool);
        let Some(sent_to) = sent.next().flatten() else {
            // With no change answered, the pool of the start options is one more pool on record.
            return if sent.next().is_some() { None } else { shown };
        };
        if sent.flatten().any(|pool| !pool.same_as(&sent_to)) {
            return None;
        }
        // A miner goes back to the pool it was sent to once its dev donation ends.
        if shown.as_ref().is_some_and(Helper::dev_donation) {
            return Some(sent_to);
        }
        let on_sent_to = shown.is_some_and(|pool| pool.same_as(&sent_to));
        on_sent_to.then_some(sent_to)
    }

    pub fn is_on(&self, pool: &Pool) -> bool {
        self.current_pool()
            .is_some_and(|current| current.same_as(pool))
    }

    pub fn may_be_on(&self) -> Vec<(Option<Pool>, Instant)> {
        self.with_record(|record| {
            let answered = (record.sent_to.clone(), *record.sent_at);
            let unanswered = record.unanswered.iter();
            let unanswered = unanswered.map(|change| (Some(change.pool.clone()), change.at));
            [answered].into_iter().chain(unanswered).collect()
        })
    }

    pub fn may_be_on_xvb(&self) -> bool {
        let sent = self.may_be_on();
        sent.iter()
            .any(|(pool, _)| matches!(pool, Some(Pool::XvBEurope(_))))
    }

    fn with_record<T>(&self, edit: impl FnOnce(Record) -> T) -> T {
        match self {
            Self::Xmrig(_, img, _) => {
                let img = &mut *img.lock().unwrap();
                edit(Record {
                    sent_to: &mut img.sent_to,
                    sent_at: &mut img.sent_at,
                    unanswered: &mut img.unanswered,
                })
            }
            Self::Proxy(_, img, _) => {
                let img = &mut *img.lock().unwrap();
                edit(Record {
                    sent_to: &mut img.sent_to,
                    sent_at: &mut img.sent_at,
                    unanswered: &mut img.unanswered,
                })
            }
        }
    }

    fn token(&self) -> String {
        match self {
            Self::Xmrig(_, img, _) => img.lock().unwrap().token.clone(),
            Self::Proxy(_, img, _) => img.lock().unwrap().token.clone(),
        }
    }

    /// Update config of the hashrate provider using it's HTTP API
    pub async fn update_config(&self, target_pool: &Pool) -> Result<(), WorkerError> {
        self.change_pool(target_pool, API_TIMEOUT).await
    }

    async fn change_pool(&self, target_pool: &Pool, timeout: Duration) -> Result<(), WorkerError> {
        let url_api = self.url_api_config();
        let mut sent = None;
        let answer = edit_config(self.client(), &url_api, &self.token(), timeout, |config| {
            // modify node configuration
            let uri = format!("{}:{}", target_pool.url(), target_pool.port());
            info!(
                "{self} | replacing {self} config from api url {url_api} config with node {target_pool}"
            );
            set_field(config, "/pools/0/url", uri)?;
            set_field(config, "/pools/0/user", target_pool.user())?;
            set_field(config, "/pools/0/rig-id", target_pool.user())?;
            set_field(config, "/pools/0/tls", target_pool.tls())?;
            set_field(config, "/pools/0/keepalive", target_pool.keepalive())?;
            // The miner applies a change that is cancelled once sent: its pool is recorded as
            // the request leaves.
            let id = self.with_record(|record| record.send(target_pool.clone(), Instant::now()));
            sent = Some(Sent(self, id));
            Ok(())
        })
        .await;
        if let Some(Sent(_, id)) = &sent {
            self.with_record(|record| record.settle(*id, &answer));
        }
        answer?;
        info!("{self} | Successfully updated the {self} config");
        Ok(())
    }
}

static CHANGES: AtomicU64 = AtomicU64::new(0);

// `at` is the time from which the miner may be on `pool`.
#[derive(Debug, Clone)]
pub struct Unanswered {
    id: u64,
    pool: Pool,
    at: Instant,
    ended: Option<Instant>,
}

impl Unanswered {
    pub fn new(pool: Pool, at: Instant) -> Self {
        Self {
            id: CHANGES.fetch_add(1, Ordering::Relaxed),
            pool,
            at,
            ended: None,
        }
    }
}

// The request of a pool change, from its send to its end.
struct Sent<'a>(&'a HashrateProvider, u64);

impl Drop for Sent<'_> {
    fn drop(&mut self) {
        self.0.with_record(|record| record.end(self.1));
    }
}

// The last pool change that a miner answered, with the time of the answer, then the others that
// it may have taken after it: it may be on the pool of any of them.
struct Record<'a> {
    sent_to: &'a mut Option<Pool>,
    sent_at: &'a mut Instant,
    unanswered: &'a mut Vec<Unanswered>,
}

impl Record<'_> {
    fn send(self, pool: Pool, at: Instant) -> u64 {
        let change = Unanswered::new(pool, at);
        let id = change.id;
        self.unanswered.push(change);
        id
    }

    fn take(&mut self, id: u64) -> Option<Unanswered> {
        let change = self.unanswered.iter().position(|change| change.id == id)?;
        Some(self.unanswered.remove(change))
    }

    fn settle(mut self, id: u64, answer: &Result<(), WorkerError>) {
        match answer {
            Ok(()) => {
                let Some(answered) = self.take(id) else {
                    return;
                };
                if let Some(pool) = self.sent_to.replace(answered.pool) {
                    // The miner may have taken last the change it answered before, when that
                    // answer came once this change was sent.
                    let mut previous = Unanswered::new(pool, *self.sent_at);
                    previous.ended = Some(*self.sent_at);
                    self.unanswered.push(previous);
                }
                *self.sent_at = Instant::now();
                // A change that ended before this one was sent reached the miner before it or
                // never will.
                let sent = answered.at;
                self.unanswered
                    .retain(|change| change.ended.is_none_or(|ended| ended > sent));
            }
            Err(err) if err.refused() => {
                self.take(id);
            }
            // A try of the change may have reached the miner.
            Err(_) => {}
        }
    }

    // The miner may still apply a change whose request ended with no answer.
    fn end(mut self, id: u64) {
        let Some(mut ended) = self.take(id) else {
            return;
        };
        ended.ended = Some(Instant::now());
        // This change stands for the ones to the same pool that ended before it.
        self.unanswered
            .retain(|change| change.ended.is_none() || !change.pool.same_as(&ended.pool));
        self.unanswered.push(ended);
    }
}

const API_TIMEOUT: Duration = Duration::from_secs(5);

// A PUT replaces the whole config, so each edit starts from the running config.
async fn edit_config(
    client: &Client,
    url_api: &str,
    token: &str,
    timeout: Duration,
    edit: impl FnOnce(&mut Value) -> Result<(), WorkerError>,
) -> Result<(), WorkerError> {
    let mut config = with_token(client.get(url_api), token)
        .timeout(timeout)
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    edit(&mut config)?;
    with_token(client.put(url_api), token)
        .header("Content-Type", "application/json")
        .timeout(timeout)
        .body(config.to_string())
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

fn set_field(
    config: &mut Value,
    pointer: &str,
    value: impl Into<Value>,
) -> Result<(), WorkerError> {
    *config
        .pointer_mut(pointer)
        .ok_or_else(|| WorkerError::MissingField(pointer.to_string()))? = value.into();
    Ok(())
}

fn url_api_xrig(host: &str, api_port: u16, endpoint: &str) -> String {
    format!("http://{host}:{api_port}/{endpoint}")
}

pub fn reachable_host(api_ip: &str) -> String {
    match localhost_ip(api_ip) {
        // XMRig and XMRig-Proxy bind their API to 127.0.0.1 by default.
        "" => "127.0.0.1".to_string(),
        // When bound to "::", they also accept IPv4 connections.
        "0.0.0.0" | "::" => "127.0.0.1".to_string(),
        ip if ip.contains(':') => format!("[{ip}]"),
        ip => ip.to_string(),
    }
}

// XMRig and XMRig-Proxy take the IPv6 address of a pool in brackets.
fn pool_url(ip: &str, port: &str) -> String {
    if ip.contains(':') && !ip.starts_with('[') {
        format!("[{ip}]:{port}")
    } else {
        format!("{ip}:{port}")
    }
}

// XMRig and XMRig-Proxy reject a request that carries a token when they have none.
fn with_token(request: RequestBuilder, token: &str) -> RequestBuilder {
    if token.is_empty() {
        request
    } else {
        request.bearer_auth(token)
    }
}

// XMRig and XMRig-Proxy accept only an IP address as their HTTP API host.
fn custom_options(arguments: &str) -> impl Iterator<Item = String> {
    let mut previous = "";
    arguments.split_whitespace().map(move |arg| {
        let option = match arg.split_once('=') {
            Some(("--http-host", host)) => format!("--http-host={}", localhost_ip(host)),
            _ if previous == "--http-host" => localhost_ip(arg).to_string(),
            _ => arg.to_string(),
        };
        previous = arg;
        option
    })
}

#[derive(Error, Debug)]
pub enum WorkerError {
    #[error(transparent)]
    Json(#[from] reqwest::Error),
    #[error(transparent)]
    Reqwest(#[from] reqwest_middleware::Error),
    #[error("Path {0} does not exist in worker config")]
    MissingField(String),
}

impl WorkerError {
    // The miner refuses a change with a client error status.
    fn refused(&self) -> bool {
        let status = match self {
            Self::Json(err) => err.status(),
            Self::Reqwest(_) => None,
            Self::MissingField(_) => return true,
        };
        status.is_some_and(|status| status.is_client_error())
    }
}

#[cfg(test)]
mod tests {
    use super::wait_ready;
    use crate::helper::{exited, sleeping, within};

    fn not_ready() -> std::io::Result<()> {
        Err(std::io::ErrorKind::WouldBlock.into())
    }

    #[test]
    fn a_start_waits_until_it_is_ready() {
        let mut tries = [Err(std::io::ErrorKind::WouldBlock.into()), Ok(2)].into_iter();
        let mut child = sleeping();
        let ready = || tries.next().unwrap();
        let started = wait_ready(
            &mut child,
            ready,
            || false,
            "PowerShell",
            "the helper connected",
        );
        assert_eq!(started.unwrap(), Some(2));
        child.kill().unwrap();
    }

    #[test]
    fn a_stop_ends_the_wait_of_a_start_with_its_child() {
        let mut child = sleeping();
        let (started, mut child) = within(move || {
            let started = wait_ready(
                &mut child,
                not_ready,
                || true,
                "PowerShell",
                "the helper connected",
            );
            (started, child)
        });
        assert_eq!(started.unwrap(), None);
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn a_start_fails_once_its_child_exited() {
        let mut child = exited(3);
        let status = child.wait().unwrap();
        let started = within(move || {
            wait_ready(
                &mut child,
                not_ready,
                || false,
                "PowerShell",
                "the helper connected",
            )
        });
        assert_eq!(
            started.unwrap_err().to_string(),
            format!("PowerShell exited ({status}) before the helper connected")
        );
    }

    #[test]
    fn a_start_finds_what_its_child_left_at_its_exit() {
        let mut tries = [Err(std::io::ErrorKind::WouldBlock.into()), Ok(2)].into_iter();
        let ready = || tries.next().unwrap();
        let started = wait_ready(
            &mut exited(0),
            ready,
            || false,
            "pkexec",
            "XMRig wrote a line",
        );
        assert_eq!(started.unwrap(), Some(2));
    }
}
