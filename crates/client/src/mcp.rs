//! A computer's MCP servers, as this device may see them. Another device
//! only lists them: adding, removing, turning off and signing in stay on
//! that computer (the engine refuses those from peers), and it shows peers
//! each server's origin rather than its full URL or command arguments.

use serde::Deserialize as _;
use zeron_proto::{McpAuthKind, McpServerStatus, McpServerView, McpTransport};

use crate::Client;
use crate::client::Backend;
use crate::error::{ClientError, Result};

impl Client {
    /// `device_id`'s MCP servers. `refresh` asks the computer to check each
    /// server again first, which takes longer.
    pub async fn device_mcp_servers(
        &self,
        device_id: &str,
        refresh: bool,
    ) -> Result<Vec<McpServerView>> {
        match self.inner.backend() {
            Backend::Demo(_) => Ok(demo_servers()),
            Backend::Live(live) => {
                let method = if refresh {
                    zeron_rpc::methods::REFRESH_MCP_SERVERS
                } else {
                    zeron_rpc::methods::LIST_MCP_SERVERS
                };
                let reply = live
                    .relay
                    .call(device_id, method, serde_json::json!({}))
                    .await?;
                decode_servers(reply)
            }
        }
    }
}

/// The servers in a snapshot, skipping any this build can't read (a newer
/// engine's status or transport) rather than failing the whole list.
fn decode_servers(reply: serde_json::Value) -> Result<Vec<McpServerView>> {
    let servers = reply
        .get("servers")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| ClientError::HostError("No MCP server list in the reply.".into()))?;
    Ok(servers
        .iter()
        .filter_map(|server| McpServerView::deserialize(server).ok())
        .collect())
}

fn demo_servers() -> Vec<McpServerView> {
    let server = |id: &str, name: &str, url: Option<&str>, status, auth_kind| McpServerView {
        id: id.into(),
        name: name.into(),
        preset: Some(id.into()),
        transport: if url.is_some() {
            McpTransport::Http
        } else {
            McpTransport::Stdio
        },
        url: url.map(Into::into),
        enabled: status != McpServerStatus::Disabled,
        status,
        auth_kind,
        updated_at: 1_765_800_000_000,
        ..Default::default()
    };
    vec![
        McpServerView {
            account_label: Some("acme".into()),
            ..server(
                "linear",
                "Linear",
                Some("https://mcp.linear.app"),
                McpServerStatus::Connected,
                McpAuthKind::OAuth,
            )
        },
        server(
            "github",
            "GitHub",
            Some("https://api.githubcopilot.com"),
            McpServerStatus::Connected,
            McpAuthKind::Bearer,
        ),
        server(
            "sentry",
            "Sentry",
            Some("https://mcp.sentry.dev"),
            McpServerStatus::NeedsAuth,
            McpAuthKind::OAuth,
        ),
        McpServerView {
            command: Some("npx".into()),
            ..server(
                "filesystem",
                "Filesystem",
                None,
                McpServerStatus::Disabled,
                McpAuthKind::None,
            )
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_servers_are_skipped_not_fatal() {
        let reply = serde_json::json!({
            "servers": [
                { "id": "a", "name": "A", "status": "connected", "transport": "http" },
                { "id": "b", "name": "B", "status": "someNewStatus" },
            ]
        });
        let servers = decode_servers(reply).unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].status, McpServerStatus::Connected);
        assert!(decode_servers(serde_json::json!({})).is_err());
    }
}
