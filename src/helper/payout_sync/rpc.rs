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

//! RPC of the Monero node the payout sync reads.

use std::{net::IpAddr, sync::Mutex, time::Duration};

use anyhow::Context;
use log::*;
use monero::{Transaction, consensus::deserialize};
use reqwest::{
    StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE},
};
use reqwest_middleware::ClientWithMiddleware;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use super::READ_TIMEOUT;
use crate::{helper::p2pool::P2poolHost, miscs::client_with};

// Time for a node to answer the first request, after which the sync tries the next one.
const NODE_TIMEOUT: Duration = Duration::from_secs(15);
// Time for a node reached through the SOCKS5 proxy, longer for Tor to build its circuit.
const PROXY_NODE_TIMEOUT: Duration = Duration::from_secs(30);
// Connections to the node, leaving P2Pool one of the 3 a public node accepts per IP.
const NODE_MAX_CONNECTIONS: usize = 2;
// Requests to a node with a login until one is accepted.
const NODE_LOGIN_ATTEMPTS: usize = 3;

// RPC of a node, reached like P2Pool does.
pub(super) struct NodeRpc {
    url: String,
    // user:password
    login: String,
    // SOCKS5 proxy, empty for a direct connection.
    proxy: String,
    timeout: Duration,
    // Login challenge of the node, valid on the connection that got it.
    challenge: Mutex<Option<http_auth::PasswordClient>>,
}

impl NodeRpc {
    pub(super) fn new(host: &P2poolHost, socks5: &str) -> Self {
        let node = &host.node;
        let scheme = if host.rpc_ssl { "https" } else { "http" };
        let ip = if node.ip.contains(':') {
            format!("[{}]", node.ip)
        } else {
            node.ip.clone()
        };
        // P2Pool connects to the private addresses directly.
        let private = node.ip.parse().is_ok_and(|ip| match ip {
            IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
            IpAddr::V6(ip) => {
                ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
            }
        });
        let proxy = if private {
            String::new()
        } else {
            socks5.to_string()
        };
        let timeout = if proxy.is_empty() {
            NODE_TIMEOUT
        } else {
            PROXY_NODE_TIMEOUT
        };
        Self {
            url: format!("{scheme}://{ip}:{}", node.rpc),
            login: host.rpc_login.clone(),
            proxy,
            timeout,
            challenge: Mutex::new(None),
        }
    }

    // Client of the RPC, accepting any certificate since a node serves a self-signed one.
    pub(super) fn client(&self) -> anyhow::Result<NodeClient<'_>> {
        let mut client = reqwest::Client::builder()
            .read_timeout(READ_TIMEOUT)
            .tls_danger_accept_invalid_certs(true);
        if !self.proxy.is_empty() {
            client = client.proxy(reqwest::Proxy::all(format!("socks5h://{}", self.proxy))?);
        }
        Ok(NodeClient {
            rpc: self,
            http: client_with(client.build()?),
        })
    }
}

pub(super) struct NodeClient<'a> {
    rpc: &'a NodeRpc,
    http: ClientWithMiddleware,
}

impl NodeClient<'_> {
    // Concurrent requests to the node: a node with a login gets one connection, for its challenge.
    pub(super) fn connections(&self) -> usize {
        if self.rpc.login.is_empty() {
            NODE_MAX_CONNECTIONS
        } else {
            1
        }
    }
}

// Result of [get_block_header_by_height], with the fields the sync uses.
#[derive(Deserialize)]
struct BlockHeaderResult {
    block_header: BlockHeader,
    status: String,
}

// Result of [get_block], with the fields the sync uses.
#[derive(Deserialize)]
struct BlockResult {
    blob: String,
    status: String,
}

// Block header of the Monero node, with the fields the sync uses.
#[derive(Clone, Deserialize)]
pub(super) struct BlockHeader {
    pub(super) height: u64,
    pub(super) hash: String,
    miner_tx_hash: String,
    pub(super) timestamp: i64,
}

