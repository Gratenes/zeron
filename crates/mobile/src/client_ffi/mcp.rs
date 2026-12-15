use super::{CoreClient, CoreResult, on_runtime};

/// One of a computer's MCP servers, as this phone sees it (listed only).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct McpServerInfo {
    pub id: String,
    pub name: String,
    /// "http", "sse" or "stdio".
    pub transport: String,
    /// The server's origin (computers don't share the full URL).
    pub url: Option<String>,
    pub command: Option<String>,
    /// "connected", "needsAuth", "authorizing", "reauthRequired", "error" or "disabled".
    pub status: String,
    pub enabled: bool,
    /// "none", "oauth", "bearer" or "headers".
    pub auth_kind: String,
    pub account_label: Option<String>,
    pub last_error: Option<String>,
}

fn wire<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

impl From<zeron_proto::McpServerView> for McpServerInfo {
    fn from(s: zeron_proto::McpServerView) -> Self {
        Self {
            transport: wire(&s.transport),
            status: wire(&s.status),
            auth_kind: wire(&s.auth_kind),
            id: s.id,
            name: s.name,
            url: s.url,
            command: s.command,
            enabled: s.enabled,
            account_label: s.account_label,
            last_error: s.last_error,
        }
    }
}

#[uniffi::export]
impl CoreClient {
    /// `device_id`'s MCP servers; `refresh` has the computer check them again first.
    pub async fn device_mcp_servers(
        &self,
        device_id: String,
        refresh: bool,
    ) -> CoreResult<Vec<McpServerInfo>> {
        let client = self.client.clone();
        on_runtime(async move { client.device_mcp_servers(&device_id, refresh).await })
            .await
            .map(|servers| servers.into_iter().map(Into::into).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_cross_as_their_wire_names() {
        let info = McpServerInfo::from(zeron_proto::McpServerView {
            status: zeron_proto::McpServerStatus::NeedsAuth,
            auth_kind: zeron_proto::McpAuthKind::OAuth,
            transport: zeron_proto::McpTransport::Stdio,
            ..Default::default()
        });
        assert_eq!(info.status, "needsAuth");
        assert_eq!(info.auth_kind, "oauth");
        assert_eq!(info.transport, "stdio");
    }
}
