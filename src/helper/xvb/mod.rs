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

use crate::helper::xrig::HashrateProvider;
use crate::helper::xvb::algorithm::{AlgoConfig, Algorithm, XvbMode};
use crate::helper::xvb::priv_stats::XvbPrivStats;
use crate::helper::xvb::public_stats::XvbPubStats;
use crate::helper::{ProcessName, sleep_end_loop};
use crate::miscs::{client, local_client, output_console};
use enclose::enc;
use log::{debug, info, warn};
use readable::up::Uptime;
use reqwest_middleware::ClientWithMiddleware as Client;
use std::time::Duration;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    thread,
};
use tokio::spawn;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

use crate::utils::constants::XVB_PUBLIC_ONLY;
use crate::{
    helper::{ProcessSignal, ProcessState},
    utils::macros::sleep,
};

use self::nodes::Pool;

use super::p2pool::{ImgP2pool, PubP2poolApi};
use super::xrig::xmrig::{ImgXmrig, PubXmrigApi};
use super::xrig::xmrig_proxy::{ImgProxy, PubXmrigProxyApi};
use super::{Helper, LOOP_TIME, Process};

pub mod algorithm;
pub mod distri_algo;
pub mod nodes;
pub mod priv_stats;
pub mod public_stats;
pub mod rounds;

impl Helper {
    // Just sets some signals for the watchdog thread to pick up on.
    pub fn stop_xvb(helper: &Arc<Mutex<Self>>) {
        info!("XvB | Attempting to stop...");
        Process::raise(&helper.lock().unwrap().xvb, ProcessSignal::Stop);
    }
    pub fn restart_xvb(
        helper: &Arc<Mutex<Self>>,
        state_xvb: &crate::disk::state::Xvb,
        state_p2pool: &crate::disk::state::P2pool,
        p2pool_path: &Path,
        state_xmrig: &crate::disk::state::Xmrig,
        state_xp: &crate::disk::state::XmrigProxy,
    ) -> bool {
        info!("XvB | Attempting to restart...");
        if !Process::request_restart(&helper.lock().unwrap().xvb, "XvB") {
            return false;
        }
        let helper = helper.clone();
        let state_xvb = state_xvb.clone();
        let state_p2pool = state_p2pool.clone();
        let p2pool_path = p2pool_path.to_path_buf();
        let state_xmrig = state_xmrig.clone();
        let state_xp = state_xp.clone();
        // This thread lives to wait, start XvB then die.
        thread::spawn(move || {
            let ready = || helper.lock().unwrap().xvb.lock().unwrap().restart_ready();
            let mut starts = ready();
            while starts.is_none() {
                warn!("XvB | Want to restart but process is still alive, waiting...");
                thread::sleep(LOOP_TIME);
                starts = ready();
            }
            if starts == Some(false) {
                info!("XvB | Restart ... cancelled");
                return;
            }
            // Ok, process is not alive, start the new one!
            info!("XvB | Old process seems dead, starting new one!");
            Self::start_xvb(
                &helper,
                &state_xvb,
                &state_p2pool,
                &p2pool_path,
                &state_xmrig,
                &state_xp,
            );
        });
        info!("XvB | Restart ... OK");
        true
    }
    pub fn start_xvb(
        helper: &Arc<Mutex<Self>>,
        state_xvb: &crate::disk::state::Xvb,
        state_p2pool: &crate::disk::state::P2pool,
        p2pool_path: &Path,
        state_xmrig: &crate::disk::state::Xmrig,
        state_xp: &crate::disk::state::XmrigProxy,
    ) {
        let state_p2pool = &state_p2pool.with_params_file(p2pool_path);
        // 1. Clone Arc value from Helper
        // pub for writing new values that will show up on UI after helper thread update. (every seconds.)
        // gui for reading values from other thread and writing directly without waiting one second (terminal output).
        // if only gui was used, values would update on UI at different time which is not a good user experience.
        info!("XvB | cloning helper arc fields");
        // without xmrig alive, it doesn't make sense to use XvB.
        // needed to see if it is alive. For XvB process to function completely, p2pool node must be alive to check the shares in the pplns window.
        let gui_api = Arc::clone(&helper.lock().unwrap().gui_api_xvb);
        let pub_api = Arc::clone(&helper.lock().unwrap().pub_api_xvb);
        let process = Arc::clone(&helper.lock().unwrap().xvb);
        let process_p2pool = Arc::clone(&helper.lock().unwrap().p2pool);
        let gui_api_p2pool = Arc::clone(&helper.lock().unwrap().gui_api_p2pool);
        let process_xmrig = Arc::clone(&helper.lock().unwrap().xmrig);
        let process_xp = Arc::clone(&helper.lock().unwrap().xmrig_proxy);
        // Generally, gui is to read data, pub is to update.
        // ex: read hashrate values from gui, update node to pub.
        let gui_api_xmrig = Arc::clone(&helper.lock().unwrap().gui_api_xmrig);
        let gui_api_xp = Arc::clone(&helper.lock().unwrap().gui_api_xp);
        let pub_api_xmrig = Arc::clone(&helper.lock().unwrap().pub_api_xmrig);
        let pub_api_xp = Arc::clone(&helper.lock().unwrap().pub_api_xp);
        // get the value with which xmrig and proxy started.
        let img_xmrig = Arc::clone(&helper.lock().unwrap().img_xmrig);
        let img_proxy = Arc::clone(&helper.lock().unwrap().img_proxy);
        let img_p2pool = Arc::clone(&helper.lock().unwrap().img_p2pool);

        // Reset before printing to output.
        // Need to reset because values of stats would stay otherwise which could bring confusion even if panel is with a disabled theme.
        // at the start of a process, values must be default.
        info!(
            "XvB | resetting pub and gui but keep current node as it is updated by xmrig console."
        );
        reset_data_xvb(&pub_api, &gui_api);
        // we reset the console output because it is complete start.
        gui_api.lock().unwrap().output.clear();
        // 2. Set process state
        // XvB has not yet decided if it can continue.
        // it could fail if XvB server is offline or start partially if address is invalid or if p2pool or xmrig are offline.
        // this state will be received accessed by the UI directly and put the status on yellow.
        info!("XvB | Setting process state...");
        {
            let mut lock = process.lock().unwrap();
            lock.state = ProcessState::Middle;
            lock.reset_signal_on_start();
            lock.start = std::time::Instant::now();
        }
        // verify if address is existent on XvB server

        info!("XvB | spawn watchdog");
        thread::spawn(
            enc!((state_xvb, state_p2pool, state_xmrig, state_xmrig,state_xp, img_xmrig, img_proxy, img_p2pool) move || {
                // thread priority, else there are issue on windows but it is also good for other OS
                    Self::spawn_xvb_watchdog(
                    &gui_api,
                    &pub_api,
                    &process,
                    &state_xvb,
                    &state_p2pool,
                    &state_xmrig,
                    &state_xp,
                    &gui_api_p2pool,
                    &process_p2pool,
                    &gui_api_xmrig,
                    &pub_api_xmrig,
                    &process_xmrig,
                    &gui_api_xp,
                    &pub_api_xp,
                    &process_xp,
                    &img_xmrig,
                    &img_proxy,
                    &img_p2pool,

                );
            }),
        );
    }
    // need the helper so we can restart the thread after getting a signal not caused by a restart.
    #[allow(clippy::too_many_arguments)]
    #[tokio::main]
    async fn spawn_xvb_watchdog(
        gui_api: &Arc<Mutex<PubXvbApi>>,
        pub_api: &Arc<Mutex<PubXvbApi>>,
        process: &Arc<Mutex<Process>>,
        state_xvb: &crate::disk::state::Xvb,
        state_p2pool: &crate::disk::state::P2pool,
        state_xmrig: &crate::disk::state::Xmrig,
        state_xp: &crate::disk::state::XmrigProxy,
        gui_api_p2pool: &Arc<Mutex<PubP2poolApi>>,
        process_p2pool: &Arc<Mutex<Process>>,
        gui_api_xmrig: &Arc<Mutex<PubXmrigApi>>,
        pub_api_xmrig: &Arc<Mutex<PubXmrigApi>>,
        process_xmrig: &Arc<Mutex<Process>>,
        gui_api_xp: &Arc<Mutex<PubXmrigProxyApi>>,
        pub_api_xp: &Arc<Mutex<PubXmrigProxyApi>>,
        process_xp: &Arc<Mutex<Process>>,
        // get the current http port of xmrig
        // This port could be changed by the user without restarting xvb
        xmrig_img: &Arc<Mutex<ImgXmrig>>,
        proxy_img: &Arc<Mutex<ImgProxy>>,
        p2pool_img: &Arc<Mutex<ImgP2pool>>,
    ) {
        // create uniq client that is going to be used for during the life of the thread.
        let client = client();
        // checks confition to start XvB, will set proper state of XvB.
        // if state is middle (everything fine here),set which xvb node could be used.
        // should wait for it, because algo needs to not be started if at least one node of XvB are not responsive.
        // if no node respond, state will be AllNodeOffline.
        // state could be offline nodes or alive at this point
        // if offlines nodes, state must not let private api and algo run. only public info, so state must not be alive.
        // in that case, a spawn would retry and change state if they are available again.
        let (xmrig, xmrig_proxy) = miners(
            [gui_api_xmrig, pub_api_xmrig],
            xmrig_img,
            [gui_api_xp, pub_api_xp],
            proxy_img,
        );
        let mut xp_alive = proxy_provides(&process_xp.lock().unwrap(), false);
        // The console readers follow this choice from the start of XvB.
        let mut hashrate_provider = choose_provider(xp_alive, pub_api, &xmrig, &xmrig_proxy);
        check_conditions_for_start(
            &client,
            gui_api,
            process_p2pool,
            process_xmrig,
            process_xp,
            process,
            state_p2pool,
        )
        .await;
        // uptime for log of signal check ?
        let start = process.lock().unwrap().start;
        // uptime of last run of algo
        let last_algorithm = Arc::new(Mutex::new(tokio::time::Instant::now()));
        // uptime of last request (public and private)
        let last_request = Arc::new(Mutex::new(tokio::time::Instant::now()));
        // algo check if his behavior must be like the first time or second time. It can reset those values to re-act like first time even if it's not the case.
        let mut first_loop = true;
        // retry will be accessed from the 1m spawn, it can influence the start of algo.
        let retry = Arc::new(Mutex::new(false));
        // let handles;
        let handle_algo = Arc::new(Mutex::new(None));
        let handle_request = Arc::new(Mutex::new(None));
        let handle_pool_check = Mutex::new(None);
        // The task that sends a miner back to P2Pool, for XMRig then for XMRig-Proxy.
        let leave_tasks: [Arc<Mutex<Option<JoinHandle<()>>>>; 2] = Default::default();
        let mut msg_retry_done = false;

        // let's create the memory of last hour average sent to p2pool and XvB
        // tuple (p2pool, xvb)
        // need to keep it alive even if algo is down, and push values of hashrate sent to p2pool and 0 for XvB.
        // spawn a task to keep the values updated, looking at hr and pool direction.

        info!("XvB | Entering Process mode... ");
        if process.lock().unwrap().state == ProcessState::NotMining {
            output_console(
                &mut gui_api.lock().unwrap().output,
                "Gupax will register your address on xmrvsbeast.com as soon as you have a P2Pool share",
                ProcessName::Xvb,
            );
        }
        loop {
            debug!("XvB Watchdog | ----------- Start of loop -----------");
            // Set timer of loop
            let start_loop = std::time::Instant::now();
            {
                if process.lock().unwrap().state == ProcessState::NotMining {
                    // no address registered.
                    // Waiting for shares on P2Pool
                    //
                    if gui_api_p2pool.lock().unwrap().sidechain_shares > 0 {
                        let url = format!(
                            "https://xmrvsbeast.com/cgi-bin/p2pool_bonus_submit_api.cgi?address={}",
                            state_p2pool.address
                        );
                        if client.get(url).send().await.is_ok() {
                            process.lock().unwrap().state = ProcessState::Middle;
                        }
                        first_loop = true;
                        continue;
                    }
                    // once a share is live, register address with api
                    sleep_end_loop(start_loop, ProcessName::Xvb.log_name()).await;
                    continue;
                }
                if first_loop {
                    msg_retry_done = false;
                    *retry.lock().unwrap() = false;
                }
                let leaving = leave_task(&leave_tasks, xp_alive);
                // verify if p2pool and xmrig are running, else XvB must be reloaded with another address to start verifying the other process.
                if let Some(provides) = check_state_outcauses_xvb(
                    &client,
                    gui_api,
                    pub_api,
                    process,
                    process_xmrig,
                    process_xp,
                    process_p2pool,
                    &mut first_loop,
                    &handle_algo,
                    &handle_request,
                    state_p2pool,
                    xp_alive,
                    xmrig_img,
                    proxy_img,
                    p2pool_img,
                    &hashrate_provider,
                    leaving,
                )
                .await
                {
                    xp_alive = provides;
                    hashrate_provider = choose_provider(provides, pub_api, &xmrig, &xmrig_proxy);
                    sleep_end_loop(start_loop, ProcessName::Xvb.log_name()).await;
                    continue;
                }
                // check signal
                debug!("XvB | check signal");
                if signal_interrupt(
                    process,
                    if xp_alive { process_xp } else { process_xmrig },
                    process_p2pool,
                    start.into(),
                    &client,
                    pub_api,
                    gui_api,
                    state_p2pool,
                    state_xmrig,
                    state_xp,
                    xp_alive,
                    xmrig_img,
                    proxy_img,
                    p2pool_img,
                    &hashrate_provider,
                    &handle_pool_check,
                    leaving,
                ) {
                    info!("XvB Watchdog | Signal has stopped the loop");
                    cancel(&[&leave_tasks[0], &leave_tasks[1]]).await;
                    end_loop(
                        process,
                        &[&handle_request, &handle_algo, &handle_pool_check],
                        &[
                            (process_xmrig, &xmrig.provider),
                            (process_xp, &xmrig_proxy.provider),
                        ],
                        current_p2pool(state_p2pool, process_p2pool, p2pool_img),
                        gui_api,
                        LEAVE_RETRY,
                        LEAVE_LIMIT,
                    )
                    .await;
                    break;
                }
                // let handle_algo_c = handle_algo.lock().unwrap();
                let is_algo_started_once = handle_algo.lock().unwrap().is_some();
                let is_algo_finished = handle_algo
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|algo| algo.is_finished());
                let is_request_finished = handle_request
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|request: &JoinHandle<()>| request.is_finished())
                    || handle_request.lock().unwrap().is_none();
                // Send an HTTP API request only if one minute is passed since the last request or if first loop or if algorithm need to retry or if request is finished and algo is finished or almost finished (only public and private stats). We make sure public and private stats are refreshed before doing another run of the algo.
                // We make sure algo or request are not rerun when they are not over.
                // in the case of quick refresh before new run of algo, make sure it doesn't happen multiple times.
                let last_request_expired =
                    last_request.lock().unwrap().elapsed() >= Duration::from_secs(60);
                let should_refresh_before_next_algo = is_algo_started_once
                    && last_algorithm.lock().unwrap().elapsed().as_secs_f32()
                        >= gui_api.lock().unwrap().algo_config.timeframe.as_secs_f32() * 0.95
                    && last_request.lock().unwrap().elapsed() >= Duration::from_secs(25);
                let process_alive = process.lock().unwrap().state == ProcessState::Alive;
                if ((last_request_expired || first_loop)
                    || (*retry.lock().unwrap()
                        || is_algo_finished
                        || should_refresh_before_next_algo)
                        && process_alive)
                    && is_request_finished
                {
                    // do not wait for the request to finish so that they are retrieved at exactly one minute interval and not block the thread.
                    // Private API will also use this instant if XvB is Alive.
                    // first_loop is false here but could be changed to true under some conditions.
                    // will send a stop signal if public stats failed or update data with new one.
                    *handle_request.lock().unwrap() = Some(spawn(
                        enc!((client, pub_api, gui_api, gui_api_p2pool, gui_api_xmrig, gui_api_xp,  state_xvb, state_p2pool, state_xmrig,  process, last_algorithm, retry, handle_algo,  last_request, proxy_img, xmrig_img, process_p2pool, p2pool_img, hashrate_provider, leaving) async move {
                                // needs to wait here for public stats to get private stats.
                                if last_request_expired || first_loop || should_refresh_before_next_algo {
                                XvbPubStats::update_stats(&client, &gui_api, &pub_api, &process).await;
                                    *last_request.lock().unwrap() = Instant::now();
                                }
                                // private stats needs a valid address.
                                // other stats needs everything to be alive, so just require alive here for now.
                                // maybe later differentiate to add a way to get private stats without running the algo ?
                                if process.lock().unwrap().state == ProcessState::Alive {
                                    // get current share to know if we are in a round and this is a required data for algo.
                                    let share = gui_api_p2pool.lock().unwrap().sidechain_shares;
                                    debug!("XvB | Number of current shares: {share}");
                                // private stats can be requested every minute or first loop or if the have almost finished.
                                if last_request_expired || first_loop || should_refresh_before_next_algo {
                                    debug!("XvB Watchdog | Attempting HTTP private API request...");
                                    // reload private stats, it send a signal if error that will be captured on the upper thread.
                                    XvbPrivStats::update_stats(
                                        &client, &state_p2pool.address,  &pub_api, &process,
                                    )
                                    .await;
                                    *last_request.lock().unwrap() = Instant::now();

                                    // verify in which round type we are
                                    let round = pub_api.lock().unwrap().stats_priv.round_type(share > 0);
                                    // refresh the round we participate in.
                                    pub_api.lock().unwrap().stats_priv.round_participate = round;
                                    // verify if we are the winner of the current round
                                    let win_current = pub_api.lock().unwrap().stats_pub.winner == Helper::head_tail_of_monero_address(&state_p2pool.address).as_str();                                    pub_api.lock().unwrap().stats_priv.win_current = win_current;
                                   // apply private data immediately to gui_api as we need to use gui_api for the algorithm because some
                                   // options in the UI can be changed by the user without a restart
                                   show_private_stats(&gui_api, &pub_api);
                                }
                                let hashrate = hashrate_provider.current_controllable_hr();
                                let difficulty_data_is_ready = gui_api_p2pool.lock().unwrap().p2pool_difficulty_u64 > 100_000;
                                let due = first_loop || *retry.lock().unwrap() || is_algo_finished;
                                let running = run_in_progress(handle_algo.lock().unwrap().as_ref());
                                let next_run = RunConditions {
                                    due,
                                    running,
                                    alive: process.lock().unwrap().state == ProcessState::Alive,
                                    hashrate,
                                    difficulty_ready: difficulty_data_is_ready,
                                    pool_known: pub_api.lock().unwrap().stats_priv.pool != Pool::Unknown,
                                }
                                .next_run();
                                    if next_run == NextRun::Start
                                    {
                                        // if algo was started, it must not retry next loop.
                                        *retry.lock().unwrap() = false;
                                        // reset instant because algo will start.
                                        *last_algorithm.lock().unwrap() = Instant::now();
                                        start_run(&leaving, &handle_algo, enc!((client, gui_api_xmrig, gui_api_xp, state_xmrig,   state_xvb, proxy_img, xmrig_img, p2pool_img, process_p2pool) async move {
                        let algorithm = Algorithm::new(gui_api_p2pool, p2pool_img, gui_api.clone(),  hashrate_provider);
                        info!("XvB | Algorithm data: {:#?}", algorithm);
                        algorithm.run(&gui_api).await;
                        info!("XvB | Done running algorithm");
                                        })).await;
                                    } else if next_run == NextRun::Retry {
                                        *retry.lock().unwrap() = true
                                    }

                                }
                            }),
                    ));
                }
                // if retry is false, next time the message about waiting for xmrig HR can be shown.
                if !*retry.lock().unwrap() {
                    msg_retry_done = false;
                }
                // inform user that algorithm has not yet started because it is waiting for xmrig HR.
                // show this message only once before the start of algo
                if *retry.lock().unwrap() && !msg_retry_done {
                    let msg = if xp_alive {
                        "Algorithm is waiting for 1 minute average HR of XMRig-Proxy or p2pool data"
                    } else {
                        "Algorithm is waiting for 10 seconds average HR of XMRig or p2pool data"
                    };
                    output_console(&mut gui_api.lock().unwrap().output, msg, ProcessName::Xvb);
                    msg_retry_done = true;
                }
                // update indicator (time before switch and mining location) in private stats
                // if algo not running, second message.
                // will update countdown every second.
                // verify current node which is set by algo or circonstances (failed node).
                // verify given time set by algo and start time of current algo.
                // will run only if XvB is alive.
                // let algo time to start, so no countdown is shown.
                update_indicator_algo(
                    is_algo_started_once,
                    is_algo_finished,
                    process,
                    pub_api,
                    gui_api,
                    &last_algorithm,
                );
                // first_loop is done, but maybe retry will allow the algorithm to retry again.
                if first_loop {
                    first_loop = false;
                }
                // Sleep (only if 900ms hasn't passed)
            }
            sleep_end_loop(start_loop, ProcessName::Xvb.log_name()).await;
        }
    }
}
//---------------------------------------------------------------------------------------------------- Public XvB API