// Header of the main chain block at [height].
pub(super) async fn block_header(
    node: &NodeClient<'_>,
    height: u64,
) -> anyhow::Result<BlockHeader> {
    let params = json!({"height": height});
    let result = rpc::<BlockHeaderResult>(node, "get_block_header_by_height", params).await?;
    ensure_ok(&result.status)?;
    Ok(result.block_header)
}

// Responses of the Monero node, with the fields the sync uses.
#[derive(Deserialize)]
struct BlockHeaders {
    headers: Vec<BlockHeader>,
    status: String,
}

#[derive(Deserialize)]
pub(super) struct Transactions {
    #[serde(default)]
    pub(super) txs: Vec<Tx>,
    status: String,
}

#[derive(Deserialize)]
pub(super) struct Tx {
    pruned_as_hex: String,
    pub(super) block_height: u64,
    pub(super) block_timestamp: i64,
}

pub(super) async fn block_headers(
    node: &NodeClient<'_>,
    start: u64,
    end: u64,
) -> anyhow::Result<Vec<BlockHeader>> {
    let params = json!({"start_height": start, "end_height": end});
    let headers = rpc::<BlockHeaders>(node, "get_block_headers_range", params).await?;
    ensure_ok(&headers.status)?;
    Ok(headers.headers)
}

pub(super) async fn coinbases(
    node: &NodeClient<'_>,
    headers: &[BlockHeader],
) -> anyhow::Result<Vec<Tx>> {
    let hashes: Vec<&str> = headers.iter().map(|h| h.miner_tx_hash.as_str()).collect();
    let body = json!({"txs_hashes": hashes, "prune": true});
    let response = post(node, "/get_transactions", &body.to_string())
        .await?
        .error_for_status()?;
    let txs = json::<Transactions>(response).await?;
    ensure_ok(&txs.status)?;
    anyhow::ensure!(
        txs.txs.len() == hashes.len(),
        "missing coinbase transactions"
    );
    Ok(txs.txs)
}

// Coinbase transaction of the block [hash], in the main chain or orphaned.
pub(super) async fn block_coinbase(
    node: &NodeClient<'_>,
    hash: &str,
) -> anyhow::Result<Transaction> {
    let result = rpc::<BlockResult>(node, "get_block", json!({"hash": hash})).await?;
    ensure_ok(&result.status)?;
    let block: monero::Block = deserialize(&hex::decode(&result.blob)?)?;
    Ok(block.miner_tx)
}

pub(super) fn transaction(tx: &Tx) -> anyhow::Result<Transaction> {
    Ok(deserialize(&hex::decode(&tx.pruned_as_hex)?)?)
}

// This matches a JSON-RPC response of the Monero node.
#[derive(Deserialize)]
struct RpcResponse<T> {
    result: Option<T>,
    error: Option<RpcError>,
}

#[derive(Deserialize)]
struct RpcError {
    message: String,
}

// Result of [get_info], with the fields the sync uses.
#[derive(Deserialize)]
struct Info {
    height: u64,
    synchronized: bool,
    status: String,
}

