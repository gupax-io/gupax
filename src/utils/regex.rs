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

// Some regexes used throughout Gupax.

use crate::helper::localhost_ip;
use crate::{disk::node::Node, helper::xvb::nodes::Pool};
use log::warn;
use once_cell::sync::Lazy;
use regex::Regex;
use std::net::IpAddr;
use std::net::Ipv6Addr;

//---------------------------------------------------------------------------------------------------- Lazy
pub static REGEXES: Lazy<Regexes> = Lazy::new(Regexes::new);
pub static P2POOL_REGEX: Lazy<P2poolRegex> = Lazy::new(P2poolRegex::new);
// A link, less the punctuation that follows it.
#[cfg(not(feature = "distro"))]
pub static LINK: Lazy<Regex> = Lazy::new(|| {
    let link = r#"https?://[^\s"'<>`|…]*[^\s"'<>`|….,;:!?)\]*_~]"#;
    Regex::new(link).unwrap()
});
pub static XMRIG_REGEX: Lazy<XmrigRegex> = Lazy::new(XmrigRegex::new);

//---------------------------------------------------------------------------------------------------- [Regexes] struct
// General purpose Regexes, mostly used in the GUI.
#[derive(Clone, Debug)]
pub struct Regexes {
    pub address: Regex,
    pub ipv4: Regex,
    pub domain: Regex,
    pub port: Regex,
}

