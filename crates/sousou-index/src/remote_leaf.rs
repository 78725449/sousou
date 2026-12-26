//! B08：真实 HTTP 远端 leaf 客户端。
//!
//! root 节点按共享 catalog 的 `node_id` 把远程 split 路由到 `/api/index/leaf/retrieve`；
//! 连接/鉴权/协议失败都返回错误，由搜索管线按既有 fail-open 语义处理。

use async_trait::async_trait;
use sousou_core::*;
use std::collections::HashMap;
use std::time::Duration;

pub struct HttpRemoteLeafClient {
    peers: HashMap<String, String>,
    client: reqwest::Client,
    token: String,
}

impl HttpRemoteLeafClient {
    pub fn new(peers: &[RemoteLeafPeer], token: impl Into<String>) -> Self {
        let _ = sousou_bootstrap::ensure_tls_provider();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let peers = peers
            .iter()
            .map(|p| {
                (
                    p.node_id.trim().to_ascii_lowercase(),
                    p.base_url.trim().trim_end_matches('/').to_string(),
                )
            })
            .collect();
        Self {
            peers,
            client,
            token: token.into(),
        }
    }

    pub fn configured_peers(&self) -> usize {
        self.peers.len()
    }

    pub fn has_peer(&self, node_id: &str) -> bool {
        self.peers.contains_key(&node_id.trim().to_ascii_lowercase())
    }
}

#[async_trait]
impl RemoteLeafClient for HttpRemoteLeafClient {
    async fn retrieve(
        &self,
        leaf: &RemoteLeafRequest,
        query: &HydratedQuery,
        request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        let key = leaf.node_id.trim().to_ascii_lowercase();
        let Some(base_url) = self.peers.get(&key) else {
            return Err(SousouError::Internal(format!(
                "remote leaf node not configured: {}",
                leaf.node_id
            )));
        };
        let url = format!("{base_url}/api/index/leaf/retrieve");
        let call = RemoteLeafCall {
            leaf: leaf.clone(),
            query: query.clone(),
            request: request.clone(),
            limit,
        };
        let mut req = self.client.post(&url).json(&call);
        if !self.token.is_empty() {
            req = req.header("x-leaf-token", &self.token);
        }
        let response = req
            .send()
            .await
            .map_err(|e| SousouError::Internal(format!("remote leaf {key} request failed: {e}")))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            let snippet: String = body.chars().take(256).collect();
            return Err(SousouError::Internal(format!(
                "remote leaf {key} returned {status}: {snippet}"
            )));
        }
        let reply: RemoteLeafReply = response
            .json()
            .await
            .map_err(|e| SousouError::Internal(format!("remote leaf {key} invalid response: {e}")))?;
        Ok(reply.hits)
    }
}