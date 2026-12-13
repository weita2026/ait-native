//! Negotiation for normal fixtures that retain the legacy domain wire.
use std::io;
use std::time::{Duration, Instant};
use tiny_http::{Request, Response, Server};

#[allow(dead_code)]
pub(crate) fn recv(server: &Server) -> io::Result<Request> {
    receive(server, None)?.ok_or_else(|| io::Error::other("fixture server closed"))
}

#[allow(dead_code)]
pub(crate) fn recv_timeout(server: &Server, timeout: Duration) -> io::Result<Option<Request>> {
    receive(server, Some(timeout))
}

fn receive(server: &Server, timeout: Option<Duration>) -> io::Result<Option<Request>> {
    let deadline = timeout.map(|duration| Instant::now() + duration);
    loop {
        let request = match deadline {
            Some(deadline) => {
                server.recv_timeout(deadline.saturating_duration_since(Instant::now()))?
            }
            None => Some(server.recv()?),
        };
        let Some(mut request) = request else {
            return Ok(None);
        };
        if request.url() != "/v1/handshake" {
            return Ok(Some(request));
        }
        assert_eq!(request.method().as_str(), "GET");
        let mut body = Vec::new();
        std::io::Read::read_to_end(request.as_reader(), &mut body)?;
        assert!(body.is_empty(), "handshake must be read-only");
        let handshake = serde_json::json!({
            "ready": true,
            "contract_version": "ait.agent_server_protocol.v2",
            "package_version": env!("CARGO_PKG_VERSION"),
            "authority_backend": "binary_v0",
            "repository_identity": "repository_index",
            "operational_capabilities": {
                "contract": ait_core::server_operational::SERVER_OPERATIONAL_CAPABILITY_CONTRACT
            }
        });
        request.respond(Response::from_string(handshake.to_string()))?;
    }
}