#[derive(Debug, Clone, Default)]
pub struct PubXvbApi {
    pub output: String,
    pub _uptime: u64,
    pub p2pool_sent_last_hour_samples: SamplesAverageHour,
    pub stats_pub: XvbPubStats,
    pub stats_priv: XvbPrivStats,
    // where xmrig is mining right now (or trying to).
    // will be updated by output of xmrig.
    // could also be retrieved by fetching current config.
    pub current_pool: Option<Pool>,
    // The time of the last check of the XvB pool that its failure for the miner raised.
    pub pool_checked: Option<std::time::Instant>,
    pub proxy_provides: bool,
    pub algo_config: AlgoConfig,
    // updated by UI
    pub runtime_mode: XvbMode,
}
// The hashrate that one run of the algorithm sent to P2Pool.
#[derive(Debug, Clone)]
struct Sample {
    ended: std::time::Instant,
    lasted: Duration,
    hashrate: f32,
}
#[derive(Debug, Clone, Default)]
pub struct SamplesAverageHour(Vec<Sample>);

impl SamplesAverageHour {
    const HOUR: Duration = Duration::from_secs(3600);

    pub fn push(&mut self, ended: std::time::Instant, lasted: Duration, hashrate: f32) {
        self.0
            .retain(|sample| ended.saturating_duration_since(sample.ended) < Self::HOUR);
        self.0.push(Sample {
            ended,
            lasted,
            hashrate,
        });
    }

    // The time of the last hour without a run counts as zero.
    pub fn average(&self, now: std::time::Instant) -> f32 {
        let sent = self.0.iter().map(|sample| {
            let since_end = now.saturating_duration_since(sample.ended);
            let inside_hour = Self::HOUR.saturating_sub(since_end).min(sample.lasted);
            sample.hashrate * inside_hour.as_secs_f32()
        });
        sent.sum::<f32>() / Self::HOUR.as_secs_f32()
    }
}

