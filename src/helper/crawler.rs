use crate::{
    app::{BackupNodes, panels::middle::common::list_poolnode::PoolNode},
    disk::node::Node,
    helper::sleep,
};
use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread::spawn,
    time::{Duration, Instant},
};

use enclose::enc;
use futures::{Stream, StreamExt};
use log::info;
use monero_crawler_lib::{CrawlBuilder, capability_checkers::CapabilitiesChecker};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use crate::components::node::{RemoteNode, RemoteNodes};
use crate::utils::regex::on_this_machine;

pub struct Crawler {
    pub nodes: RemoteNodes,
    // crawling will keep running while it didn't find nb_nodes_fast number
    pub crawling: bool,
    pub stopping: bool,
    pub msg: String,
    pub prog: f32,
    pub handle: Option<Sender<bool>>,
    // Counts the crawls, so the progress of an ended one leaves the next alone.
    runs: u32,
}

impl Default for Crawler {
    fn default() -> Self {
        Crawler {
            nodes: RemoteNodes::default(),
            crawling: false,
            stopping: false,
            msg: "Inactive".to_string(),
            prog: 0.0,
            handle: None,
            runs: 0,
        }
    }
}

/// The crawler will keep running and replace the found nodes by faster ones until the number of fast nodes has been fulfilled or the time limit is reached.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug, Eq)]
pub struct CrawlerRequirements {
    // number of saved fast nodes after which the crawler will stop
    pub nb_nodes_fast: u8,
    // max ping after which the discovered node is not saved
    pub max_ping: u32,
    // maximum ping before the discovered node is considered not fast.
    // It can still be saved if it is under max_ping
    pub max_ping_fast: u32,
    // number of nodes that are not fast but will be saved anyway.
    // It allows the user to stop the crawl and use a medium fast node if the crawl did not find a fast node yet
    pub nb_nodes_medium: u8,
    // rpc ports to scan until one is working
    pub rpc_ports: Vec<u16>,
    // zmq ports to scan until one is working
    pub zmq_ports: Vec<u16>,
    // time in seconds after which the algorithm will stop
    pub timeout: u64,
}

impl Default for CrawlerRequirements {
    fn default() -> Self {
        CrawlerRequirements {
            // slower to find
            nb_nodes_fast: 2,
            max_ping: 300,
            max_ping_fast: 50,
            // faster to find, can be useful if the crawling timeout and no fast nodes are found
            nb_nodes_medium: 3,
            rpc_ports: vec![18081, 18089],
            zmq_ports: vec![18083, 18084],
            timeout: 10,
        }
    }
}