impl Regexes {
    #[cold]
    #[inline(never)]
    fn new() -> Self {
        Self {
			address: Regex::new("^4[A-Za-z1-9]+$").unwrap(), // This still needs to check for (l, I, o, 0)
			ipv4: Regex::new(r#"^((25[0-5]|(2[0-4]|1\d|[1-9]|)\d)\.?\b){4}$"#).unwrap(),
			domain: Regex::new(r#"^[A-Za-z0-9-.]+[A-Za-z0-9-]+$"#).unwrap(),
			port: Regex::new(r#"^([1-9][0-9]{0,3}|[1-5][0-9]{4}|6[0-4][0-9]{3}|65[0-4][0-9]{2}|655[0-2][0-9]|6553[0-5])$"#).unwrap(),
		}
    }

    #[inline]
    // Check if a Monero address is correct.
    // This actually only checks for length & Base58, and doesn't do any checksum validation
    // (the last few bytes of a Monero address are a Keccak hash checksum) so some invalid addresses can trick this function.
    pub fn addr_ok(address: &str) -> bool {
        address.len() == 95
            && REGEXES.address.is_match(address)
            && !address.contains('0')
            && !address.contains('O')
            && !address.contains('l')
    }

    // An IPv6 address can be in brackets, as in a URL.
    pub fn host_ok(host: &str) -> bool {
        let ipv6 = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host);
        REGEXES.ipv4.is_match(host)
            || REGEXES.domain.is_match(host)
            || ipv6.parse::<Ipv6Addr>().is_ok()
    }

    // Gupax writes the ZMQ bind address of monerod as tcp://ip:port, a form for IPv4 only.
    pub fn bind_ip_ok(ip: &str) -> bool {
        REGEXES.ipv4.is_match(localhost_ip(ip))
    }

    // XMRig and XMRig-Proxy take their API address apart from its port, IPv6 included.
    pub fn api_ip_ok(ip: &str) -> bool {
        Self::bind_ip_ok(ip) || ip.parse::<Ipv6Addr>().is_ok()
    }

    // Gupax writes an IPv6 address in brackets for XMRig-Proxy to bind to.
    pub fn proxy_bind_ip_ok(ip: &str) -> bool {
        Self::api_ip_ok(ip)
    }

    // Gupax passes --confirm-external-bind to monerod for an IPv4 address only.
    pub fn rpc_bind_ip_ok(ip: &str) -> bool {
        let loopback = (localhost_ip(ip).parse::<IpAddr>()).is_ok_and(|ip| ip.is_loopback());
        Self::bind_ip_ok(ip) || loopback
    }
}

//---------------------------------------------------------------------------------------------------- [P2poolRegex]
// Meant for parsing the output of P2Pool and finding payouts and total XMR found.
// Why Regex instead of the standard library?
//    1. I'm already using Regex
//    2. It's insanely faster
//
// The following STDLIB implementation takes [0.003~] seconds to find all matches given a [String] with 30k lines:
//     let mut n = 0;
//     for line in P2POOL_OUTPUT.lines() {
//         if line.contains("payout of [0-9].[0-9]+ XMR") { n += 1; }
//     }
//
// This regex function takes [0.0003~] seconds (10x faster):
//     let regex = Regex::new("payout of [0-9].[0-9]+ XMR").unwrap();
//     let n = regex.find_iter(P2POOL_OUTPUT).count();
//
// Both are nominally fast enough where it doesn't matter too much but meh, why not use regex.
#[derive(Clone, Debug)]
pub struct P2poolRegex {
    pub date: Regex,
    pub payout: Regex,
    pub payout_float: Regex,
    pub block: Regex,
    pub block_int: Regex,
}

impl P2poolRegex {
    #[cold]
    #[inline(never)]
    fn new() -> Self {
        Self {
            date: Regex::new("[0-9]+-[0-9]+-[0-9]+ [0-9]+:[0-9]+:[0-9]+.[0-9]+").unwrap(),
            payout: Regex::new("payout of [0-9].[0-9]+ XMR").unwrap(), // Assumes 12 digits after the dot.
            payout_float: Regex::new("[0-9].[0-9]{12}").unwrap(), // Assumes 12 digits after the dot.
            block: Regex::new("block [0-9]+").unwrap(),
            block_int: Regex::new("[0-9]+").unwrap(),
        }
    }
}

//---------------------------------------------------------------------------------------------------- XMRig regex.
#[derive(Debug)]
pub struct XmrigRegex {
    pub not_mining: Regex,
    pub new_job: Regex,
    pub timeout: Regex,
    pub valid_conn: Regex,
    pub invalid_conn: Regex,
    pub error: Regex,
}

impl XmrigRegex {
    fn new() -> Self {
        Self {
            // XMRig-Proxy ends the line at `stop`.
            not_mining: Regex::new("no active pools, stop").unwrap(),
            timeout: Regex::new("timeout").unwrap(),
            new_job: Regex::new("new job").unwrap(),
            valid_conn: Regex::new("upstreams active: [1-9]").unwrap(),
            invalid_conn: Regex::new("error: [1-9]").unwrap(),
            // What XMRig and XMRig-Proxy print about their pool. XMRig-Proxy prints other errors
            // about its miners.
            error: Regex::new(
                r#"(DNS|connect|read|write|job) error: |login error code: |error: ".*", code: "#,
            )
            .unwrap(),
        }
    }

    pub fn failure(&self, line: &str) -> bool {
        !self.valid_conn.is_match(line)
            && (self.timeout.is_match(line)
                || self.invalid_conn.is_match(line)
                || self.error.is_match(line)
                || self.not_mining.is_match(line))
    }

    // A connect error names its pool before the address tried.
    pub fn failed_pool(&self, line: &str, proxy_port: u16, p2pool_port: u16) -> Option<Pool> {
        let failure = self.error.find(line).or_else(|| self.timeout.find(line))?;
        line[..failure.start()].split_whitespace().find_map(|word| {
            let word = word
                .strip_prefix('[')
                .and_then(|word| word.strip_suffix(']'))
                .unwrap_or(word);
            Pool::at(word, proxy_port, p2pool_port)
        })
    }

    // A failure line that names a pool is about that pool.
    pub fn lost_pool(
        &self,
        line: &str,
        held: Option<&Pool>,
        proxy_port: u16,
        p2pool_port: u16,
    ) -> bool {
        self.failure(line)
            && self
                .failed_pool(line, proxy_port, p2pool_port)
                .is_none_or(|failed| held.is_none_or(|held| failed.same_as(held)))
    }
}

// count the lines without consuming.
pub fn num_lines(s: &str) -> usize {
    static LINE_BREAKS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\r?\n").unwrap());
    LINE_BREAKS.captures_iter(s).count() + 1
}
// get the number of current shares
pub fn nb_current_shares(s: &str) -> Option<u32> {
    static CURRENT_SHARE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"Your shares               = (?P<nb>\d+) blocks").unwrap());
    if let Some(c) = CURRENT_SHARE.captures(s)
        && let Some(m) = c.name("nb")
    {
        return Some(m.as_str().parse::<u32>().unwrap_or_else(|_| {
            panic!(
                "{}",
                [
                    "the number of shares should have been a unit number but is :\n",
                    m.as_str(),
                ]
                .concat()
            )
        }));
    }
    None
}
// get the number of current shares
pub fn p2pool_monero_node(s: &str) -> Option<Node> {
    static CURRENT_NODE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?P<ip>\S+):RPC (?P<rpc>\d+):ZMQ (?P<zmq>\d+)").unwrap());
    if let Some(c) = CURRENT_NODE.captures(s)
        && let Some(m_ip) = c.name("ip")
        && let Some(m_rpc) = c.name("rpc")
        && let Ok(rpc) = m_rpc.as_str().parse::<u16>()
        && let Some(m_zmq) = c.name("zmq")
        && let Ok(zmq) = m_zmq.as_str().parse::<u16>()
    {
        return Some(Node {
            ip: m_ip.as_str().to_string(),
            rpc: rpc.to_string(),
            zmq: zmq.to_string(),
        });
    }
    None
}
pub fn p2pool_block_height(s: &str) -> Option<u64> {
    let block = P2POOL_REGEX.block.find(s)?;
    P2POOL_REGEX
        .block_int
        .find(block.as_str())?
        .as_str()
        .parse()
        .ok()
}
// Whether the line [s] of P2Pool tells a block found by the pool paid the user nothing
pub fn contains_no_payout(s: &str) -> bool {
    static NO_PAYOUT: Lazy<Regex> =
        Lazy::new(|| Regex::new("didn't get a payout in block").unwrap());
    NO_PAYOUT.is_match(s)
}
pub fn detect_pool_xmrig(s: &str, proxy_port: u16, p2pool_port: u16) -> Option<Pool> {
    static CURRENT_SHARE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(use pool|new job from) (?P<pool>\S+:\d{1,5})(| diff)").unwrap());
    let pool_of = |address: &str| Pool::at(address, proxy_port, p2pool_port);
    let lines: Vec<_> = CURRENT_SHARE.captures_iter(s).collect();
    // [s] can hold the lines of a second. Its last connection gives the pool: an upstream that
    // has yet to move still prints jobs of the pool it leaves.
    let mut connections = lines.iter().rev().filter(|c| &c[1] == "use pool");
    if let Some(pool) = connections.find_map(|c| pool_of(&c["pool"])) {
        return Some(pool);
    }
    if let Some(pool) = lines.iter().rev().find_map(|c| pool_of(&c["pool"])) {
        return Some(pool);
    }
    if !lines.is_empty() {
        warn!(
            "a line on xmrig console was detected as using a new pool but the syntax was not recognized or it was not a pool useable for the algorithm."
        );
    }
    None
}
// An IPv6 address can come with or without brackets.
pub fn local_host(host: &str) -> bool {
    let unbracketed = (host.strip_prefix('[')).and_then(|host| host.strip_suffix(']'));
    let host = unbracketed.unwrap_or(host);
    host.eq_ignore_ascii_case("localhost") || host.parse().is_ok_and(on_this_machine)
}
// An unspecified address reaches this machine or no machine, depending on the system.
pub fn on_this_machine(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    ip.is_loopback() || ip.is_unspecified()
}
impl Pool {
    // XMRig and XMRig-Proxy never use port 0 for a pool.
    pub const NO_PORT: u16 = 0;
    pub fn at(address: &str, proxy_port: u16, p2pool_port: u16) -> Option<Self> {
        match address {
            // if user change address of local p2pool, it could create issue
            x if x.rsplit_once(':').is_some_and(|(host, _)| local_host(host)) => {
                let port = x.rsplit_once(":").unwrap_or_default().1.parse::<u16>();
                if let Ok(port) = port {
                    if port == proxy_port {
                        return Some(Pool::XmrigProxy(port));
                    }
                    if port == p2pool_port {
                        return Some(Pool::P2pool(port));
                    }
                    return Some(Pool::Custom("127.0.0.1".to_string(), port));
                }
            }
            "eu.xmrvsbeast.com:4247" => {
                return Some(Pool::XvBEurope("NONE".to_string()));
            }
            x => {
                let (ip, port) = x.rsplit_once(":").unwrap_or_default();
                if let Ok(port) = port.parse() {
                    return Some(Pool::Custom(ip.to_string(), port));
                }
            }
        }
        None
    }
}
pub fn estimated_hr(s: &str) -> Option<f32> {
    static CURRENT_SHARE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?P<nb>[-+]?[0-9]*\.?[0-9]+([eE][-+]?[0-9]+)?) (?P<unit>.*)H/s").unwrap()
    });
    if let Some(c) = CURRENT_SHARE.captures(s) {
        let coeff = if let Some(unit) = c.name("unit") {
            match unit.as_str() {
                "K" | "k" => 1000,
                "M" | "m" => 1000 * 1000,
                "G" | "g" => 1000 * 1000 * 1000,
                _ => 1,
            }
        } else {
            1
        } as f32;
        if let Some(m) = c.name("nb") {
            return Some(
                m.as_str().parse::<f32>().unwrap_or_else(|_| {
                    panic!(
                        "{}",
                        [
                            "the number of shares should have been a float number but is :\n",
                            m.as_str(),
                        ]
                        .concat()
                    )
                }) * coeff,
            );
        }
    }
    None
}