impl PubXvbApi {
    pub fn new() -> Self {
        Self::default()
    }
    // The issue with just doing [gui_api = pub_api] is that values get overwritten.
    // This doesn't matter for any of the values EXCEPT for the output,  so we must
    // manually append it instead of overwriting.
    // This is used in the "helper" thread.
    pub(super) fn combine_gui_pub_api(gui_api: &mut Self, pub_api: &mut Self) {
        let mut output = std::mem::take(&mut gui_api.output);
        let buf = std::mem::take(&mut pub_api.output);

        let algo_config = std::mem::take(&mut gui_api.algo_config);
        // The console readers of the miners read the timeframe there.
        pub_api.algo_config = algo_config.clone();
        // The algorithm writes both in the GUI API.
        pub_api.p2pool_sent_last_hour_samples = gui_api.p2pool_sent_last_hour_samples.clone();
        pub_api.stats_priv.time_donated = gui_api.stats_priv.time_donated;
        let runtime_mode = std::mem::take(&mut gui_api.runtime_mode);
        if !buf.is_empty() {
            output.push_str(&buf);
        }
        *gui_api = Self {
            output,
            algo_config,
            runtime_mode,
            // current_pool,
            ..pub_api.clone()
        };
    }
}
#[allow(clippy::too_many_arguments)]
async fn check_conditions_for_start(
    client: &Client,
    gui_api: &Arc<Mutex<PubXvbApi>>,
    process_p2pool: &Arc<Mutex<Process>>,
    process_xmrig: &Arc<Mutex<Process>>,
    process_xp: &Arc<Mutex<Process>>,
    process_xvb: &Arc<Mutex<Process>>,
    state_p2pool: &crate::disk::state::P2pool,
) {
    let state = if let Err(err) = XvbPrivStats::request_api(client, &state_p2pool.address).await {
        info!("XvB | verify address");
        warn!(
            "XvB | Start ... Partially failed because address is not registered on XvB server: {err}\n"
        );
        output_console(
            &mut gui_api.lock().unwrap().output,
            &format!(
                "Address is not valid on XvB API.\nCheck if you are registered.\nError: {err}"
            ),
            ProcessName::Xvb,
        );
        ProcessState::NotMining
    } else if process_p2pool.lock().unwrap().state != ProcessState::Alive {
        info!("XvB | verify p2pool pool");
        // send to console: p2pool process is not running
        warn!("XvB | Start ... Partially failed because P2pool instance is not ready.");
        let msg = if process_p2pool.lock().unwrap().state == ProcessState::Syncing {
            "P2pool process is not ready.\nCheck the P2pool Tab"
        } else {
            "P2pool process is not running.\nCheck the P2pool Tab"
        };
        output_console(&mut gui_api.lock().unwrap().output, msg, ProcessName::Xvb);
        ProcessState::Syncing
    } else if process_xmrig.lock().unwrap().state != ProcessState::Alive
        && process_xp.lock().unwrap().state != ProcessState::Alive
    {
        // send to console: xmrig process is not running
        warn!(
            "XvB | Start ... Partially failed because Xmrig or Xmrig-Proxy instance is not running."
        );
        // output the error to console
        output_console(
            &mut gui_api.lock().unwrap().output,
            "XMRig or Xmrig-Proxy process is not running.\nCheck the Xmrig or Xmrig-Proxy Tab. One of them must be running to start the XvB algorithm.",
            ProcessName::Xvb,
        );
        ProcessState::Syncing
    } else {
        // all test passed, so it can be Alive
        // stay at middle, updatePools will finish by syncing or offlinenodes and check_status in loop will change state accordingly.
        ProcessState::Middle
    };
    if state != ProcessState::Middle {
        // while waiting for xmrig and p2pool or getting right address, it can get public stats
        info!("XvB | print to console state");
        output_console(
            &mut gui_api.lock().unwrap().output,
            &["XvB partially started.\n", XVB_PUBLIC_ONLY].concat(),
            ProcessName::Xvb,
        );
    }
    finish_start(
        process_xvb,
        state,
        Pool::XvBEurope(state_p2pool.address.clone()),
    );
}
fn finish_start(process_xvb: &Mutex<Process>, state: ProcessState, pool: Pool) {
    // will check the XvB pool for the first loop, even if partially started.
    nodes::raise_pool_check(process_xvb, pool);
    nodes::set_state(process_xvb, state);
}
// The time between two checks of the XvB pool while it is offline.
const POOL_RETRY: Duration = Duration::from_secs(10);
async fn retry_pool<F: Future<Output = ()>>(
    process: &Mutex<Process>,
    pause: Duration,
    check: impl Fn() -> F,
) {
    let offline = || process.lock().unwrap().state == ProcessState::Unresponsive;
    if offline() {
        warn!("XvB | pool fail, set spawn that will retry pools and update state.");
    }
    // this spawn will stay alive until pools are joignable or XvB process is stopped.
    while offline() {
        sleep(pause).await;
        // Another check of the pool may have ended during the pause.
        if offline() {
            check().await;
        }
    }
}
// A cancelled task ends at its next wait: it can change the pool of a miner until then.
async fn cancel(tasks: &[&Mutex<Option<JoinHandle<()>>>]) {
    for slot in tasks {
        let Some(mut task) = slot.lock().unwrap().take() else {
            continue;
        };
        if !task.is_finished() {
            task.abort();
            let _ = (&mut task).await;
        }
        // The loop reads whether the task ran.
        slot.lock().unwrap().get_or_insert(task);
    }
}
// A miner that the run sent to the XvB pool stays on it once the run is cancelled. [tasks] write
// the state of XvB and change the pool of a miner: they end first.
async fn leave_xvb_pool(
    tasks: &[&Mutex<Option<JoinHandle<()>>>],
    miners: &[(&Mutex<Process>, &HashrateProvider)],
    p2pool: Pool,
    gui_api: &Mutex<PubXvbApi>,
) {
    cancel(tasks).await;
    for (miner, provider) in miners {
        if !runs(miner) || !provider.may_be_on_xvb() {
            continue;
        }
        if let Err(err) = provider.update_config(&p2pool).await {
            let miner = match provider {
                HashrateProvider::Xmrig(..) => "XMRig",
                HashrateProvider::Proxy(..) => "XMRig-Proxy",
            };
            output_console(
                &mut gui_api.lock().unwrap().output,
                &format!("Failure to update {miner} config with HTTP API.\nError: {err}"),
                ProcessName::Xvb,
            );
        }
    }
}
// The time before another try for a miner that did not take the change.
const LEAVE_RETRY: Duration = Duration::from_secs(10);
// The time within which a stopped XvB starts its tries to send its miners back to P2Pool.
const LEAVE_LIMIT: Duration = Duration::from_secs(30);
// A new XvB can start from the state that ends the loop, then send the miners to the XvB pool.
async fn end_loop(
    xvb: &Mutex<Process>,
    tasks: &[&Mutex<Option<JoinHandle<()>>>],
    miners: &[(&Mutex<Process>, &HashrateProvider)],
    p2pool: impl Fn() -> Pool,
    gui_api: &Mutex<PubXvbApi>,
    pause: Duration,
    limit: Duration,
) {
    let deadline = Instant::now() + limit;
    leave_xvb_pool(tasks, miners, p2pool(), gui_api).await;
    let left = || {
        miners
            .iter()
            .all(|(miner, provider)| !runs(miner) || !provider.may_be_on_xvb())
    };
    while !left() && Instant::now() + pause < deadline {
        sleep(pause).await;
        leave_xvb_pool(&[], miners, p2pool(), gui_api).await;
    }
    let mut xvb = xvb.lock().unwrap();
    if xvb.signal == ProcessSignal::Restart {
        xvb.state = ProcessState::Waiting;
    } else {
        // The helper loop merges the API of XvB only while XvB is alive.
        output_console(
            &mut gui_api.lock().unwrap().output,
            "\n\n\nXvB stopped\n\n\n",
            ProcessName::Xvb,
        );
        xvb.signal = ProcessSignal::None;
        xvb.state = ProcessState::Dead;
    }
}
// The pool of P2Pool, read at each call: P2Pool can listen on another port after a restart.
fn current_p2pool(
    state: &crate::disk::state::P2pool,
    process: &Arc<Mutex<Process>>,
    img: &Arc<Mutex<ImgP2pool>>,
) -> impl Fn() -> Pool + Send + 'static {
    enc!((state, process, img) move || {
        let alive = process.lock().unwrap().is_alive();
        Pool::P2pool(state.current_port(alive, &img.lock().unwrap()))
    })
}
fn leave_task(
    tasks: &[Arc<Mutex<Option<JoinHandle<()>>>>; 2],
    xp_alive: bool,
) -> &Arc<Mutex<Option<JoinHandle<()>>>> {
    &tasks[usize::from(xp_alive)]
}
// The run decides the pool of the miner from its start.
async fn start_run(
    leaving: &Mutex<Option<JoinHandle<()>>>,
    handle_algo: &Mutex<Option<JoinHandle<()>>>,
    run: impl Future<Output = ()> + Send + 'static,
) {
    loop {
        cancel(&[leaving]).await;
        // [retry_leave] can start a task during the cancel.
        let leaving = leaving.lock().unwrap();
        if !leaving.as_ref().is_some_and(|task| !task.is_finished()) {
            *handle_algo.lock().unwrap() = Some(spawn(run));
            return;
        }
    }
}
// One task at a time tries [leave_xvb_pool] until the miner took the change or stopped, and none
// while a run decides the pool of the miner.
fn retry_leave(
    leaving: &Mutex<Option<JoinHandle<()>>>,
    handle_algo: &Mutex<Option<JoinHandle<()>>>,
    pause: Duration,
    miner: &Arc<Mutex<Process>>,
    provider: &HashrateProvider,
    p2pool: impl Fn() -> Pool + Send + 'static,
    gui_api: &Arc<Mutex<PubXvbApi>>,
) {
    let mut leaving = leaving.lock().unwrap();
    let leaves = leaving.as_ref().is_some_and(|task| !task.is_finished());
    if leaves || run_in_progress(handle_algo.lock().unwrap().as_ref()) {
        return;
    }
    *leaving = Some(spawn(enc!((miner, provider, gui_api) async move {
        loop {
            leave_xvb_pool(&[], &[(&miner, &provider)], p2pool(), &gui_api).await;
            if !runs(&miner) || !provider.may_be_on_xvb() {
                break;
            }
            sleep(pause).await;
        }
    })));
}
// The next run cancels the task in [leaving]. One that runs there already sends the miner back
// to P2Pool.
fn hold_leave(leaving: &Mutex<Option<JoinHandle<()>>>, task: JoinHandle<()>) {
    let mut leaving = leaving.lock().unwrap();
    if leaving.as_ref().is_some_and(|leave| !leave.is_finished()) {
        task.abort();
    } else {
        *leaving = Some(task);
    }
}
// The helper loop holds [gui_api] while it waits for [pub_api].
fn show_private_stats(gui_api: &Mutex<PubXvbApi>, pub_api: &Mutex<PubXvbApi>) {
    let stats_priv = pub_api.lock().unwrap().stats_priv.clone();
    gui_api.lock().unwrap().stats_priv = stats_priv;
}
// Takes the signal to check the XvB pool and tells whether XvB was alive. A stop or a restart
// raised since the loop read the signal stays for its next pass.
fn take_pool_check(process: &Mutex<Process>) -> Option<bool> {
    let mut xvb = process.lock().unwrap();
    if !matches!(xvb.signal, ProcessSignal::UpdatePools(_)) {
        return None;
    }
    let was_alive = xvb.state == ProcessState::Alive;
    // so it won't execute another signal of update pools if it is already doing it.
    xvb.state = ProcessState::Waiting;
    xvb.signal = ProcessSignal::None;
    Some(was_alive)
}
// A check of the XvB pool writes the state of XvB when it ends: the one in [slot] is cancelled.
fn replace_check(slot: &Mutex<Option<JoinHandle<()>>>, check: JoinHandle<()>) {
    if let Some(previous) = slot.lock().unwrap().replace(check) {
        previous.abort();
    }
}
// Whether XvB takes its hashrate from XMRig-Proxy: from the time it mines, for as long as it
// runs. [provides] tells whether XvB takes it already.
pub fn proxy_provides(xmrig_proxy: &Process, provides: bool) -> bool {
    xmrig_proxy.state == ProcessState::Alive || (provides && xmrig_proxy.is_alive())
}
// A miner that XvB can take its hashrate from. [watched] reads the copy of the miner API that
// its watchdog writes, which shows the pool of the miner as soon as its state changes.
struct Miner {
    provider: HashrateProvider,
    watched: HashrateProvider,
}
// XvB asks the miners through the client of their watchdogs, which sends a request once. A miner
// stays on the pool of the last change that reaches it.
fn miners(
    xmrig: [&Arc<Mutex<PubXmrigApi>>; 2],
    xmrig_img: &Arc<Mutex<ImgXmrig>>,
    xmrig_proxy: [&Arc<Mutex<PubXmrigProxyApi>>; 2],
    proxy_img: &Arc<Mutex<ImgProxy>>,
) -> (Miner, Miner) {
    let client = local_client();
    let [provider, watched] =
        xmrig.map(|api| HashrateProvider::Xmrig(api.clone(), xmrig_img.clone(), client.clone()));
    let xmrig = Miner { provider, watched };
    let [provider, watched] = xmrig_proxy
        .map(|api| HashrateProvider::Proxy(api.clone(), proxy_img.clone(), client.clone()));
    (xmrig, Miner { provider, watched })
}
// The choice of XvB between both hashrate providers, which the console readers of the miners
// follow.
fn choose_provider(
    provides: bool,
    pub_api: &Mutex<PubXvbApi>,
    xmrig: &Miner,
    xmrig_proxy: &Miner,
) -> HashrateProvider {
    let chosen = if provides { xmrig_proxy } else { xmrig };
    let shown = chosen.watched.current_pool();
    let mut api = pub_api.lock().unwrap();
    // XvB holds a pool that the console of its previous provider wrote, or that dates from its
    // last stop.
    api.current_pool = shown;
    api.proxy_provides = provides;
    chosen.provider.clone()
}
// XvB reads the console of its miner while it runs, which includes the check of its pool and
// the time its requests to the XvB API fail.
pub fn follows_console(xvb: &Process) -> bool {
    xvb.is_alive() || matches!(xvb.state, ProcessState::Waiting | ProcessState::Failed)
}
// A miner without pool keeps trying to reach the one it was sent to. A miner that starts or
// stops takes no config change.
fn runs(miner: &Mutex<Process>) -> bool {
    let state = miner.lock().unwrap().state;
    matches!(state, ProcessState::Alive | ProcessState::NotMining)
}
/// Returns whether XMRig-Proxy provides the hashrate from now, when the provider changes: the
/// loop then goes to its next pass.
#[allow(clippy::too_many_arguments)]
async fn check_state_outcauses_xvb(
    client: &Client,
    gui_api: &Arc<Mutex<PubXvbApi>>,
    pub_api: &Arc<Mutex<PubXvbApi>>,
    process: &Arc<Mutex<Process>>,
    process_xmrig: &Arc<Mutex<Process>>,
    process_xp: &Arc<Mutex<Process>>,
    process_p2pool: &Arc<Mutex<Process>>,
    first_loop: &mut bool,
    handle_algo: &Arc<Mutex<Option<JoinHandle<()>>>>,
    handle_request: &Arc<Mutex<Option<JoinHandle<()>>>>,
    state_p2pool: &crate::disk::state::P2pool,
    xp_start_alive: bool,
    xmrig_img: &Arc<Mutex<ImgXmrig>>,
    proxy_img: &Arc<Mutex<ImgProxy>>,
    p2pool_img: &Arc<Mutex<ImgP2pool>>,
    hashrate_provider: &HashrateProvider,
    leaving: &Mutex<Option<JoinHandle<()>>>,
) -> Option<bool> {
    // will check if the state can stay as it is.
    // p2pool and xmrig are alive if ready and running (syncing is not alive).
    let state = process.lock().unwrap().state;
    // The end of the loop sends the miner back to P2Pool once it took a stop or a restart.
    let stopping = matches!(
        process.lock().unwrap().signal,
        ProcessSignal::Stop | ProcessSignal::Restart
    );
    let running = run_in_progress(handle_algo.lock().unwrap().as_ref());
    let miner = if xp_start_alive {
        process_xp
    } else {
        process_xmrig
    };

    let xp_is_alive = proxy_provides(&process_xp.lock().unwrap(), xp_start_alive);
    let msg_xmrig_or_proxy = if xp_is_alive { "Xmrig-Proxy" } else { "Xmrig" };
    // if state is not alive, the algo should stop if it was running and p2pool should be used by xmrig.

    let mut fallback = None;
    if let Some(handle) = handle_algo.lock().unwrap().as_ref() {
        // XvB should stop the algo if the state of xp is different from the start.
        if xp_is_alive != xp_start_alive && !handle.is_finished() {
            warn!("XvB Process | stop the algorithm because Xmrig-Proxy state changed");
            output_console(
                &mut gui_api.lock().unwrap().output,
                "Algorithm stopped because Xmrig-Proxy state changed",
                ProcessName::Xvb,
            );
            handle.abort();
        }
        if state != ProcessState::Alive && !handle.is_finished() {
            handle.abort();
            output_console(
                &mut gui_api.lock().unwrap().output,
                "XvB process can not completely continue, algorithm of distribution of HR is stopped.",
                ProcessName::Xvb,
            );
            // only update xmrig if it is alive and wasn't on p2pool already.
            if !hashrate_provider.is_on(&Pool::P2pool(state_p2pool.current_port(
                process_p2pool.lock().unwrap().is_alive(),
                &p2pool_img.lock().unwrap(),
            ))) && runs(miner)
                && !stopping
            {
                fallback = Some(spawn(
                    enc!((client,  gui_api, xmrig_img, proxy_img, process_p2pool, p2pool_img, state_p2pool, hashrate_provider) async move {

                                    let pool = Pool::P2pool(state_p2pool.current_port(
                                        process_p2pool.lock().unwrap().is_alive(),
                                        &p2pool_img.lock().unwrap(),
                                    ));
                                    if let Err(err) = hashrate_provider.update_config(&pool).await
                                            {
                                                // show to console error about updating xmrig config
                                                output_console(
                                                    &mut gui_api.lock().unwrap().output,
                                                    &format!(
                                                        "Failure to update {msg_xmrig_or_proxy} config with HTTP API.\nError: {err}"
                                                    ),
                                                    ProcessName::Xvb
                                                );
                                            } else {
                                                let pool =
                    Pool::P2pool(state_p2pool.current_port(
                                        process_p2pool.lock().unwrap().is_alive(),
                                        &p2pool_img.lock().unwrap(),
                                    ));
                                                output_console(
                                                    &mut gui_api.lock().unwrap().output,
                                                    &format!("XvB process can not completely continue, falling back to {pool}"),
                                                    ProcessName::Xvb
                                                );
                                            }

                                    }),
                ));
            }
        }
    }
    if let Some(task) = fallback {
        hold_leave(leaving, task);
    }
    // if state of Xmrig-Proxy changed, go back to first loop
    if xp_start_alive != xp_is_alive {
        // The request keeps the hashrate provider it was sent with.
        cancel(&[handle_request, handle_algo]).await;
        let p2pool = current_p2pool(state_p2pool, process_p2pool, p2pool_img);
        retry_leave(
            leaving,
            handle_algo,
            LEAVE_RETRY,
            miner,
            hashrate_provider,
            p2pool,
            gui_api,
        );
        *first_loop = true;
        return Some(xp_is_alive);
    }
    // A run that ended left the miner on the pool of its last slot.
    if state != ProcessState::Alive && !running && !stopping && hashrate_provider.may_be_on_xvb() {
        let p2pool = current_p2pool(state_p2pool, process_p2pool, p2pool_img);
        retry_leave(
            leaving,
            handle_algo,
            LEAVE_RETRY,
            miner,
            hashrate_provider,
            p2pool,
            gui_api,
        );
    }

    let is_xmrig_alive = process_xp.lock().unwrap().state == ProcessState::Alive
        || process_xmrig.lock().unwrap().state == ProcessState::Alive;
    // XvB should not restart until p2pool values are updated for the first time since it's alive
    // let is_p2pool_alive = process_p2pool.lock().unwrap().state == ProcessState::Alive;
    let is_p2pool_alive = true;

    let p2pool_xmrig_alive = is_xmrig_alive && is_p2pool_alive;
    // if state is middle because start is not finished yet, it will not do anything.
    match state {
        ProcessState::Alive if !p2pool_xmrig_alive => {
            // they are not both alives, so state will be at syncing and data reset, state of loop also.
            warn!(
                "XvB | stopped partially because P2pool pool or xmrig/xmrig-proxy are not reachable."
            );
            // stats must be empty put to default so the UI reflect that XvB private is not running.
            reset_data_xvb(pub_api, gui_api);
            // request from public API must be executed at next loop, do not wait for 1 minute.
            *first_loop = true;
            output_console(
                &mut gui_api.lock().unwrap().output,
                "XvB is now partially stopped because p2pool pool or XMRig/XMRig-Proxy came offline.\nCheck P2pool and Xmrig/Xmrig-Proxy Tabs",
                ProcessName::Xvb,
            );
            output_console(
                &mut gui_api.lock().unwrap().output,
                XVB_PUBLIC_ONLY,
                ProcessName::Xvb,
            );
            process.lock().unwrap().state = ProcessState::Syncing;
        }
        ProcessState::Syncing if p2pool_xmrig_alive => {
            info!("XvB | started this time with p2pool and xmrig");
            // will put state on middle and update pools
            process.lock().unwrap().state = ProcessState::Alive;
            reset_data_xvb(pub_api, gui_api);
            *first_loop = true;

            // if p2pool just came alive, it is possible that the fresh values are not yet active.
            // waiting a full second guarantees that the p2pool thread have the time to complete.
            sleep!(1000);
            output_console(
                &mut gui_api.lock().unwrap().output,
                &[
                    "XvB is now started because p2pool and ",
                    msg_xmrig_or_proxy,
                    " came online.",
                ]
                .concat(),
                ProcessName::Xvb,
            );
        }
        // nothing to do, we don't want to change other state
        _ => {}
    };
    None
}
#[allow(clippy::too_many_arguments)]
fn signal_interrupt(
    process: &Arc<Mutex<Process>>,
    process_xrig: &Arc<Mutex<Process>>,
    process_p2pool: &Arc<Mutex<Process>>,
    start: Instant,
    client: &Client,
    pub_api: &Arc<Mutex<PubXvbApi>>,
    gui_api: &Arc<Mutex<PubXvbApi>>,
    state_p2pool: &crate::disk::state::P2pool,
    state_xmrig: &crate::disk::state::Xmrig,
    state_xp: &crate::disk::state::XmrigProxy,
    xp_alive: bool,
    xmrig_img: &Arc<Mutex<ImgXmrig>>,
    proxy_img: &Arc<Mutex<ImgProxy>>,
    p2pool_img: &Arc<Mutex<ImgP2pool>>,
    hashrate_provider: &HashrateProvider,
    pool_check: &Mutex<Option<JoinHandle<()>>>,
    leaving: &Arc<Mutex<Option<JoinHandle<()>>>>,
) -> bool {
    // Check SIGNAL
    // check if STOP or RESTART Signal is given.
    // in either case, will break from loop.
    let signal = process.lock().unwrap().signal.clone();
    match signal {
        ProcessSignal::Stop => {
            debug!("XvB Watchdog | Stop SIGNAL caught");
            // Wait to get the exit status
            let uptime = start.elapsed();
            info!(
                "XvB Watchdog | Stopped ... Uptime was: [{}]",
                Uptime::from(uptime)
            );
            debug!("XvB Watchdog | Stop SIGNAL done, breaking");
            // reset stats
            reset_data_xvb(pub_api, gui_api);
            return true;
        }
        ProcessSignal::Restart => {
            debug!("XvB Watchdog | Restart SIGNAL caught");
            let uptime = Uptime::from(start.elapsed());
            info!("XvB Watchdog | Stopped ... Uptime was: [{uptime}]");
            // no output to console because service will be started with fresh output.
            debug!("XvB Watchdog | Restart SIGNAL done, breaking");
            reset_data_xvb(pub_api, gui_api);
            return true;
        }
        ProcessSignal::UpdatePools(pool)
            if process.lock().unwrap().state != ProcessState::Waiting =>
        {
            warn!("XvB Watchdog | received the UpdatePool signal");
            let token_xmrig = if xp_alive {
                state_xp.token.clone()
            } else {
                state_xmrig.token.clone()
            };
            let address = state_p2pool.address.clone();
            // check if state is alive. If it is and it is receiving such a signal, it means something a pool (XvB or P2Pool) has failed.
            // if the XvB pool fails after checking, process will be partially stopped and a new spawn will verify if the pool is again online and so will continue the process completely if that's the case.
            // if P2pool, the process has to stop the algo and continue partially. The process will continue completely if the confitions are met again.
            // if XvB was not alive, then if it is for the XvB pool, it will check it and set XMRig to P2pool if that's not the case.
            let Some(was_alive) = take_pool_check(process) else {
                return false;
            };
            let leaving = Arc::clone(leaving);
            let check = spawn(
                enc!((pool, process, client, gui_api, pub_api, was_alive, address, token_xmrig, process_xrig, xmrig_img, proxy_img, process_p2pool, state_p2pool, p2pool_img, hashrate_provider) async move {
                    match pool {
                        Pool::XvBEurope(_) if was_alive => {
                            // a pool is failing. We need to first verify if a pool is available
                        Pool::check_xvb_pool(&pub_api, &gui_api, &process, &process_p2pool, &p2pool_img, &state_p2pool).await;
                                // No available pools, so launch a process to verify periodically.
                    retry_pool(&process, POOL_RETRY, || async {
                        Pool::check_xvb_pool( &pub_api, &gui_api, &process, &process_p2pool, &p2pool_img, &state_p2pool).await;
                    }).await;
                                // a good pool is found, so the next check of the loop should be good and the algo will update XMRig with the good one.

                            
                        },
                        Pool::XvBEurope(_) if !was_alive => {
                        // Probably a start. We don't consider XMRig using XvB pools without algo.
                        // can update xmrig and check status of state in the same time.
                        Pool::check_xvb_pool(&pub_api, &gui_api, &process, &process_p2pool, &p2pool_img, &state_p2pool).await;
                        // Need to set XMRig to P2Pool if it wasn't. XMRig should have populated this value at his start.
                        // but if xmrig didn't start, don't update it.
                
                    let p2pool_pool  = Pool::P2pool(state_p2pool.current_port(
                                        process_p2pool.lock().unwrap().is_alive(),
                                        &p2pool_img.lock().unwrap(),
                                    ));
                if process_xrig.lock().unwrap().state == ProcessState::Alive && !hashrate_provider.is_on(&p2pool_pool) {
                            hold_leave(&leaving, spawn(enc!((client, token_xmrig, address,  xmrig_img, proxy_img, gui_api, hashrate_provider) async move{
                if let Err(err) = hashrate_provider.update_config(&p2pool_pool)
                .await {
                                let msg_xmrig_or_proxy = if xp_alive {
                                    "XMRig-Proxy"
                                } else {
                                    "XMRig"
                                };
                    output_console(
                        &mut gui_api.lock().unwrap().output,
                        &format!(
                            "Failure to update {msg_xmrig_or_proxy} config with HTTP API.\nError: {err}"
                        ), ProcessName::Xvb
                    );
                        }
                        }
                            )));}
                        retry_pool(&process, POOL_RETRY, || Pool::check_xvb_pool(&pub_api, &gui_api, &process, &process_p2pool, &p2pool_img, &state_p2pool)).await;
            },
                        _ => {}
                } } ),
            );
            replace_check(pool_check, check);
        }
        _ => {}
    }

    false
}
/// Keep values that are dynamically loaded from interaction with the UI
fn reset_data_xvb(pub_api: &Arc<Mutex<PubXvbApi>>, gui_api: &Arc<Mutex<PubXvbApi>>) {
    let mut guard = gui_api.lock().unwrap();
    let algo_config = std::mem::take(&mut guard.algo_config);
    let runtime_mode = std::mem::take(&mut guard.runtime_mode);
    {
        // One lock keeps a pool that a console reader writes meanwhile.
        let mut api = pub_api.lock().unwrap();
        let pool = std::mem::take(&mut api.stats_priv.pool);
        *api = PubXvbApi {
            current_pool: api.current_pool.take(),
            pool_checked: api.pool_checked,
            proxy_provides: api.proxy_provides,
            ..PubXvbApi::new()
        };
        api.stats_priv.pool = pool;
    }

    guard.runtime_mode = runtime_mode;
    guard.algo_config = algo_config;
}
// print date time to console output in same format than xmrig
fn update_indicator_algo(
    is_algo_started_once: bool,
    is_algo_finished: bool,
    process: &Arc<Mutex<Process>>,
    pub_api: &Arc<Mutex<PubXvbApi>>,
    gui_api: &Arc<Mutex<PubXvbApi>>,
    last_algorithm: &Arc<Mutex<Instant>>,
) {
    if is_algo_started_once
        && !is_algo_finished
        && process.lock().unwrap().state == ProcessState::Alive
    {
        let pool = pub_api.lock().unwrap().current_pool.clone();
        let time_donated = gui_api.lock().unwrap().stats_priv.time_donated;
        let timeframe = gui_api.lock().unwrap().algo_config.timeframe.as_secs_f32();
        let msg_indicator = match pool {
            Some(Pool::P2pool(_)) if time_donated > 0.0 && time_donated != timeframe => {
                // algo is mining on p2pool but will switch to XvB after
                // show time remaining on p2pool
                // todo: debug and fix brief 0s
                // We want to show in seconds as we do not refresh the UI fast enough for milis for performance reasons
                pub_api.lock().unwrap().stats_priv.time_switch_pool = (timeframe
                    - last_algorithm.lock().unwrap().elapsed().as_secs_f32()
                    - time_donated)
                    as u32;
                "time until switch to mining on XvB".to_string()
            }
            _ => {
                // algo is mining on XvB or complelty mining on p2pool.
                // show remaining time before next decision of algo
                // because time of last algorithm could depass a little bit XVB_TIME_ALGO before next run, check the sub.
                pub_api.lock().unwrap().stats_priv.time_switch_pool =
                    (timeframe - last_algorithm.lock().unwrap().elapsed().as_secs_f32()) as u32;
                "time until next decision of algorithm".to_string()
            }
        };
        pub_api.lock().unwrap().stats_priv.msg_indicator = msg_indicator;
    } else {
        // if algo is not running or process not alive
        pub_api.lock().unwrap().stats_priv.time_switch_pool = 0;
        pub_api.lock().unwrap().stats_priv.msg_indicator = "Algorithm is not running".to_string();
    }
}

