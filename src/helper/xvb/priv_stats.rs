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
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::bail;
use log::{debug, error, info, warn};
use reqwest::StatusCode;
use reqwest_middleware::ClientWithMiddleware as Client;
use serde::Deserialize;

use crate::{
    XVB_URL,
    helper::{Process, ProcessName, ProcessState, xvb::output_console},
};

use super::{PubXvbApi, nodes::Pool, rounds::XvbRound};

#[derive(Debug, Clone, Deserialize, Default)]
pub struct XvbPrivStats {
    pub fails: u8,
    pub donor_1hr_avg: f32,
    pub donor_24hr_avg: f32,
    #[serde(skip)]
    pub win_current: bool,
    #[serde(skip)]
    pub round_participate: Option<XvbRound>,
    #[serde(skip)]
    pub pool: Pool,
    #[serde(skip)]
    // it is the time remaining before switching from P2pool to XvB or XvB to P2ool.
    // it is not the time remaining of the algo, even if it could be the same if never mining on XvB.
    pub time_switch_pool: u32,
    // time donated in seconds for this decision, updated by the algorithm
    #[serde(skip)]
    pub time_donated: f32,
    #[serde(skip)]
    pub msg_indicator: String,
}

impl XvbPrivStats {
    pub async fn request_api(client: &Client, address: &str) -> anyhow::Result<Self> {
        let resp = client
            .get(
                [
                    XVB_URL,
                    "/cgi-bin/p2pool_bonus_history_gupaxx_api.cgi?address=",
                    address,
                ]
                .concat(),
            )
            .timeout(Duration::from_secs(5))
            .send()
            .await?;
        match resp.status() {
            StatusCode::OK => match resp.json::<Self>().await {
                Ok(mut s) => {
                    // The API sends the number as KH/s
                    s.donor_1hr_avg *= 1000.0;
                    s.donor_24hr_avg *= 1000.0;
                    Ok(s)
                }
                Err(err) => {
                    error!(
                        "XvB Watchdog | Data provided from private API is not deserializ-able.Error: {err}"
                    );
                    bail!("Data provided from private API is not deserializ-able.Error: {err}");
                }
            },
            StatusCode::UNPROCESSABLE_ENTITY => {
                bail!("the address is not registered")
            }
            _ => bail!("The status of the response is not expected"),
        }
    }
    pub async fn update_stats(
        client: &Client,
        address: &str,
        gui_api: &Arc<Mutex<PubXvbApi>>,
        process: &Arc<Mutex<Process>>,
    ) {
        let stats = XvbPrivStats::request_api(client, address).await;
        Self::after_request(stats, gui_api, process);
    }
    fn after_request(
        stats: anyhow::Result<Self>,
        gui_api: &Mutex<PubXvbApi>,
        process: &Mutex<Process>,
    ) {
        match stats {
            Ok(new_data) => {
                debug!("XvB Watchdog | HTTP API request OK");
                gui_api.lock().unwrap().stats_priv.fails = new_data.fails;
                gui_api.lock().unwrap().stats_priv.donor_1hr_avg = new_data.donor_1hr_avg;
                gui_api.lock().unwrap().stats_priv.donor_24hr_avg = new_data.donor_24hr_avg;
                let previously_failed = process.lock().unwrap().state == ProcessState::Failed;
                if previously_failed {
                    info!("XvB Watchdog | Public stats are working again");
                    output_console(
                        &mut gui_api.lock().unwrap().output,
                        "requests for public API are now working",
                        ProcessName::Xvb,
                    );
                    super::nodes::set_state(process, ProcessState::Syncing);
                }
                // if last request failed, we are now ready to show stats again and maybe be alive next loop.
            }
            Err(err) => {
                warn!(
                    "XvB Watchdog | Could not send HTTP private API request to: {XVB_URL}\n:{err}"
                );
                let state = process.lock().unwrap().state;
                if !matches!(state, ProcessState::Failed | ProcessState::Unresponsive) {
                    output_console(
                        &mut gui_api.lock().unwrap().output,
                        "Failure to retrieve private stats \nWill retry shortly...",
                        ProcessName::Xvb,
                    );
                }
                // we stop the algo (will be stopped by the check status on next loop) because we can't make the rest work without public stats. (winner in xvb private stats).
                output_console(
                    &mut gui_api.lock().unwrap().output,
                    "request to get private API failed",
                    ProcessName::Xvb,
                );
                super::nodes::set_state(process, ProcessState::Failed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::XvbPrivStats;
    use crate::helper::xvb::PubXvbApi;
    use crate::helper::{Process, ProcessName, ProcessSignal, ProcessState};

    fn xvb(state: ProcessState, signal: ProcessSignal) -> Process {
        let mut xvb = Process::new(ProcessName::Xvb, String::new(), std::path::PathBuf::new());
        (xvb.state, xvb.signal) = (state, signal);
        xvb
    }

    // The state of `xvb` once a request of its private stats ended with `stats`.
    fn after_request(xvb: Process, stats: anyhow::Result<XvbPrivStats>) -> ProcessState {
        let xvb = Mutex::new(xvb);
        XvbPrivStats::after_request(stats, &Mutex::new(PubXvbApi::new()), &xvb);
        xvb.into_inner().unwrap().state
    }

    fn answer() -> anyhow::Result<XvbPrivStats> {
        Ok(XvbPrivStats::default())
    }

    fn failure() -> anyhow::Result<XvbPrivStats> {
        Err(anyhow::anyhow!("no answer"))
    }

    #[test]
    fn xvb_fails_with_the_request_of_its_private_stats_until_the_next_answer() {
        let alive = xvb(ProcessState::Alive, ProcessSignal::None);
        assert_eq!(after_request(alive, failure()), ProcessState::Failed);
        let failed = xvb(ProcessState::Failed, ProcessSignal::None);
        assert_eq!(after_request(failed, answer()), ProcessState::Syncing);
    }

    #[test]
    fn a_failed_request_of_the_private_stats_keeps_the_checks_of_an_offline_xvb_pool() {
        let offline = xvb(ProcessState::Unresponsive, ProcessSignal::None);
        assert_eq!(
            after_request(offline, failure()),
            ProcessState::Unresponsive
        );
    }

    #[test]
    fn the_private_stats_failures_of_an_offline_xvb_pool_tell_their_retry_at_most_once() {
        let offline = Mutex::new(xvb(ProcessState::Unresponsive, ProcessSignal::None));
        let gui = Mutex::new(PubXvbApi::new());
        for _ in 0..2 {
            XvbPrivStats::after_request(failure(), &gui, &offline);
        }
        let console = gui.into_inner().unwrap().output;
        assert!(
            console.matches("Will retry shortly").count() <= 1,
            "{console}"
        );
    }

    #[test]
    fn a_stop_or_a_restart_of_xvb_keeps_its_state_when_a_request_of_its_private_stats_ends() {
        for signal in [ProcessSignal::Stop, ProcessSignal::Restart] {
            let alive = xvb(ProcessState::Alive, signal.clone());
            assert_eq!(after_request(alive, failure()), ProcessState::Alive);
            let failed = xvb(ProcessState::Failed, signal);
            assert_eq!(after_request(failed, answer()), ProcessState::Failed);
        }
    }
}