// First node of [nodes] synced to the network, with its client and the height of its chain.
// Fails with the error of the first node.
pub(super) async fn synced_node(nodes: &[NodeRpc]) -> anyhow::Result<(NodeClient<'_>, u64)> {
    let mut first_error = None;
    for node in nodes {
        let synced = async {
            let client = node.client()?;
            let info = rpc::<Info>(&client, "get_info", json!({})).await?;
            ensure_ok(&info.status)?;
            anyhow::ensure!(info.synchronized, "the node is not synced");
            anyhow::Ok((client, info.height))
        };
        match tokio::time::timeout(node.timeout, synced)
            .await
            .context(NoAnswer)
            .flatten()
        {
            Ok(synced) => return Ok(synced),
            Err(e) => {
                info!("Payout sync | Node {} skipped: {e:#}", node.url);
                first_error.get_or_insert(e);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| anyhow::anyhow!("P2Pool has no node")))
}

async fn rpc<T: DeserializeOwned>(
    node: &NodeClient<'_>,
    method: &str,
    params: serde_json::Value,
) -> anyhow::Result<T> {
    let body = json!({"jsonrpc": "2.0", "id": "0", "method": method, "params": params});
    let response = post(node, "/json_rpc", &body.to_string())
        .await?
        .error_for_status()?;
    let response = json::<RpcResponse<T>>(response).await?;
    if let Some(error) = response.error {
        return Err(NodeError(error.message).into());
    }
    response
        .result
        .ok_or_else(|| anyhow::anyhow!("node error: no result"))
}

// Posts the JSON [body] to [path] of [node], with the answer to its login challenge.
async fn post(node: &NodeClient<'_>, path: &str, body: &str) -> anyhow::Result<reqwest::Response> {
    let NodeClient { rpc, http } = node;
    let url = format!("{}{path}", rpc.url);
    let (username, password) = rpc.login.split_once(':').unwrap_or((&rpc.login, ""));
    let params = http_auth::PasswordParams {
        username,
        password,
        uri: path,
        method: "POST",
        body: Some(body.as_bytes()),
    };
    for _ in 0..NODE_LOGIN_ATTEMPTS {
        let mut request = http
            .post(&url)
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string());
        if let Some(challenge) = rpc.challenge.lock().unwrap().as_mut() {
            let answer = challenge.respond(&params).map_err(anyhow::Error::msg)?;
            request = request.header(AUTHORIZATION, answer);
        }
        let response = request.send().await.context(NoAnswer)?;
        if rpc.login.is_empty() || response.status() != StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        let challenge = response.headers().get_all(WWW_AUTHENTICATE);
        let challenge =
            http_auth::PasswordClient::try_from(challenge).map_err(anyhow::Error::msg)?;
        *rpc.challenge.lock().unwrap() = Some(challenge);
        // The connection is free for the answer once the response is read.
        response.bytes().await.context(NoAnswer)?;
    }
    anyhow::bail!("the node rejected the RPC login")
}

async fn json<T: DeserializeOwned>(response: reqwest::Response) -> anyhow::Result<T> {
    let body = response.bytes().await.context(NoAnswer)?;
    Ok(serde_json::from_slice(&body)?)
}

// Context of the error of a request that the node did not answer.
#[derive(Debug)]
pub(super) struct NoAnswer;

impl std::fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("no answer from the node")
    }
}

// Error the node answered to a request.
#[derive(Debug)]
pub(super) struct NodeError(String);

impl std::fmt::Display for NodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "node error: {}", self.0)
    }
}

impl std::error::Error for NodeError {}