pub fn pplns_window_nb_blocks(l: &str) -> Option<u64> {
    static LINE_SHARE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"Your shares               = (?P<nb>\d+) blocks").unwrap());
    if let Some(captures) = LINE_SHARE.captures(l)
        && let Some(blocks) = captures.name("nb")
        && let Ok(nb) = blocks.as_str().parse::<u64>()
    {
        return Some(nb);
    }
    None
}
pub fn contains_node(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(Monero node|host )").unwrap());
    LINE_SHARE.is_match(l)
}
pub fn contains_usepool(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> = Lazy::new(|| Regex::new(r"use pool").unwrap());
    LINE_SHARE.is_match(l)
}
pub fn contains_statuscommand(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> = Lazy::new(|| Regex::new(r"SideChain status").unwrap());
    LINE_SHARE.is_match(l)
}
pub fn contains_yourshare(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^Your shares               = ").unwrap());
    LINE_SHARE.is_match(l)
}
pub fn contains_window_nb_blocks(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^PPLNS window              = ").unwrap());
    LINE_SHARE.is_match(l)
}
pub fn contains_yourhashrate(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"^Your hashrate \(pool-side\) = ").unwrap());
    LINE_SHARE.is_match(l)
}
pub fn contains_end_status(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Uptime         ").unwrap());
    LINE_SHARE.is_match(l)
}
// P2Pool
/// if the node is disconnected
/// this error will be present if log > 1 and Node is disconnected
pub fn contains_zmq_failure(l: &str) -> bool {
    static LINE_SHARE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(p2pool with offline node: failed: error Error (empty response)|ZMQReader failed to connect to|P2Pool Couldn't restart ZMQ reader: exception Operation cannot be accomplished in current state)").unwrap()
    });
    LINE_SHARE.is_match(l)
}