fn run_in_progress(run: Option<&JoinHandle<()>>) -> bool {
    run.is_some_and(|run| !run.is_finished())
}

struct RunConditions {
    // A stats refresh can be older than a change of the hashrate provider.
    due: bool,
    running: bool,
    alive: bool,
    hashrate: f32,
    difficulty_ready: bool,
    pool_known: bool,
}

#[derive(Debug, PartialEq)]
enum NextRun {
    Start,
    // The next pass asks again.
    Retry,
    Wait,
}

impl RunConditions {
    fn next_run(&self) -> NextRun {
        if self.running || !self.alive {
            NextRun::Wait
        } else if self.hashrate == 0.0 || !self.difficulty_ready {
            NextRun::Retry
        } else if self.due && self.pool_known {
            NextRun::Start
        } else {
            NextRun::Wait
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const READY: RunConditions = RunConditions {
        due: true,
        running: false,
        alive: true,
        hashrate: 1000.0,
        difficulty_ready: true,
        pool_known: true,
    };

    #[test]
    fn an_xvb_run_starts_once_everything_is_ready() {
        assert_eq!(READY.next_run(), NextRun::Start);
    }

    #[test]
    fn a_stats_refresh_starts_no_xvb_run() {
        let conditions = RunConditions {
            due: false,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Wait);
    }

    #[test]
    fn an_xvb_run_waiting_for_the_hashrate_is_tried_again_at_the_next_pass() {
        let conditions = RunConditions {
            hashrate: 0.0,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Retry);
    }

    #[test]
    fn an_xvb_run_waiting_for_the_p2pool_difficulty_is_tried_again_at_the_next_pass() {
        let conditions = RunConditions {
            difficulty_ready: false,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Retry);
    }

    #[test]
    fn the_xvb_run_is_tried_again_when_a_stats_refresh_finds_no_hashrate() {
        let conditions = RunConditions {
            due: false,
            hashrate: 0.0,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Retry);
    }

    #[test]
    fn an_xvb_run_stays_the_only_one_when_the_hashrate_drops_to_zero() {
        let conditions = RunConditions {
            running: true,
            hashrate: 0.0,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Wait);
    }

    #[test]
    fn no_second_xvb_run_starts_while_one_runs() {
        let conditions = RunConditions {
            running: true,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Wait);
    }

    #[test]
    fn no_xvb_run_starts_while_xvb_is_not_alive() {
        let conditions = RunConditions {
            alive: false,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Wait);
    }

    #[test]
    fn no_xvb_run_is_tried_again_while_xvb_is_not_alive() {
        let conditions = RunConditions {
            alive: false,
            hashrate: 0.0,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Wait);
    }

    #[test]
    fn no_xvb_run_starts_before_an_xvb_pool_is_chosen() {
        let conditions = RunConditions {
            pool_known: false,
            ..READY
        };
        assert_eq!(conditions.next_run(), NextRun::Wait);
    }

    #[test]
    fn no_xvb_run_is_in_progress_before_the_first_one() {
        assert!(!run_in_progress(None));
    }

    #[tokio::test]
    async fn an_unfinished_xvb_run_is_in_progress() {
        let run = tokio::spawn(std::future::pending());
        assert!(run_in_progress(Some(&run)));
    }

    #[tokio::test]
    async fn a_finished_xvb_run_is_no_longer_in_progress() {
        let mut run = tokio::spawn(async {});
        (&mut run).await.unwrap();
        assert!(!run_in_progress(Some(&run)));
    }

    // One check of XvB, which took XMRig-Proxy as its hashrate provider. Tells whether XvB
    // chooses its provider again.
    async fn check_with_xmrig_proxy(
        proxy: ProcessState,
        request: &Arc<Mutex<Option<JoinHandle<()>>>>,
    ) -> Option<bool> {
        let process = |name| {
            Arc::new(Mutex::new(Process::new(
                name,
                String::new(),
                PathBuf::new(),
            )))
        };
        let xmrig_proxy = process(ProcessName::XmrigProxy);
        xmrig_proxy.lock().unwrap().state = proxy;
        let proxy_img = Arc::new(Mutex::new(ImgProxy::new()));
        let client = client();
        let provider = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            proxy_img.clone(),
            client.clone(),
        );

        check_state_outcauses_xvb(
            &client,
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &process(ProcessName::Xvb),
            &process(ProcessName::Xmrig),
            &xmrig_proxy,
            &process(ProcessName::P2pool),
            &mut false,
            &Arc::new(Mutex::new(None)),
            request,
            &crate::disk::state::P2pool::default(),
            true,
            &Arc::new(Mutex::new(ImgXmrig::new())),
            &proxy_img,
            &Arc::new(Mutex::new(ImgP2pool::default())),
            &provider,
            &Mutex::new(None),
        )
        .await
    }

    // The API of a miner, with the request that changes its pool to `pool`.
    async fn miner_api(pool: &str) -> (mockito::ServerGuard, mockito::Mock) {
        let mut api = mockito::Server::new_async().await;
        let config = serde_json::json!({
            "pools": [{ "url": "", "user": "", "rig-id": "", "tls": false, "keepalive": false }]
        });
        api.mock("GET", "/1/config")
            .with_body(config.to_string())
            .create_async()
            .await;
        let change = api
            .mock("PUT", "/1/config")
            .match_body(mockito::Matcher::Regex(pool.to_string()))
            .create_async()
            .await;
        (api, change)
    }

    async fn sent(change: &mockito::Mock) -> bool {
        let sent = async {
            while !change.matched_async().await {
                sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), sent)
            .await
            .is_ok()
    }

    fn xvb_in(state: ProcessState) -> Process {
        let mut xvb = Process::new(ProcessName::Xvb, String::new(), PathBuf::new());
        xvb.state = state;
        xvb
    }

    // One check of `xvb`, whose XMRig-Proxy shows P2Pool while it fails to reach the XvB pool it
    // was sent to. Returns the API of XMRig-Proxy, its change to P2Pool and XMRig-Proxy.
    async fn check_with_xmrig_proxy_sent_to_xvb(
        xvb: Process,
        proxy: ProcessState,
        run: Option<JoinHandle<()>>,
    ) -> (mockito::ServerGuard, mockito::Mock, HashrateProvider) {
        let record = ImgProxy {
            sent_to: Some(Pool::XvBEurope(String::new())),
            ..ImgProxy::new()
        };
        check_with_record(xvb, proxy, run, record).await
    }

    // [check_with_xmrig_proxy_sent_to_xvb], with `record` holding what XMRig-Proxy was sent.
    async fn check_with_record(
        xvb: Process,
        proxy: ProcessState,
        run: Option<JoinHandle<()>>,
        record: ImgProxy,
    ) -> (mockito::ServerGuard, mockito::Mock, HashrateProvider) {
        let process = |name, state| {
            let mut process = Process::new(name, String::new(), PathBuf::new());
            process.state = state;
            Arc::new(Mutex::new(process))
        };
        let p2pool = crate::disk::state::P2pool::default();
        let p2pool_img = Arc::new(Mutex::new(ImgP2pool::default()));
        let port = p2pool.current_port(false, &p2pool_img.lock().unwrap());
        let (api, change) = miner_api(&format!("127.0.0.1:{port}")).await;
        let on_p2pool = PubXmrigProxyApi {
            pool: Some(Pool::P2pool(port)),
            ..PubXmrigProxyApi::new()
        };
        let proxy_img = Arc::new(Mutex::new(ImgProxy {
            api_port: api.socket_address().port(),
            ..record
        }));
        let client = crate::miscs::local_client();
        let provider = HashrateProvider::Proxy(
            Arc::new(Mutex::new(on_p2pool)),
            proxy_img.clone(),
            client.clone(),
        );
        let held = Arc::new(Mutex::new(PubXvbApi {
            current_pool: Some(Pool::P2pool(port)),
            ..PubXvbApi::new()
        }));

        check_state_outcauses_xvb(
            &client,
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &held,
            &Arc::new(Mutex::new(xvb)),
            &process(ProcessName::Xmrig, ProcessState::Dead),
            &process(ProcessName::XmrigProxy, proxy),
            &process(ProcessName::P2pool, ProcessState::Dead),
            &mut false,
            &Arc::new(Mutex::new(run)),
            &Arc::new(Mutex::new(None)),
            &p2pool,
            true,
            &Arc::new(Mutex::new(ImgXmrig::new())),
            &proxy_img,
            &p2pool_img,
            &provider,
            &Mutex::new(None),
        )
        .await;
        (api, change, provider)
    }

    fn tasks() -> usize {
        tokio::runtime::Handle::current()
            .metrics()
            .num_alive_tasks()
    }

    // Whether the check of XvB started no task that changes the pool of `miner`.
    fn unsent(miner: &HashrateProvider) -> bool {
        // The run of XvB is the only task.
        tasks() == 1 && matches!(miner.may_be_on()[..], [(Some(Pool::XvBEurope(_)), _)])
    }

    #[tokio::test]
    async fn xvb_sends_xmrig_proxy_back_to_p2pool_from_a_pool_it_has_yet_to_reach() {
        let run = Some(tokio::spawn(std::future::pending()));
        let xvb = xvb_in(ProcessState::Unresponsive);
        let (_api, change, _) =
            check_with_xmrig_proxy_sent_to_xvb(xvb, ProcessState::Alive, run).await;
        assert!(sent(&change).await);
    }

    #[tokio::test]
    async fn xvb_sends_no_pool_change_to_an_xmrig_proxy_that_is_stopping() {
        let run = Some(tokio::spawn(std::future::pending()));
        let xvb = xvb_in(ProcessState::Unresponsive);
        let (_api, _, proxy) =
            check_with_xmrig_proxy_sent_to_xvb(xvb, ProcessState::Middle, run).await;
        assert!(unsent(&proxy));
    }

    #[tokio::test]
    async fn a_stop_of_xvb_leaves_the_fallback_to_p2pool_to_the_end_of_its_loop() {
        let run = Some(tokio::spawn(std::future::pending()));
        let xvb = Mutex::new(xvb_in(ProcessState::Alive));
        Process::raise(&xvb, ProcessSignal::Stop);
        let xvb = xvb.into_inner().unwrap();
        let (_api, _, proxy) =
            check_with_xmrig_proxy_sent_to_xvb(xvb, ProcessState::Alive, run).await;
        assert!(unsent(&proxy));
    }

    #[tokio::test]
    async fn xvb_sends_its_miner_back_to_p2pool_when_it_leaves_the_alive_state_between_two_runs() {
        let xvb = xvb_in(ProcessState::Failed);
        let (_api, change, _) =
            check_with_xmrig_proxy_sent_to_xvb(xvb, ProcessState::Alive, None).await;
        assert!(sent(&change).await);
    }

    #[tokio::test]
    async fn xvb_sends_back_to_p2pool_a_miner_with_an_unanswered_change_from_the_xvb_pool() {
        let xvb = xvb_in(ProcessState::Failed);
        let xvb_pool = Some(Pool::XvBEurope(String::new()));
        let unanswered = with_an_unanswered_change(xvb_pool, Pool::P2pool(3333));
        let (_api, change, _) = check_with_record(xvb, ProcessState::Alive, None, unanswered).await;
        assert!(sent(&change).await);
    }

    #[test]
    fn xvb_follows_the_console_of_its_miner_while_its_requests_to_the_xvb_api_fail() {
        let xvb = xvb(ProcessState::Failed);
        assert!(follows_console(&xvb.lock().unwrap()));
    }

    #[test]
    fn xvb_forgets_the_pool_of_its_previous_provider_when_the_new_one_shows_none() {
        // The console of XMRig-Proxy wrote its pool.
        let api = Mutex::new(PubXvbApi {
            current_pool: Some(Pool::P2pool(3333)),
            ..PubXvbApi::new()
        });
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            client(),
        );
        let proxy = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(ImgProxy::new())),
            client(),
        );
        choose_provider(false, &api, &miner(xmrig), &miner(proxy));
        assert_eq!(api.lock().unwrap().current_pool, None);
    }

    #[test]
    fn xvb_takes_the_pool_of_its_miner_at_its_start() {
        // The pool that XvB held when it was stopped.
        let api = Mutex::new(PubXvbApi {
            current_pool: Some(Pool::XvBEurope(String::new())),
            ..PubXvbApi::new()
        });
        let on_p2pool = PubXmrigApi {
            pool: Some(Pool::P2pool(3333)),
            ..PubXmrigApi::new()
        };
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(on_p2pool)),
            Arc::new(Mutex::new(ImgXmrig::new())),
            client(),
        );
        let proxy = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(ImgProxy::new())),
            client(),
        );
        choose_provider(false, &api, &miner(xmrig), &miner(proxy));
        let held = api.lock().unwrap().current_pool.clone();
        assert!(matches!(held, Some(Pool::P2pool(_))), "{held:?}");
    }

    #[tokio::test]
    async fn an_xmrig_proxy_change_cancels_the_xvb_request_in_flight() {
        let request = Arc::new(Mutex::new(Some(tokio::spawn(std::future::pending()))));
        check_with_xmrig_proxy(ProcessState::Dead, &request).await;
        let ended = request
            .lock()
            .unwrap()
            .as_ref()
            .map(JoinHandle::is_finished);
        assert_eq!(ended, Some(true));
    }

    #[tokio::test]
    async fn xvb_keeps_xmrig_proxy_as_its_provider_while_it_has_no_pool() {
        let request = Arc::new(Mutex::new(None));
        let changes_to = check_with_xmrig_proxy(ProcessState::NotMining, &request).await;
        assert_eq!(changes_to, None);
    }

    #[tokio::test]
    async fn xvb_changes_to_xmrig_once_xmrig_proxy_stopped() {
        let request = Arc::new(Mutex::new(None));
        let changes_to = check_with_xmrig_proxy(ProcessState::Dead, &request).await;
        assert_eq!(changes_to, Some(false));
    }

    #[test]
    fn a_reset_of_the_xvb_stats_keeps_the_time_of_its_pool_check() {
        let pool_checked = Some(std::time::Instant::now());
        let api = Arc::new(Mutex::new(PubXvbApi {
            pool_checked,
            ..PubXvbApi::new()
        }));
        reset_data_xvb(&api, &Arc::new(Mutex::new(PubXvbApi::new())));
        assert_eq!(api.lock().unwrap().pool_checked, pool_checked);
    }

    #[test]
    fn the_console_readers_get_the_timeframe_set_in_the_ui() {
        let mut gui = PubXvbApi::new();
        gui.algo_config.timeframe = Duration::from_mins(30);
        let mut api = PubXvbApi::new();
        PubXvbApi::combine_gui_pub_api(&mut gui, &mut api);
        assert_eq!(api.algo_config.timeframe, Duration::from_mins(30));
        assert_eq!(gui.algo_config.timeframe, Duration::from_mins(30));
    }

    #[test]
    fn the_values_that_the_algorithm_keeps_between_its_runs_outlive_a_refresh_of_the_gui_api() {
        let mut gui = PubXvbApi::new();
        let ended = std::time::Instant::now();
        let samples = &mut gui.p2pool_sent_last_hour_samples;
        samples.push(ended, 5 * MINUTE, 1200.0);
        gui.stats_priv.time_donated = 60.0;
        let mut api = PubXvbApi::new();
        PubXvbApi::combine_gui_pub_api(&mut gui, &mut api);
        assert_eq!(gui.p2pool_sent_last_hour_samples.average(ended), 100.0);
        let (gui, api) = (Mutex::new(gui), Mutex::new(api));
        show_private_stats(&gui, &api);
        assert_eq!(gui.lock().unwrap().stats_priv.time_donated, 60.0);
    }

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn an_hour_of_xvb_runs_averages_the_hashrate_they_sent_to_p2pool() {
        let start = std::time::Instant::now();
        let mut samples = SamplesAverageHour::default();
        samples.push(start + 30 * MINUTE, 30 * MINUTE, 1000.0);
        samples.push(start + 60 * MINUTE, 30 * MINUTE, 2000.0);
        assert_eq!(samples.average(start + 60 * MINUTE), 1500.0);
    }

    #[test]
    fn the_time_of_the_last_hour_without_an_xvb_run_counts_as_zero() {
        let start = std::time::Instant::now();
        let mut samples = SamplesAverageHour::default();
        samples.push(start + 5 * MINUTE, 5 * MINUTE, 1200.0);
        assert_eq!(samples.average(start + 5 * MINUTE), 100.0);
    }

    #[test]
    fn an_xvb_run_partly_inside_the_last_hour_counts_for_that_part() {
        let start = std::time::Instant::now();
        let mut samples = SamplesAverageHour::default();
        samples.push(start + 10 * MINUTE, 10 * MINUTE, 3600.0);
        // The last five minutes of the run are inside the hour.
        assert_eq!(samples.average(start + 65 * MINUTE), 300.0);
    }

    #[test]
    fn an_xvb_run_that_ended_more_than_an_hour_ago_counts_for_nothing() {
        let start = std::time::Instant::now();
        let mut samples = SamplesAverageHour::default();
        samples.push(start + 5 * MINUTE, 5 * MINUTE, 1200.0);
        assert_eq!(samples.average(start + 66 * MINUTE), 0.0);
    }

    #[test]
    fn the_sample_of_an_xvb_run_is_dropped_once_a_run_ends_an_hour_after_it() {
        let start = std::time::Instant::now();
        let mut samples = SamplesAverageHour::default();
        samples.push(start + 5 * MINUTE, 5 * MINUTE, 1200.0);
        samples.push(start + 66 * MINUTE, 5 * MINUTE, 1200.0);
        assert_eq!(samples.0.len(), 1);
    }

    #[test]
    fn a_reset_of_the_xvb_stats_keeps_its_hashrate_provider() {
        let api = Arc::new(Mutex::new(PubXvbApi {
            proxy_provides: true,
            ..PubXvbApi::new()
        }));
        reset_data_xvb(&api, &Arc::new(Mutex::new(PubXvbApi::new())));
        assert!(api.lock().unwrap().proxy_provides);
    }

    #[test]
    fn xvb_chooses_its_hashrate_provider_for_the_console_reader_of_xmrig_too() {
        let api = Mutex::new(PubXvbApi::new());
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            client(),
        );
        let proxy = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(ImgProxy::new())),
            client(),
        );
        let (xmrig, proxy) = (miner(xmrig), miner(proxy));
        let chosen = choose_provider(true, &api, &xmrig, &proxy);
        assert!(matches!(chosen, HashrateProvider::Proxy(..)));
        assert!(api.lock().unwrap().proxy_provides);
        let chosen = choose_provider(false, &api, &xmrig, &proxy);
        assert!(matches!(chosen, HashrateProvider::Xmrig(..)));
        assert!(!api.lock().unwrap().proxy_provides);
    }

    #[test]
    fn xvb_holds_the_pool_of_xmrig_proxy_once_it_provides_its_hashrate() {
        // XMRig printed its connection to XMRig-Proxy last.
        let api = Mutex::new(PubXvbApi {
            current_pool: Some(Pool::XmrigProxy(3355)),
            ..PubXvbApi::new()
        });
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            client(),
        );
        let on_p2pool = PubXmrigProxyApi {
            pool: Some(Pool::P2pool(3333)),
            ..PubXmrigProxyApi::new()
        };
        let proxy = HashrateProvider::Proxy(
            Arc::new(Mutex::new(on_p2pool)),
            Arc::new(Mutex::new(ImgProxy::new())),
            client(),
        );
        choose_provider(true, &api, &miner(xmrig), &miner(proxy));
        let held = api.lock().unwrap().current_pool.clone();
        assert!(matches!(held, Some(Pool::P2pool(_))), "{held:?}");
    }

    // A miner whose API shows the same in both of its copies.
    fn miner(provider: HashrateProvider) -> Miner {
        Miner {
            watched: provider.clone(),
            provider,
        }
    }

    #[test]
    fn xvb_takes_the_pool_of_its_miner_from_the_api_copy_that_the_miner_watchdog_writes() {
        let api = Mutex::new(PubXvbApi::new());
        let xmrig = miner(HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            Arc::new(Mutex::new(ImgXmrig::new())),
            client(),
        ));
        let showing = |pool| {
            let shown = PubXmrigProxyApi {
                pool,
                ..PubXmrigProxyApi::new()
            };
            HashrateProvider::Proxy(
                Arc::new(Mutex::new(shown)),
                Arc::new(Mutex::new(ImgProxy::new())),
                client(),
            )
        };
        // The helper loop has yet to copy the pool of XMRig-Proxy for the provider.
        let proxy = Miner {
            provider: showing(None),
            watched: showing(Some(Pool::P2pool(3333))),
        };
        choose_provider(true, &api, &xmrig, &proxy);
        let held = api.lock().unwrap().current_pool.clone();
        assert!(matches!(held, Some(Pool::P2pool(_))), "{held:?}");
    }

    fn xvb(state: ProcessState) -> Mutex<Process> {
        Mutex::new(xvb_in(state))
    }

    #[test]
    fn a_start_of_xvb_ends_with_a_check_of_its_pool() {
        let xvb = xvb(ProcessState::Middle);
        finish_start(
            &xvb,
            ProcessState::NotMining,
            Pool::XvBEurope(String::new()),
        );
        let xvb = xvb.lock().unwrap();
        assert!(matches!(
            xvb.signal,
            ProcessSignal::UpdatePools(Pool::XvBEurope(_))
        ));
        assert_eq!(xvb.state, ProcessState::NotMining);
    }

    #[test]
    fn a_stop_raised_while_xvb_starts_is_left_for_its_loop() {
        let xvb = xvb(ProcessState::Middle);
        Process::raise(&xvb, ProcessSignal::Stop);
        finish_start(
            &xvb,
            ProcessState::NotMining,
            Pool::XvBEurope(String::new()),
        );
        let xvb = xvb.lock().unwrap();
        assert_eq!(xvb.signal, ProcessSignal::Stop);
        // The loop reads its signal in every state but NotMining.
        assert_eq!(xvb.state, ProcessState::Middle);
    }

    #[tokio::test]
    async fn xvb_checks_its_pool_again_until_it_answers() {
        let xvb = xvb(ProcessState::Unresponsive);
        let checks = Mutex::new(0);
        let (xvb, checks) = (&xvb, &checks);
        let check = move || async move {
            let mut checks = checks.lock().unwrap();
            *checks += 1;
            if *checks == 2 {
                xvb.lock().unwrap().state = ProcessState::Syncing;
            }
        };
        retry_pool(xvb, Duration::from_millis(1), check).await;
        assert_eq!(*checks.lock().unwrap(), 2);
        retry_pool(xvb, Duration::from_millis(1), check).await;
        assert_eq!(*checks.lock().unwrap(), 2);
    }

    #[tokio::test]
    async fn xvb_makes_no_check_of_its_pool_once_it_left_the_offline_state() {
        let xvb = xvb(ProcessState::Unresponsive);
        let checks = Mutex::new(0);
        let (xvb, checks) = (&xvb, &checks);
        let check = move || async move {
            *checks.lock().unwrap() += 1;
        };
        // Another check of the pool ends during the pause.
        let another = async {
            xvb.lock().unwrap().state = ProcessState::Alive;
        };
        tokio::join!(retry_pool(xvb, Duration::from_millis(1), check), another);
        assert_eq!(*checks.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn a_new_check_of_the_xvb_pool_cancels_the_previous_one() {
        let (running, ended) = tokio::sync::oneshot::channel::<()>();
        let previous = tokio::spawn(async move {
            let _running = running;
            std::future::pending::<()>().await;
        });
        let slot = Mutex::new(Some(previous));
        replace_check(&slot, tokio::spawn(async {}));
        let ended = tokio::time::timeout(Duration::from_secs(1), ended).await;
        assert!(ended.expect("the previous check still runs").is_err());
    }

    // A stop of XvB that takes its hashrate from XMRig-Proxy. Tells whether XMRig-Proxy is sent
    // to P2Pool.
    async fn stop_with_xmrig_proxy(state: ProcessState, sent_to: Option<Pool>) -> bool {
        let sent = ImgProxy {
            sent_to,
            ..ImgProxy::new()
        };
        stop_with_record(state, sent).await
    }

    // [stop_with_xmrig_proxy], with `sent` holding what XMRig-Proxy was sent.
    async fn stop_with_record(state: ProcessState, sent: ImgProxy) -> bool {
        let (api, change) = miner_api("127.0.0.1:3333").await;
        let img = ImgProxy {
            api_port: api.socket_address().port(),
            ..sent
        };
        let provider = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(img)),
            crate::miscs::local_client(),
        );
        let running = Arc::new(());
        let task = || {
            let running = running.clone();
            Mutex::new(Some(tokio::spawn(async move {
                std::future::pending::<()>().await;
                drop(running);
            })))
        };
        let (run, check) = (task(), task());
        leave_xvb_pool(
            &[&run, &check],
            &[(&Mutex::new(xmrig_proxy(state)), &provider)],
            Pool::P2pool(3333),
            &Mutex::new(PubXvbApi::new()),
        )
        .await;
        assert_eq!(Arc::strong_count(&running), 1, "a task still runs");
        change.matched_async().await
    }

    #[tokio::test]
    async fn a_cancelled_task_stays_known_as_ended() {
        let task = Mutex::new(Some(tokio::spawn(std::future::pending())));
        for _ in 0..2 {
            cancel(&[&task]).await;
            let ended = task.lock().unwrap().as_ref().map(JoinHandle::is_finished);
            assert_eq!(ended, Some(true));
        }
    }

    // Puts in `slot` a run that is past its last wait when it is cancelled: it still makes
    // `change`.
    async fn run_past_its_last_wait(
        slot: &Arc<Mutex<Option<JoinHandle<()>>>>,
        change: impl FnOnce() + Send + 'static,
    ) {
        let (started, running) = tokio::sync::oneshot::channel();
        let run = enc!((slot) async move {
            started.send(()).unwrap();
            // The cancel takes the run from its slot first.
            (0..2000).find(|_| {
                thread::sleep(Duration::from_millis(1));
                slot.lock().unwrap().is_none()
            });
            change();
        });
        slot.lock().unwrap().replace(tokio::spawn(run));
        running.await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_miner_sent_to_the_xvb_pool_by_a_run_that_a_stop_cancels_is_sent_back_to_p2pool() {
        let (api, change) = miner_api("127.0.0.1:3333").await;
        let img = Arc::new(Mutex::new(ImgProxy {
            api_port: api.socket_address().port(),
            ..ImgProxy::new()
        }));
        let provider = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            img.clone(),
            crate::miscs::local_client(),
        );
        let run = Arc::new(Mutex::new(None));
        run_past_its_last_wait(&run, move || {
            img.lock().unwrap().sent_to = Some(Pool::XvBEurope(String::new()));
        })
        .await;
        leave_xvb_pool(
            &[&run],
            &[(&Mutex::new(xmrig_proxy(ProcessState::Alive)), &provider)],
            Pool::P2pool(3333),
            &Mutex::new(PubXvbApi::new()),
        )
        .await;
        assert!(change.matched_async().await);
    }

    #[tokio::test]
    async fn a_miner_that_lost_the_xvb_pool_is_sent_back_to_p2pool_when_xvb_stops() {
        let xvb_pool = Some(Pool::XvBEurope(String::new()));
        assert!(stop_with_xmrig_proxy(ProcessState::NotMining, xvb_pool).await);
    }

    #[tokio::test]
    async fn a_miner_on_the_xvb_pool_is_sent_back_to_p2pool_when_xvb_stops() {
        let xvb_pool = Some(Pool::XvBEurope(String::new()));
        assert!(stop_with_xmrig_proxy(ProcessState::Alive, xvb_pool).await);
    }

    #[tokio::test]
    async fn a_miner_that_xvb_did_not_send_to_its_pool_keeps_its_pool_when_xvb_stops() {
        assert!(!stop_with_xmrig_proxy(ProcessState::Alive, None).await);
    }

    #[tokio::test]
    async fn each_miner_on_the_xvb_pool_is_sent_back_to_p2pool_when_xvb_stops() {
        let xvb_pool = || Some(Pool::XvBEurope(String::new()));
        for xmrig_sent_to in [xvb_pool(), None] {
            let (xmrig_api, xmrig_change) = miner_api("127.0.0.1:3333").await;
            let (proxy_api, proxy_change) = miner_api("127.0.0.1:3333").await;
            let xmrig_img = ImgXmrig {
                api_port: xmrig_api.socket_address().port(),
                sent_to: xmrig_sent_to.clone(),
                ..ImgXmrig::new()
            };
            let proxy_img = ImgProxy {
                api_port: proxy_api.socket_address().port(),
                sent_to: xvb_pool(),
                ..ImgProxy::new()
            };
            let client = crate::miscs::local_client();
            let xmrig = HashrateProvider::Xmrig(
                Arc::new(Mutex::new(PubXmrigApi::new())),
                Arc::new(Mutex::new(xmrig_img)),
                client.clone(),
            );
            let proxy = HashrateProvider::Proxy(
                Arc::new(Mutex::new(PubXmrigProxyApi::new())),
                Arc::new(Mutex::new(proxy_img)),
                client,
            );
            let mut xmrig_process = Process::new(ProcessName::Xmrig, String::new(), PathBuf::new());
            xmrig_process.state = ProcessState::Alive;
            let miners = [
                (&Mutex::new(xmrig_process), &xmrig),
                (&Mutex::new(xmrig_proxy(ProcessState::Alive)), &proxy),
            ];
            let task = Mutex::new(Some(tokio::spawn(std::future::pending())));
            let (xvb, gui_api) = (xvb(ProcessState::Middle), Mutex::new(PubXvbApi::new()));
            let p2pool = || Pool::P2pool(3333);
            end_loop(&xvb, &[&task], &miners, p2pool, &gui_api, TRIES.0, TRIES.1).await;
            let cancelled = task.lock().unwrap().as_ref().map(JoinHandle::is_finished);
            assert_eq!(cancelled, Some(true));
            let xmrig_left = xmrig_change.matched_async().await;
            assert_eq!(xmrig_left, xmrig_sent_to.is_some());
            assert!(proxy_change.matched_async().await);
        }
    }

    // The pause and the time limit of the tries of [end_loop].
    const TRIES: (Duration, Duration) = (Duration::from_millis(10), Duration::from_millis(300));

    #[tokio::test]
    async fn xvb_ends_once_its_miner_left_the_xvb_pool() {
        for (signal, end_state, kept) in [
            (ProcessSignal::Stop, ProcessState::Dead, ProcessSignal::None),
            (
                ProcessSignal::Restart,
                ProcessState::Waiting,
                ProcessSignal::Restart,
            ),
        ] {
            let xvb = Arc::new(xvb(ProcessState::Alive));
            Process::raise(&xvb, signal);
            let mut api = mockito::Server::new_async().await;
            let config = serde_json::json!({
                "pools": [{ "url": "", "user": "", "rig-id": "", "tls": false, "keepalive": false }]
            });
            let config = api.mock("GET", "/1/config").with_body(config.to_string());
            config.create_async().await;
            let gui_api = Arc::new(Mutex::new(PubXvbApi::new()));
            let said_stopped = enc!((gui_api) move || {
                gui_api.lock().unwrap().output.contains("XvB stopped")
            });
            // The state of XvB and whether it said it stopped, as XMRig-Proxy takes the change.
            let at_change = Arc::new(Mutex::new(None));
            let change = api.mock("PUT", "/1/config");
            let change =
                change.with_body_from_request(enc!((xvb, at_change, said_stopped) move |_| {
                    *at_change.lock().unwrap() = Some((xvb.lock().unwrap().state, said_stopped()));
                    Vec::new()
                }));
            change.create_async().await;
            let provider = xmrig_proxy_on_the_xvb_pool(&api);
            let miner = Arc::new(Mutex::new(xmrig_proxy(ProcessState::Alive)));
            let interrupted = signal_interrupt(
                &xvb,
                &miner,
                &Arc::new(Mutex::new(Process::new(
                    ProcessName::P2pool,
                    String::new(),
                    PathBuf::new(),
                ))),
                Instant::now(),
                &client(),
                &Arc::new(Mutex::new(PubXvbApi::new())),
                &gui_api,
                &crate::disk::state::P2pool::default(),
                &crate::disk::state::Xmrig::default(),
                &crate::disk::state::XmrigProxy::default(),
                true,
                &Arc::new(Mutex::new(ImgXmrig::new())),
                &Arc::new(Mutex::new(ImgProxy::new())),
                &Arc::new(Mutex::new(ImgP2pool::new())),
                &provider,
                &Mutex::new(None),
                &Arc::new(Mutex::new(None)),
            );
            assert!(interrupted);
            let miners = [(&*miner, &provider)];
            let p2pool = || Pool::P2pool(3333);
            end_loop(&xvb, &[], &miners, p2pool, &gui_api, TRIES.0, TRIES.1).await;
            let at_change = at_change.lock().unwrap().take();
            assert_eq!(at_change, Some((ProcessState::Middle, false)));
            assert_eq!(said_stopped(), end_state == ProcessState::Dead);
            let xvb = xvb.lock().unwrap();
            assert_eq!((xvb.state, xvb.signal.clone()), (end_state, kept));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_stopped_xvb_tries_again_to_send_a_refusing_miner_back_to_p2pool() {
        let (_api, _, miner, provider, gui_api) = refusing_xmrig_proxy().await;
        let xvb = xvb(ProcessState::Alive);
        Process::raise(&xvb, ProcessSignal::Stop);
        let miners = [(&*miner, &provider)];
        let p2pool = || Pool::P2pool(3333);
        let stop = end_loop(
            &xvb,
            &[],
            &miners,
            p2pool,
            &gui_api,
            LEAVE_RETRY,
            LEAVE_LIMIT,
        );
        let stopped = tokio::time::timeout(LEAVE_LIMIT * 2, stop).await;
        stopped.expect("the tries go on");
        let console = &gui_api.lock().unwrap().output;
        assert!(console.matches("Failure").count() > 1, "{console}");
        assert_eq!(xvb.lock().unwrap().state, ProcessState::Dead);
    }

    // XMRig-Proxy sent to the XvB pool, whose API refuses a pool change. Returns the API, its
    // refusals, XMRig-Proxy, its provider and the GUI API of XvB.
    async fn refusing_xmrig_proxy() -> (
        mockito::ServerGuard,
        mockito::Mock,
        Arc<Mutex<Process>>,
        HashrateProvider,
        Arc<Mutex<PubXvbApi>>,
    ) {
        let mut api = mockito::Server::new_async().await;
        let refusals = api.mock("GET", "/1/config").with_status(403);
        let refusals = refusals.create_async().await;
        let provider = xmrig_proxy_on_the_xvb_pool(&api);
        let miner = Arc::new(Mutex::new(xmrig_proxy(ProcessState::Alive)));
        let gui_api = Arc::new(Mutex::new(PubXvbApi::new()));
        (api, refusals, miner, provider, gui_api)
    }

    fn xmrig_proxy_on_the_xvb_pool(api: &mockito::ServerGuard) -> HashrateProvider {
        let img = ImgProxy {
            api_port: api.socket_address().port(),
            sent_to: Some(Pool::XvBEurope(String::new())),
            ..ImgProxy::new()
        };
        HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            Arc::new(Mutex::new(img)),
            crate::miscs::local_client(),
        )
    }

    fn with_an_unanswered_change(answered: Option<Pool>, unanswered: Pool) -> ImgProxy {
        let now = std::time::Instant::now();
        ImgProxy {
            sent_to: answered,
            sent_at: now - Duration::from_secs(5),
            unanswered: vec![crate::helper::xrig::Unanswered::new(unanswered, now)],
            ..ImgProxy::new()
        }
    }

    #[tokio::test]
    async fn a_miner_whose_last_pool_change_has_no_answer_is_sent_to_p2pool_when_xvb_stops() {
        let xvb_pool = Some(Pool::XvBEurope(String::new()));
        let sent = with_an_unanswered_change(xvb_pool, Pool::P2pool(3333));
        assert!(stop_with_record(ProcessState::Alive, sent).await);
    }

    #[tokio::test]
    async fn a_miner_with_an_unanswered_change_between_other_pools_keeps_its_pool_when_xvb_stops() {
        let sent = with_an_unanswered_change(None, Pool::P2pool(3333));
        assert!(!stop_with_record(ProcessState::Alive, sent).await);
    }

    #[tokio::test]
    async fn a_miner_that_is_stopping_gets_no_pool_change_when_xvb_stops() {
        let xvb_pool = Some(Pool::XvBEurope(String::new()));
        assert!(!stop_with_xmrig_proxy(ProcessState::Middle, xvb_pool).await);
    }

    // One check of XvB as XMRig-Proxy starts to provide its hashrate. XMRig was sent to `sent_to`
    // and `run` puts the run of XvB in its slot. Returns the API of XMRig, its change to P2Pool,
    // whether XvB chooses its provider again and the GUI API of XvB.
    async fn check_as_xmrig_proxy_takes_over(
        sent_to: Option<Pool>,
        run: impl AsyncFnOnce(&Arc<Mutex<Option<JoinHandle<()>>>>, Arc<Mutex<ImgXmrig>>),
        leaving: &Mutex<Option<JoinHandle<()>>>,
    ) -> (
        mockito::ServerGuard,
        mockito::Mock,
        Option<bool>,
        Arc<Mutex<PubXvbApi>>,
    ) {
        let process = |name, state| {
            let mut process = Process::new(name, String::new(), PathBuf::new());
            process.state = state;
            Arc::new(Mutex::new(process))
        };
        let p2pool = crate::disk::state::P2pool::default();
        let p2pool_img = Arc::new(Mutex::new(ImgP2pool::default()));
        let port = p2pool.current_port(false, &p2pool_img.lock().unwrap());
        let (api, change) = miner_api(&format!("127.0.0.1:{port}")).await;
        let xmrig_img = Arc::new(Mutex::new(ImgXmrig {
            api_port: api.socket_address().port(),
            sent_to,
            ..ImgXmrig::new()
        }));
        let client = crate::miscs::local_client();
        let xmrig = HashrateProvider::Xmrig(
            Arc::new(Mutex::new(PubXmrigApi::new())),
            xmrig_img.clone(),
            client.clone(),
        );
        let handle_algo = Arc::new(Mutex::new(None));
        run(&handle_algo, xmrig_img.clone()).await;
        let gui_api = Arc::new(Mutex::new(PubXvbApi::new()));

        let chooses_again = check_state_outcauses_xvb(
            &client,
            &gui_api,
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &process(ProcessName::Xvb, ProcessState::Alive),
            &process(ProcessName::Xmrig, ProcessState::Alive),
            &process(ProcessName::XmrigProxy, ProcessState::Alive),
            &process(ProcessName::P2pool, ProcessState::Dead),
            &mut false,
            &handle_algo,
            &Arc::new(Mutex::new(None)),
            &p2pool,
            false,
            &xmrig_img,
            &Arc::new(Mutex::new(ImgProxy::new())),
            &p2pool_img,
            &xmrig,
            leaving,
        )
        .await;
        (api, change, chooses_again, gui_api)
    }

    #[tokio::test]
    async fn xmrig_on_the_xvb_pool_is_sent_back_to_p2pool_once_xmrig_proxy_provides_the_hashrate() {
        let xvb_pool = Some(Pool::XvBEurope(String::new()));
        let (_api, change, chooses_again, _) =
            check_as_xmrig_proxy_takes_over(xvb_pool, async |_, _| (), &Mutex::new(None)).await;
        assert_eq!(chooses_again, Some(true));
        assert!(sent(&change).await);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn xmrig_sent_to_the_xvb_pool_by_the_run_that_xmrig_proxy_ends_is_sent_back_to_p2pool() {
        let run = async |slot: &_, xmrig: Arc<Mutex<ImgXmrig>>| {
            let change = move || {
                xmrig.lock().unwrap().sent_to = Some(Pool::XvBEurope(String::new()));
            };
            run_past_its_last_wait(slot, change).await
        };
        let (_api, change, ..) =
            check_as_xmrig_proxy_takes_over(None, run, &Mutex::new(None)).await;
        assert!(sent(&change).await);
    }

    #[tokio::test]
    async fn xmrig_that_refuses_to_leave_the_xvb_pool_as_xmrig_proxy_takes_over_gets_another_try() {
        let xvb_pool = Some(Pool::XvBEurope(String::new()));
        let leaving = Mutex::new(None);
        let (mut api, .., gui_api) =
            check_as_xmrig_proxy_takes_over(xvb_pool, async |_, _| (), &leaving).await;
        // The API refuses a request that it does not expect.
        api.reset();
        let refused = async {
            while !gui_api.lock().unwrap().output.contains("Failure") {
                sleep(Duration::from_millis(1)).await;
            }
        };
        let refused = tokio::time::timeout(Duration::from_secs(2), refused).await;
        refused.expect("XMRig was not asked to leave the XvB pool");
        let leaving = leaving.lock().unwrap();
        assert!(leaving.as_ref().is_some_and(|task| !task.is_finished()));
    }

    #[tokio::test]
    async fn the_next_try_to_leave_the_xvb_pool_takes_the_port_p2pool_listens_on() {
        let (mut api, change) = miner_api("127.0.0.1:3334").await;
        let refusal = api.mock("PUT", "/1/config");
        let refusal = refusal.match_body(mockito::Matcher::Regex("127.0.0.1:3333".to_string()));
        let refusal = refusal.with_status(400).create_async().await;
        let provider = xmrig_proxy_on_the_xvb_pool(&api);
        let miner = Arc::new(Mutex::new(xmrig_proxy(ProcessState::Alive)));
        let mut p2pool = Process::new(ProcessName::P2pool, String::new(), PathBuf::new());
        p2pool.state = ProcessState::Alive;
        let img = Arc::new(Mutex::new(ImgP2pool {
            stratum_port: 3333,
            ..ImgP2pool::new()
        }));
        let state = crate::disk::state::P2pool::default();
        let p2pool = current_p2pool(&state, &Arc::new(Mutex::new(p2pool)), &img);
        let gui_api = Arc::new(Mutex::new(PubXvbApi::new()));
        let pause = Duration::from_millis(10);
        retry_leave(
            &Mutex::new(None),
            &Mutex::new(None),
            pause,
            &miner,
            &provider,
            p2pool,
            &gui_api,
        );
        assert!(sent(&refusal).await);
        // P2Pool restarted on another port.
        img.lock().unwrap().stratum_port = 3334;
        assert!(sent(&change).await);
    }

    #[tokio::test]
    async fn a_run_starts_once_the_leave_task_of_its_miner_ended() {
        let leaving = Arc::new(Mutex::new(Some(tokio::spawn(std::future::pending()))));
        let (started, ended_first) = tokio::sync::oneshot::channel();
        let run = enc!((leaving) async move {
            let ended = leaving.lock().unwrap().as_ref().is_some_and(JoinHandle::is_finished);
            started.send(ended).unwrap();
        });
        let algo = Mutex::new(None);
        start_run(&leaving, &algo, run).await;
        assert!(algo.lock().unwrap().is_some());
        assert!(ended_first.await.unwrap());
    }

    // Puts a new leave task in its slot once dropped, as [retry_leave] can while [start_run]
    // cancels the task of the slot.
    struct LeaveAgain(Arc<Mutex<Option<JoinHandle<()>>>>);

    impl Drop for LeaveAgain {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = Some(tokio::spawn(std::future::pending()));
        }
    }

    #[tokio::test]
    async fn a_run_starts_once_the_leave_task_started_meanwhile_ended() {
        let leaving = Arc::new(Mutex::new(None));
        let again = LeaveAgain(leaving.clone());
        let task = tokio::spawn(async move {
            let _again = again;
            std::future::pending::<()>().await;
        });
        *leaving.lock().unwrap() = Some(task);
        let (started, ended_first) = tokio::sync::oneshot::channel();
        let run = enc!((leaving) async move {
            let ended = leaving.lock().unwrap().as_ref().is_some_and(JoinHandle::is_finished);
            started.send(ended).unwrap();
        });
        start_run(&leaving, &Mutex::new(None), run).await;
        assert!(ended_first.await.unwrap());
    }

    #[tokio::test]
    async fn no_leave_task_starts_while_a_run_is_in_progress() {
        let (_api, _, miner, provider, gui_api) = refusing_xmrig_proxy().await;
        let run = Mutex::new(Some(tokio::spawn(std::future::pending())));
        let leaving = Mutex::new(None);
        let p2pool = || Pool::P2pool(3333);
        retry_leave(
            &leaving,
            &run,
            LEAVE_RETRY,
            &miner,
            &provider,
            p2pool,
            &gui_api,
        );
        assert!(leaving.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn the_run_of_one_miner_keeps_the_leave_task_of_the_other() {
        let tasks: [Arc<Mutex<Option<JoinHandle<()>>>>; 2] = Default::default();
        *leave_task(&tasks, false).lock().unwrap() = Some(tokio::spawn(std::future::pending()));
        start_run(leave_task(&tasks, true), &Mutex::new(None), async {}).await;
        let xmrig = leave_task(&tasks, false).lock().unwrap();
        assert!(xmrig.as_ref().is_some_and(|task| !task.is_finished()));
    }

    #[tokio::test]
    async fn a_miner_that_refuses_to_leave_the_xvb_pool_gets_one_try_at_a_time() {
        let (_api, refusals, miner, provider, gui_api) = refusing_xmrig_proxy().await;
        let leaving = Mutex::new(None);
        let retry = || {
            retry_leave(
                &leaving,
                &Mutex::new(None),
                Duration::from_secs(60),
                &miner,
                &provider,
                || Pool::P2pool(3333),
                &gui_api,
            )
        };
        retry();
        assert!(sent(&refusals).await);
        let trying = tasks();
        retry();
        assert_eq!(tasks(), trying);
    }

    #[tokio::test]
    async fn a_miner_that_refused_to_leave_the_xvb_pool_gets_another_try_after_a_pause() {
        let (_api, refusals, miner, provider, gui_api) = refusing_xmrig_proxy().await;
        let refusals = refusals.expect_at_least(2);
        let (pause, p2pool) = (Duration::from_millis(10), || Pool::P2pool(3333));
        retry_leave(
            &Mutex::new(None),
            &Mutex::new(None),
            pause,
            &miner,
            &provider,
            p2pool,
            &gui_api,
        );
        assert!(sent(&refusals).await);
    }

    #[tokio::test]
    async fn a_miner_that_left_the_xvb_pool_gets_no_other_try() {
        let (api, change) = miner_api("127.0.0.1:3333").await;
        let provider = xmrig_proxy_on_the_xvb_pool(&api);
        let miner = Arc::new(Mutex::new(xmrig_proxy(ProcessState::Alive)));
        let gui_api = Arc::new(Mutex::new(PubXvbApi::new()));
        let leaving = Mutex::new(None);
        let (pause, p2pool) = (Duration::from_millis(10), || Pool::P2pool(3333));
        retry_leave(
            &leaving,
            &Mutex::new(None),
            pause,
            &miner,
            &provider,
            p2pool,
            &gui_api,
        );
        let leaving = leaving.lock().unwrap().take().unwrap();
        let left = tokio::time::timeout(Duration::from_secs(2), leaving).await;
        left.expect("the tries go on").unwrap();
        change.assert_async().await;
    }

    #[test]
    fn the_private_stats_of_xvb_leave_the_public_api_free_while_they_wait_for_the_gui_api() {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let gui = Mutex::new(PubXvbApi::new());
        let api = Mutex::new(PubXvbApi::new());
        let poison = || {
            let _held = gui.lock().unwrap();
            panic!("poisons the GUI API");
        };
        catch_unwind(AssertUnwindSafe(poison)).unwrap_err();
        // The lock of the GUI API now panics, which poisons each mutex held at that time.
        let show = || show_private_stats(&gui, &api);
        catch_unwind(AssertUnwindSafe(show)).unwrap_err();
        assert!(!api.is_poisoned());
    }

    #[test]
    fn xvb_waits_while_it_checks_its_pool() {
        let xvb = xvb(ProcessState::Alive);
        xvb.lock().unwrap().signal = ProcessSignal::UpdatePools(Pool::XvBEurope(String::new()));
        assert_eq!(take_pool_check(&xvb), Some(true));
        let xvb = xvb.lock().unwrap();
        assert_eq!(xvb.signal, ProcessSignal::None);
        assert_eq!(xvb.state, ProcessState::Waiting);
    }

    #[test]
    fn a_stop_raised_as_xvb_takes_the_check_of_its_pool_is_left_for_its_loop() {
        let xvb = xvb(ProcessState::Alive);
        Process::raise(&xvb, ProcessSignal::Stop);
        assert_eq!(take_pool_check(&xvb), None);
        let xvb = xvb.lock().unwrap();
        assert_eq!(xvb.signal, ProcessSignal::Stop);
        assert_eq!(xvb.state, ProcessState::Middle);
    }

    fn xmrig_proxy(state: ProcessState) -> Process {
        let mut xmrig_proxy = Process::new(ProcessName::XmrigProxy, String::new(), PathBuf::new());
        xmrig_proxy.state = state;
        xmrig_proxy
    }

    #[test]
    fn xvb_takes_xmrig_proxy_as_its_provider_once_it_mines() {
        assert!(!proxy_provides(
            &xmrig_proxy(ProcessState::NotMining),
            false
        ));
        assert!(proxy_provides(&xmrig_proxy(ProcessState::Alive), false));
    }

    #[test]
    fn xvb_keeps_xmrig_proxy_as_its_provider_until_it_stops() {
        assert!(proxy_provides(&xmrig_proxy(ProcessState::NotMining), true));
        assert!(!proxy_provides(&xmrig_proxy(ProcessState::Dead), true));
    }

    #[tokio::test]
    async fn xvb_sends_a_pool_change_to_a_miner_once() {
        let mut api = mockito::Server::new_async().await;
        let config = serde_json::json!({
            "pools": [{ "url": "", "user": "", "rig-id": "", "tls": false, "keepalive": false }]
        });
        api.mock("GET", "/1/config")
            .with_body(config.to_string())
            .create_async()
            .await;
        let change = api
            .mock("PUT", "/1/config")
            .with_status(500)
            .expect(1)
            .create_async()
            .await;
        let xmrig_img = Arc::new(Mutex::new(ImgXmrig {
            api_port: api.socket_address().port(),
            ..ImgXmrig::new()
        }));
        let xmrig_api = || Arc::new(Mutex::new(PubXmrigApi::new()));
        let proxy_api = || Arc::new(Mutex::new(PubXmrigProxyApi::new()));
        let proxy_img = Arc::new(Mutex::new(ImgProxy::new()));
        let apis = ([xmrig_api(), xmrig_api()], [proxy_api(), proxy_api()]);
        let (xmrig, _) = miners(
            [&apis.0[0], &apis.0[1]],
            &xmrig_img,
            [&apis.1[0], &apis.1[1]],
            &proxy_img,
        );
        let answer = xmrig.provider.update_config(&Pool::P2pool(3333)).await;
        assert!(answer.is_err());
        change.assert_async().await;
    }

    // One check of an XvB that left the alive state during its run on XMRig-Proxy.
    async fn check_of_an_aborted_run(leaving: &Mutex<Option<JoinHandle<()>>>) {
        let process = |name, state| {
            let mut process = Process::new(name, String::new(), PathBuf::new());
            process.state = state;
            Arc::new(Mutex::new(process))
        };
        let client = client();
        let proxy_img = Arc::new(Mutex::new(ImgProxy::new()));
        let provider = HashrateProvider::Proxy(
            Arc::new(Mutex::new(PubXmrigProxyApi::new())),
            proxy_img.clone(),
            client.clone(),
        );
        let run = Arc::new(Mutex::new(Some(tokio::spawn(std::future::pending()))));
        check_state_outcauses_xvb(
            &client,
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &Arc::new(Mutex::new(PubXvbApi::new())),
            &process(ProcessName::Xvb, ProcessState::Unresponsive),
            &process(ProcessName::Xmrig, ProcessState::Dead),
            &process(ProcessName::XmrigProxy, ProcessState::Alive),
            &process(ProcessName::P2pool, ProcessState::Dead),
            &mut false,
            &run,
            &Arc::new(Mutex::new(None)),
            &crate::disk::state::P2pool::default(),
            true,
            &Arc::new(Mutex::new(ImgXmrig::new())),
            &proxy_img,
            &Arc::new(Mutex::new(ImgP2pool::default())),
            &provider,
            leaving,
        )
        .await;
    }

    #[tokio::test]
    async fn the_fallback_to_p2pool_of_an_aborted_run_is_a_task_that_the_next_run_cancels() {
        let leaving = Mutex::new(None);
        check_of_an_aborted_run(&leaving).await;
        assert!(leaving.lock().unwrap().is_some());
    }

    #[tokio::test]
    async fn a_fallback_to_p2pool_leaves_the_slot_to_a_running_leave_task() {
        let leave = tokio::spawn(std::future::pending::<()>());
        let id = leave.id();
        let leaving = Mutex::new(Some(leave));
        hold_leave(&leaving, tokio::spawn(std::future::pending::<()>()));
        assert_eq!(
            leaving.lock().unwrap().as_ref().map(JoinHandle::id),
            Some(id)
        );
    }
}
