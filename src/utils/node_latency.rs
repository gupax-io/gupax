use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};

use anyhow::Result;
use tokio::net::TcpStream;

// Use a complete handshake for simplicity where a SYN port scanning could be implemented
pub async fn port_ping(socket_address: SocketAddr, timeout: Duration) -> Result<u64> {
    let now_req = Instant::now();
    let _ = tokio::time::timeout(timeout, TcpStream::connect(&socket_address)).await??;
    Ok(now_req.elapsed().as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_node_that_accepts_the_connection_answers_its_ping() {
        let node = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let answer = port_ping(node.local_addr().unwrap(), Duration::from_secs(5)).await;
        assert!(answer.is_ok());
    }
}