//---------------------------------------------------------------------------------------------------- TEST
#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn build_regexes() {
        let r = Regexes::new();
        assert!(Regex::is_match(
            &r.address,
            "44hintoFpuo3ugKfcqJvh5BmrsTRpnTasJmetKC4VXCt6QDtbHVuixdTtsm6Ptp7Y8haXnJ6j8Gj2dra8CKy5ewz7Vi9CYW"
        ));
        assert!(Regex::is_match(&r.ipv4, "192.168.1.2"));
        assert!(Regex::is_match(&r.ipv4, "127.0.0.1"));
        assert!(Regex::is_match(&r.domain, "sub.domain.com"));
        assert!(Regex::is_match(&r.domain, "sub.domain.longtld"));
        assert!(Regex::is_match(&r.domain, "sub.sub.domain.longtld"));
        assert!(Regex::is_match(&r.domain, "my.node.com"));
        assert!(Regex::is_match(&r.domain, "my.node.longtld"));
        assert!(Regex::is_match(&r.domain, "my.monero-node123.net"));
        assert!(Regex::is_match(&r.domain, "www.my-node.org"));
        assert!(Regex::is_match(&r.domain, "www.my-monero-node123.io"));
        assert!(Regex::is_match(&r.domain, "www.my-monero-node123.longtld"));
        assert!(Regex::is_match(&r.domain, "www.my-monero-node123.org"));
        for i in 1..=65535 {
            assert!(Regex::is_match(&r.port, &i.to_string()));
        }
        assert!(!Regex::is_match(&r.port, "0"));
        assert!(!Regex::is_match(&r.port, "65536"));
    }

    #[test]
    fn build_p2pool_regex() {
        let r = P2poolRegex::new();
        let text = "NOTICE  2022-11-11 11:11:11.1111 P2Pool You received a payout of 0.111111111111 XMR in block 1111111";
        assert_eq!(
            r.payout.find(text).unwrap().as_str(),
            "payout of 0.111111111111 XMR"
        );
        assert_eq!(
            r.payout_float.find(text).unwrap().as_str(),
            "0.111111111111"
        );
        assert_eq!(
            r.date.find(text).unwrap().as_str(),
            "2022-11-11 11:11:11.1111"
        );
        let block = r.block.find(text).unwrap().as_str();
        assert_eq!(block, "block 1111111");
        assert_eq!(r.block_int.find(block).unwrap().as_str(), "1111111");
        let text = "NOTICE  2050-11-11 11:11:11.1111 P2Pool You received a payout of 0.111111111111 XMR in block 10000001";
        let block = r.block.find(text).unwrap().as_str();
        assert_eq!(block, "block 10000001");
        assert_eq!(r.block_int.find(block).unwrap().as_str(), "10000001");
    }

    #[test]
    fn block_without_payout() {
        let text = "NOTICE  2026-10-04 10:00:00.0000 P2Pool Your wallet 4AAA didn't get a payout in block 3654401 because you had no shares in PPLNS window";
        assert!(contains_no_payout(text));
        assert_eq!(p2pool_block_height(text), Some(3654401));
        let text = "NOTICE  2026-10-04 10:00:00.0000 P2Pool Your wallet 4AAA got a payout of 0.000274561854 XMR in block 3654401";
        assert!(!contains_no_payout(text));
    }

    #[test]
    fn build_xmrig_regex() {
        let r = XmrigRegex::new();
        let text = "[2022-02-12 12:49:30.311]  net      no active pools, stop mining";
        let text2 = "[2022-02-12 12:49:30.311]  net      new job from 192.168.2.1:3333 diff 402K algo rx/0 height 2241142 (11 tx)";
        assert_eq!(
            r.not_mining.find(text).unwrap().as_str(),
            "no active pools, stop"
        );
        assert_eq!(r.new_job.find(text2).unwrap().as_str(), "new job");
    }

    // Lines of XMRig 6.26.0 and XMRig-Proxy 6.27.0, read from their console.
    const REFUSED: &str = "[2026-12-07 22:02:55.200]  net      127.0.0.1:4301 127.0.0.1 connect error: \"connection refused\"";
    const READ_ERROR: &str =
        "[2026-12-07 22:05:17.929]  net      127.0.0.1:4302 read error: \"end of file\"";
    const NO_POOL: &str = "[2026-12-07 22:05:17.929]  net      0000 no active pools, stop";

    #[test]
    fn xmrig_error_matches_the_failures_of_a_pool() {
        for line in [
            "[2026-12-07 22:08:12.959]  net      nonexistent.invalid:3333 DNS error: \"unknown node or service\"",
            REFUSED,
            READ_ERROR,
            "[2026-12-07 22:08:07.950]  net      127.0.0.1:4306 login error code: 6",
            "[2026-12-07 22:08:02.950]  net      127.0.0.1:4305 error: \"Unauthenticated\", code: -1",
            // Written after the format strings of both binaries.
            "net      eu.xmrvsbeast.com:4247 write error: \"broken pipe\"",
            "net      eu.xmrvsbeast.com:4247 job error: \"Invalid algorithm.\"",
        ] {
            assert!(XMRIG_REGEX.error.is_match(line), "{line}");
        }
    }

    #[test]
    fn failure_of_another_pool_keeps_the_held_one() {
        let held = Pool::XvBEurope(String::new());
        assert!(!XMRIG_REGEX.lost_pool(REFUSED, Some(&held), 3355, 4301));
        assert!(!XMRIG_REGEX.lost_pool(READ_ERROR, Some(&held), 3355, 4301));
    }

    #[test]
    fn failure_of_the_held_pool_loses_it() {
        let held = Pool::P2pool(4301);
        assert!(XMRIG_REGEX.lost_pool(REFUSED, Some(&held), 3355, 4301));
        let held = Pool::XvBEurope(String::new());
        let refused = REFUSED.replace(
            "127.0.0.1:4301 127.0.0.1",
            "eu.xmrvsbeast.com:4247 2001:db8::1",
        );
        assert!(XMRIG_REGEX.lost_pool(&refused, Some(&held), 3355, 3333));
    }

    #[test]
    fn failure_of_the_held_port_of_p2pool_loses_it_once_p2pool_listens_on_another_one() {
        // The line names a custom pool at the address of the held one.
        let held = Pool::P2pool(4301);
        assert!(XMRIG_REGEX.lost_pool(REFUSED, Some(&held), 3355, 4302));
    }

    #[test]
    fn failure_of_another_custom_pool_keeps_the_held_one() {
        let refused = REFUSED.replace("127.0.0.1:4301", "main.example:3333");
        let backup = Pool::Custom("backup.example".to_string(), 3333);
        assert!(!XMRIG_REGEX.lost_pool(&refused, Some(&backup), 3355, 4301));
        let main = Pool::Custom("main.example".to_string(), 3333);
        assert!(XMRIG_REGEX.lost_pool(&refused, Some(&main), 3355, 4301));
    }

    #[test]
    fn xmrig_proxy_without_active_pool_lost_the_held_one() {
        let held = Pool::XvBEurope(String::new());
        assert!(XMRIG_REGEX.lost_pool(NO_POOL, Some(&held), 3355, 3333));
    }

    #[test]
    fn timeout_names_its_pool() {
        // Format held by the XMRig-Proxy binary.
        let line = "[eu.xmrvsbeast.com:4247] timeout";
        let p2pool = Pool::P2pool(3333);
        assert!(!XMRIG_REGEX.lost_pool(line, Some(&p2pool), 3355, 3333));
        let xvb = Pool::XvBEurope(String::new());
        assert!(XMRIG_REGEX.lost_pool(line, Some(&xvb), 3355, 3333));
    }

    #[test]
    fn xmrig_error_skips_the_other_lines_of_xmrig_proxy() {
        for line in [
            "[miner] accept error: \"too many open files\"",
            "[0.0.0.0:3355] listen error: \"address already in use\"",
            "[192.0.2.7:51000] new connection error: \"too many open files\"",
            "Failed to bind \"0.0.0.0:3355\" error: \"TLS not available\".",
            "* upstreams active: 1 sleep: 0 error: 0 total: 1",
        ] {
            assert!(!XMRIG_REGEX.error.is_match(line), "{line}");
        }
    }

    #[test]
    fn pool_resolved_to_an_ipv6_address_is_detected() {
        let line = "net      0000 use pool eu.xmrvsbeast.com:4247 TLSv1.3 2001:db8::1 ";
        let pool = detect_pool_xmrig(line, 3355, 3333);
        assert!(matches!(pool, Some(Pool::XvBEurope(_))), "{pool:?}");
    }

    #[test]
    fn the_address_of_the_removed_xvb_pool_is_a_custom_pool() {
        let line = "net      use pool na.xmrvsbeast.com:4247 TLSv1.3 192.0.2.1";
        let pool = detect_pool_xmrig(line, 3355, 3333);
        assert!(
            matches!(&pool, Some(Pool::Custom(host, 4247)) if host == "na.xmrvsbeast.com"),
            "{pool:?}"
        );
    }

    #[test]
    fn pool_given_as_an_ipv6_address_is_detected() {
        let line = "net      use pool [2001:db8::1]:3333  2001:db8::1";
        let pool = detect_pool_xmrig(line, 3355, 3333);
        assert!(
            matches!(&pool, Some(Pool::Custom(host, 3333)) if host == "[2001:db8::1]"),
            "{pool:?}"
        );
    }

    #[test]
    fn local_pool_at_the_ipv6_loopback_address_is_detected() {
        // XMRig writes an IPv6 host without brackets.
        let line = "net      use pool ::1:3333  ::1";
        let pool = detect_pool_xmrig(line, 3355, 3333);
        assert!(matches!(pool, Some(Pool::P2pool(3333))), "{pool:?}");
        let line = "net      use pool ::1:3355  ::1";
        let pool = detect_pool_xmrig(line, 3355, 3333);
        assert!(matches!(pool, Some(Pool::XmrigProxy(3355))), "{pool:?}");
        let refused = REFUSED.replace("127.0.0.1:4301 127.0.0.1", "::1:4301 ::1");
        let held = Pool::P2pool(4301);
        assert!(XMRIG_REGEX.lost_pool(&refused, Some(&held), 3355, 4301));
    }

    #[test]
    fn local_pool_at_another_address_of_this_machine_is_detected() {
        for host in ["LocalHost", "0.0.0.0", "::", "::ffff:127.0.0.1"] {
            let line = format!("net      use pool {host}:3333  127.0.0.1");
            let pool = detect_pool_xmrig(&line, 3355, 3333);
            assert!(matches!(pool, Some(Pool::P2pool(3333))), "{host}: {pool:?}");
        }
    }

    #[test]
    fn several_active_upstreams_are_a_valid_connection() {
        let line = "* upstreams active: 2 sleep: 0 error: 0 total: 2";
        assert!(XMRIG_REGEX.valid_conn.is_match(line));
    }

    #[test]
    fn several_failed_upstreams_are_a_lost_pool() {
        let line = "* upstreams active: 0 sleep: 0 error: 2 total: 2";
        assert!(XMRIG_REGEX.lost_pool(line, None, 3355, 3333));
    }

    const XVB_JOB: &str =
        "net      0000 new job from eu.xmrvsbeast.com:4247 diff 100001 algo rx/0 height 3368000\n";

    #[test]
    fn pool_line_that_is_not_understood_keeps_the_pool_of_the_lines_before_it() {
        let lines = format!("{XVB_JOB}net      0000 use pool example.com:99999  192.0.2.1 \n");
        let pool = detect_pool_xmrig(&lines, 3355, 3333);
        assert!(matches!(pool, Some(Pool::XvBEurope(_))), "{pool:?}");
    }

    #[test]
    fn last_connection_gives_the_pool_while_an_upstream_still_gets_jobs_of_the_previous_one() {
        let lines = format!(
            "net      0000 use pool eu.xmrvsbeast.com:4247 TLSv1.3 192.0.2.1 \n{XVB_JOB}\
             net      0001 new job from 127.0.0.1:3333 diff 100001 algo rx/0 height 3368000\n"
        );
        let pool = detect_pool_xmrig(&lines, 3355, 3333);
        assert!(matches!(pool, Some(Pool::XvBEurope(_))), "{pool:?}");
    }

    #[test]
    fn host_is_an_ip_address_or_a_domain() {
        for host in [
            "127.0.0.1",
            "node.example.com",
            "2001:db8::5",
            "[2001:db8::5]",
        ] {
            assert!(Regexes::host_ok(host), "{host}");
        }
        for host in [
            "node example",
            "[2001:db8::5",
            "2001:db8::5]",
            "[127.0.0.1]",
        ] {
            assert!(!Regexes::host_ok(host), "{host}");
        }
    }

    #[test]
    fn bind_ip_is_an_ipv4_address_or_localhost() {
        for ip in ["127.0.0.1", "0.0.0.0", "192.168.1.5", "LocalHost"] {
            assert!(Regexes::bind_ip_ok(ip), "{ip}");
        }
        for ip in ["mypc.lan", "localhost.lan", "192.168.1", "::1"] {
            assert!(!Regexes::bind_ip_ok(ip), "{ip}");
        }
    }

    #[test]
    fn api_ip_is_an_ip_address_or_localhost() {
        for ip in ["192.168.1.5", "::1", "::", "LocalHost"] {
            assert!(Regexes::api_ip_ok(ip), "{ip}");
        }
        for ip in ["mypc.lan", "[::1]"] {
            assert!(!Regexes::api_ip_ok(ip), "{ip}");
        }
    }

    #[test]
    fn rpc_bind_ip_is_an_ipv4_address_a_loopback_address_or_localhost() {
        let valid = [
            "127.0.0.1",
            "127.0.0.2",
            "::1",
            "LocalHost",
            "0.0.0.0",
            "192.168.1.5",
        ];
        for ip in valid {
            assert!(Regexes::rpc_bind_ip_ok(ip), "{ip}");
        }
        for ip in ["::", "2001:db8::1", "[::1]", "mypc.lan"] {
            assert!(!Regexes::rpc_bind_ip_ok(ip), "{ip}");
        }
    }
}