impl Crawler {
    pub fn new() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Crawler::default()))
    }
    pub fn start(
        crawler: &Arc<Mutex<Self>>,
        settings: &CrawlerRequirements,
        backup_hosts: Option<BackupNodes>,
    ) {
        // do not start if the past crawling did not stopped yet
        while crawler.lock().unwrap().crawling {
            sleep!(20);
        }
        info!("Crawl | Spawning crawl thread...");
        let rx = crawler.lock().unwrap().begin();
        // No other crawl begins before this one ends.
        let run = crawler.lock().unwrap().runs;
        spawn(enc!((crawler, settings, backup_hosts) move || {
            let now = Instant::now();
            Self::crawl(&crawler, backup_hosts, &settings, rx);
            info!(
                "Crawl | Took [{}] seconds to find the minimum required nodes",
                now.elapsed().as_secs_f32()
            );
        }));
        // spawn a timeout

        spawn(enc!((crawler, settings) move || {
            Self::update_progress(&crawler, &settings, run);
        }));
    }
    // The crawl thread clears the handle once done, so it gets its receiver from here.
    fn begin(&mut self) -> Receiver<bool> {
        let (handle, stop) = mpsc::channel();
        self.crawling = true;
        self.prog = 0.0;
        self.handle = Some(handle);
        self.runs += 1;
        stop
    }
    /// Used manually by the user
    /// Will do nothing if the crawling wasn't running
    pub fn stop(crawler: &Arc<Mutex<Self>>) {
        let mut crawler_lock = crawler.lock().unwrap();
        if crawler_lock.crawling
            && let Some(handle) = &crawler_lock.handle
        {
            handle.send(true).unwrap();
            crawler_lock.stopping = true;
        }
    }

    #[tokio::main]
    pub async fn update_progress(
        crawler: &Arc<Mutex<Self>>,
        settings: &CrawlerRequirements,
        run: u32,
    ) {
        let timeout = Duration::from_secs(settings.timeout);

        for i in 1..11 {
            sleep(timeout / 10).await;
            if !crawler.lock().unwrap().progress(run, i) {
                return;
            }
        }
    }
    // A pass comes at each tenth of the timeout.
    fn progress(&mut self, run: u32, pass: u8) -> bool {
        // always check that the crawling is still running
        if !self.crawling || self.runs != run {
            return false;
        }

        // before adding 10% to progress because 10% of the timeout passed, check if the current progress is not already there because of fast node found.

        if self.prog < pass as f32 * 10.0 {
            self.prog += 10.0;
        }
        if pass == 10
            && let Some(handle) = &self.handle
        {
            handle.send(true).unwrap();
        }
        true
    }

    #[tokio::main]
    pub async fn crawl(
        crawler: &Arc<Mutex<Self>>,
        backup_hosts: Option<BackupNodes>,
        settings: &CrawlerRequirements,
        terminate_rx: Receiver<bool>,
    ) {
        // reset the peers found
        crawler.lock().unwrap().nodes = RemoteNodes::default();

        let max_ping = settings.max_ping;
        let zmq_ports = settings.zmq_ports.clone();
        let rpc_ports = settings.rpc_ports.clone();

        let crawl = CrawlBuilder::default()
            .capabilities(vec![
                CapabilitiesChecker::Latency(max_ping),
                CapabilitiesChecker::Rpc(rpc_ports),
                CapabilitiesChecker::Zmq(zmq_ports),
                CapabilitiesChecker::SpyNode(false, vec![]),
                CapabilitiesChecker::SeedNode(false),
            ])
            // .connections_limit(Arc::new(Semaphore::new(1)))
            .build()
            .unwrap();

        // we want the crawler data to be accessible while the crawler is running
        let stream = crawl.discover_peers().await;
        Self::add_peers(crawler, backup_hosts, settings, &terminate_rx, stream).await;

        // since the crawling is stopping, we remove the handler that allows to stop it manually
        crawler.lock().unwrap().handle = None;
        // we only put the crawling to false once the crawling is really done, we don't want to have a second crawling happening when the old one is not yet done.
        crawler.lock().unwrap().crawling = false;
        crawler.lock().unwrap().stopping = false;
    }
    async fn add_peers(
        crawler: &Arc<Mutex<Self>>,
        backup_hosts: Option<BackupNodes>,
        settings: &CrawlerRequirements,
        terminate_rx: &Receiver<bool>,
        mut stream: impl Stream<Item = (SocketAddr, u16, u16, u32)> + Unpin,
    ) {
        let mut nb_nodes_fast = 0;
        let mut nb_nodes_medium = 0;
        let percent = 100.0 / (settings.nb_nodes_fast as f32).floor();
        // reset backup host
        if let Some(backup_hosts) = &backup_hosts {
            backup_hosts.lock().unwrap().clear();
        }
        crawler.lock().unwrap().msg = "Looking for P2Pool compatible nodes".to_string();
        loop {
            // stop if a signal to terminate is received
            if terminate_rx.try_recv().is_ok() {
                let mut crawler_lock = crawler.lock().unwrap();
                if crawler_lock.prog < 100.0 {
                    crawler_lock.msg = "Stopped manually".to_string();
                } else {
                    crawler_lock.msg = format!(
                        "Stopped after reaching the timeout\n{}",
                        found_nodes(nb_nodes_fast, nb_nodes_medium)
                    );
                }
                break;
            }
            // The wait for a node gives way to the stop signal each 100 ms.
            let Ok(found) = tokio::time::timeout(Duration::from_millis(100), stream.next()).await
            else {
                continue;
            };
            let Some((peer, rpc_port, zmq_port, ms)) = found else {
                let mut crawler_lock = crawler.lock().unwrap();
                crawler_lock.msg = format!(
                    "No more nodes to try\n{}",
                    found_nodes(nb_nodes_fast, nb_nodes_medium)
                );
                crawler_lock.prog = 100.0;
                break;
            };
            // A node on this machine is the local node.
            if on_this_machine(peer.ip()) {
                continue;
            }
            let remote_node = RemoteNode {
                ip: peer.ip(),
                rpc: rpc_port,
                zmq: zmq_port,
                ms: ms as u64,
            };
            info!("Crawl | found a new compatible p2pool node !");
            let mut crawler_lock = crawler.lock().unwrap();
            info!(
                "Crawl | max_ping_fast is {}, node is {}",
                settings.max_ping_fast, remote_node.ms
            );

            match ms.cmp(&settings.max_ping_fast) {
                std::cmp::Ordering::Greater => {
                    if settings.nb_nodes_medium > 0 {
                        // if the max number of medium nodes is not reached, add the node to the list
                        if nb_nodes_medium < settings.nb_nodes_medium {
                            nb_nodes_medium += 1;
                            crawler_lock.nodes.push(remote_node);
                            crawler_lock.msg = format!(
                                "Discovered {} node{} with medium latency",
                                nb_nodes_medium,
                                // little hack for plurial, we will need to think about managing localization
                                if nb_nodes_medium > 1 { "s" } else { "" }
                            );
                        }
                        // if the max number of medium nodes is reached, replace the slowest one if the new one is faster.
                        else {
                            let index_slowest = crawler_lock.nodes.len() - 1;
                            let ms_slowest = crawler_lock.nodes[index_slowest].ms;
                            if ms < ms_slowest as u32 {
                                crawler_lock.nodes.remove(index_slowest);
                                crawler_lock.nodes.push(remote_node);
                                crawler_lock.msg = format!(
                                    "Replaced the slowest node ({ms_slowest}ms) with a faster one ({ms}ms)"
                                );
                            }
                        }
                    }
                }
                _ => {
                    nb_nodes_fast += 1;
                    crawler_lock.nodes.push(remote_node);
                    // before adding progress, check if the progress is not already too far because of the timeout.
                    // Only add the progress if we are before the timeout progress.
                    if crawler_lock.prog < nb_nodes_fast as f32 * percent {
                        crawler_lock.prog += percent;
                    }
                    crawler_lock.msg = format!(
                        "Discovered {} node{} with fast latency",
                        nb_nodes_fast,
                        // little hack for plurial, we will need to think about managing localization
                        if nb_nodes_fast > 1 { "s" } else { "" }
                    );
                }
            }

            // sort by latency every time a new one is found
            crawler_lock.nodes.sort_by_key(|node| node.ms);

            // We need to update backup nodes if they are used
            // We update them here so that we do not rely on UI to do the update
            // We update them in real time, so that if p2pool is waiting for it to start, it can do so.
            if let Some(hosts) = &backup_hosts {
                let mut vec = hosts.lock().unwrap();
                crawler_lock.update_backup_hosts(&mut vec);
            }
            // stop if the max number of fast nodes is reached
            if nb_nodes_fast == settings.nb_nodes_fast {
                crawler_lock.msg = "Discovered enough fast latency nodes".to_string();
                drop(crawler_lock);
                break;
            }
        }
    }
    fn update_backup_hosts(&self, backup_hosts: &mut Vec<PoolNode>) {
        let mut vec = Vec::new();
        // ping will return only valid nodes.
        for pinged_node in self.nodes.iter() {
            let node = Node {
                ip: pinged_node.ip.to_string(),
                rpc: pinged_node.rpc.to_string(),
                zmq: pinged_node.zmq.to_string(),
            };

            vec.push(PoolNode::Node(node));
        }
        *backup_hosts = vec;
    }
}