fn ensure_ok(status: &str) -> anyhow::Result<()> {
    anyhow::ensure!(status == "OK", "node status: {status}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::p2pool::P2poolNodes;
    use mockito::Matcher;
    use std::time::Instant;

    // RPC at [url] with the default options of P2Pool.
    fn rpc_at(url: String) -> NodeRpc {
        NodeRpc {
            url,
            login: String::new(),
            proxy: String::new(),
            timeout: NODE_TIMEOUT,
            challenge: Mutex::new(None),
        }
    }

    // Node at height 3,774,988 answering get_info.
    fn mock_info(synchronized: bool) -> mockito::ServerGuard {
        let mut server = mockito::Server::new();
        let info = json!({"height": 3774988, "synchronized": synchronized, "status": "OK"});
        server
            .mock("POST", "/json_rpc")
            .with_body(json!({"id": "0", "result": info}).to_string())
            .create();
        server
    }

    #[test]
    fn uses_the_first_synced_node() {
        let mut busy = mockito::Server::new();
        busy.mock("POST", "/json_rpc")
            .with_body(json!({"id": "0", "error": {"code": -1, "message": "Busy"}}).to_string())
            .create();
        let servers = [mock_info(false), busy, mock_info(true)];
        let nodes = servers.each_ref().map(|server| rpc_at(server.url()));
        let runtime = tokio::runtime::Runtime::new().unwrap();

        let (node, height) = runtime.block_on(synced_node(&nodes)).unwrap();
        assert_eq!(node.rpc.url, servers[2].url());
        assert_eq!(height, 3774988);
        // Without synced node, the error of the first node.
        let error = runtime.block_on(synced_node(&nodes[..2])).err().unwrap();
        assert_eq!(error.to_string(), "the node is not synced");
    }

    #[test]
    fn skips_an_unreachable_node() {
        let server = mock_info(true);
        // Takes the request and never answers.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut unreachable = rpc_at(format!("http://{}", silent.local_addr().unwrap()));
        unreachable.timeout = Duration::from_millis(1);
        let nodes = [unreachable, rpc_at(server.url())];
        let start = Instant::now();

        let (node, _) = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(synced_node(&nodes))
            .unwrap();
        assert_eq!(node.rpc.url, server.url());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn rpc_of_the_node() {
        let args = "--socks5 127.0.0.1:9050 --host xyz.onion --rpc-login user:pass --rpc-ssl --host 192.168.1.5 --host ::1";
        let nodes = P2poolNodes::from_args(&args.split(' ').map(String::from).collect::<Vec<_>>());
        let rpc: Vec<_> = nodes
            .hosts
            .iter()
            .map(|host| {
                let node = NodeRpc::new(host, &nodes.socks5);
                (node.url, node.login, node.proxy)
            })
            .collect();
        let strings = |url: &str, login: &str, proxy: &str| {
            (url.to_string(), login.to_string(), proxy.to_string())
        };
        assert_eq!(
            rpc,
            [
                strings("https://xyz.onion:18081", "user:pass", "127.0.0.1:9050"),
                strings("http://192.168.1.5:18081", "", ""),
                strings("http://[::1]:18081", "", ""),
            ]
        );
        let timeouts: Vec<_> = (nodes.hosts.iter())
            .map(|host| NodeRpc::new(host, &nodes.socks5).timeout)
            .collect();
        assert_eq!(timeouts, [PROXY_NODE_TIMEOUT, NODE_TIMEOUT, NODE_TIMEOUT]);
    }

    // Challenges of monerod started with --rpc-login.
    fn mock_login_challenge(server: &mut mockito::ServerGuard) -> mockito::Mock {
        let mut challenge = server.mock("POST", "/json_rpc").with_status(401);
        for algorithm in ["SHA-256", "SHA-256-sess", "MD5", "MD5-sess"] {
            let value = format!(
                r#"Digest qop="auth",algorithm={algorithm},realm="monero-rpc",nonce="5ofHiw6hDiYxFtTBTnqXyQ==",stale=false"#
            );
            challenge = challenge.with_header("www-authenticate", &value);
        }
        challenge
    }

    #[test]
    fn answers_the_login_challenge_of_the_node() {
        let mut server = mockito::Server::new();
        let challenge = mock_login_challenge(&mut server)
            .match_header("authorization", Matcher::Missing)
            .expect(1)
            .create();
        let answer = r#"^Digest username="user", realm="monero-rpc", uri="/json_rpc", nonce="5ofHiw6hDiYxFtTBTnqXyQ==", algorithm=SHA-256, nc=0000000[12], cnonce="[^"]+", qop=auth, response="[0-9a-f]{64}"$"#;
        let answers = server
            .mock("POST", "/json_rpc")
            .match_header("authorization", Matcher::Regex(answer.to_string()))
            .with_body(include_str!(
                "../../../tests/fixtures/payouts/node_info.json"
            ))
            .expect(2)
            .create();
        let mut node = rpc_at(server.url());
        node.login = "user:pass".to_string();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let client = node.client().unwrap();

        // The next request answers the same challenge.
        for _ in 0..2 {
            let info = runtime
                .block_on(rpc::<Info>(&client, "get_info", json!({})))
                .unwrap();
            assert!(info.synchronized);
        }
        challenge.assert();
        answers.assert();
    }

    #[test]
    fn stops_when_the_node_rejects_the_login() {
        let mut server = mockito::Server::new();
        let challenge = mock_login_challenge(&mut server)
            .expect(NODE_LOGIN_ATTEMPTS)
            .create();
        let mut node = rpc_at(server.url());
        node.login = "user:wrong".to_string();

        let error = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(rpc::<serde_json::Value>(
                &node.client().unwrap(),
                "get_info",
                json!({}),
            ))
            .unwrap_err();
        assert_eq!(error.to_string(), "the node rejected the RPC login");
        challenge.assert();
    }
}