fn found_nodes(fast: u8, medium: u8) -> String {
    let s = |nodes| if nodes == 1 { "" } else { "s" };
    format!(
        "found {fast} fast node{} and {medium} medium node{}",
        s(fast),
        s(medium)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn crawl_finding_no_node_ends_at_its_timeout() {
        let crawler = Crawler::new();
        crawler.lock().unwrap().prog = 100.0;
        let (stop, stopped) = mpsc::channel();
        let stop = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            stop.send(true).unwrap();
        };
        let settings = CrawlerRequirements::default();
        let crawl = Crawler::add_peers(
            &crawler,
            None,
            &settings,
            &stopped,
            futures::stream::pending(),
        );
        let crawl = tokio::time::timeout(Duration::from_secs(5), crawl);
        let (ended, ()) = tokio::join!(crawl, stop);
        assert!(ended.is_ok(), "the crawl went on after its stop");
        let msg = crawler.lock().unwrap().msg.clone();
        assert_eq!(
            msg,
            "Stopped after reaching the timeout\nfound 0 fast nodes and 0 medium nodes"
        );
    }

    #[test]
    fn found_nodes_names_one_node_in_the_singular() {
        assert_eq!(found_nodes(1, 1), "found 1 fast node and 1 medium node");
    }

    #[test]
    fn crawl_can_be_stopped_as_soon_as_it_begins() {
        let crawler = Crawler::new();
        let stops = crawler.lock().unwrap().begin();
        Crawler::stop(&crawler);
        assert!(stops.try_recv().is_ok());
    }

    #[test]
    fn progress_stops_its_crawl_at_the_timeout() {
        let crawler = Crawler::new();
        let stops = crawler.lock().unwrap().begin();
        let run = crawler.lock().unwrap().runs;
        let settings = CrawlerRequirements {
            timeout: 0,
            ..CrawlerRequirements::default()
        };
        Crawler::update_progress(&crawler, &settings, run);
        assert!(stops.try_recv().is_ok());
        assert_eq!(crawler.lock().unwrap().prog, 100.0);
    }

    #[test]
    fn progress_of_an_ended_crawl_leaves_the_next_one_alone() {
        let mut crawler = Crawler::default();
        crawler.begin();
        let ended = crawler.runs;
        let stops = crawler.begin();
        assert!(!crawler.progress(ended, 10));
        assert_eq!(crawler.prog, 0.0);
        assert!(stops.try_recv().is_err());
    }

    #[test]
    fn stop_marks_only_a_running_crawl_as_stopping() {
        let crawler = Crawler::new();
        Crawler::stop(&crawler);
        assert!(!crawler.lock().unwrap().stopping);
        let stops = crawler.lock().unwrap().begin();
        Crawler::stop(&crawler);
        assert!(crawler.lock().unwrap().stopping);
        assert!(stops.try_recv().is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn crawl_shows_its_search_until_a_node_is_found() {
        let crawler = Crawler::new();
        crawler.lock().unwrap().msg = "Discovered enough fast latency nodes".to_string();
        let (stop, stopped) = mpsc::channel();
        let settings = CrawlerRequirements::default();
        let peers = futures::stream::pending();
        let crawl = Crawler::add_peers(&crawler, None, &settings, &stopped, peers);
        let shown = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let msg = crawler.lock().unwrap().msg.clone();
            stop.send(true).unwrap();
            msg
        };
        let (_, msg) = tokio::join!(crawl, shown);
        assert_eq!(msg, "Looking for P2Pool compatible nodes");
    }

    #[tokio::test]
    async fn crawl_that_runs_out_of_nodes_to_try_says_so() {
        let crawler = Crawler::new();
        let (_stop, stopped) = mpsc::channel();
        let settings = CrawlerRequirements::default();
        let peers = futures::stream::empty();
        Crawler::add_peers(&crawler, None, &settings, &stopped, peers).await;
        let crawler = crawler.lock().unwrap();
        let msg = &crawler.msg;
        assert_eq!(
            msg,
            "No more nodes to try\nfound 0 fast nodes and 0 medium nodes"
        );
        assert_eq!(crawler.prog, 100.0);
    }

    #[tokio::test]
    async fn crawl_leaves_out_the_nodes_on_this_machine() {
        let crawler = Crawler::new();
        let (_stop, stopped) = mpsc::channel();
        let settings = CrawlerRequirements::default();
        let found = |ip: &str| {
            (
                SocketAddr::new(ip.parse().unwrap(), 18080),
                18081,
                18083,
                10,
            )
        };
        let peers = futures::stream::iter([found("127.0.0.1"), found("198.51.100.7")]);
        Crawler::add_peers(&crawler, None, &settings, &stopped, peers).await;
        let crawler = crawler.lock().unwrap();
        let ips: Vec<_> = crawler
            .nodes
            .iter()
            .map(|node| node.ip.to_string())
            .collect();
        assert_eq!(ips, ["198.51.100.7"]);
    }
}
