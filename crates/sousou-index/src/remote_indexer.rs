//! B09：真实 HTTP 远端 indexer 客户端（异步 `LexicalIndex` 适配器）。
//!
//! 写入端口走 `/api/index/lexical/*`；远端 indexer 拥有本地 Tantivy 并负责在写入后
//! 把 catalog 同步到共享事实层。连接/鉴权/协议失败返回错误，由发布链路决定回滚/重试。

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde::Serialize;
use sousou_core::*;
use std::time::Duration;

pub struct HttpRemoteLexicalIndex {
    base_url: String,
    client: reqwest::Client,
    token: String,
}

impl HttpRemoteLexicalIndex {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        let _ = sousou_bootstrap::ensure_tls_provider();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            base_url: base_url.into().trim().trim_end_matches('/').to_string(),
            client,
            token: token.into(),
        }
    }

    fn with_token(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.token.is_empty() {
            req
        } else {
            req.header("x-leaf-token", &self.token)
        }
    }

    async fn post<B: Serialize, R: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<R> {
        let url = format!("{}{}", self.base_url, path);
        let response = self
            .with_token(self.client.post(&url).json(body))
            .send()
            .await
            .map_err(|e| SousouError::Internal(format!("remote indexer POST {path} failed: {e}")))?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let snippet: String = text.chars().take(256).collect();
            return Err(SousouError::Internal(format!(
                "remote indexer POST {path} returned {status}: {snippet}"
            )));
        }
        response
            .json()
            .await
            .map_err(|e| SousouError::Internal(format!("remote indexer POST {path} invalid response: {e}")))
    }

    async fn get<R: DeserializeOwned>(&self, path: &str) -> Result<R> {
        let url = format!("{}{}", self.base_url, path);
        let response = self
            .with_token(self.client.get(&url))
            .send()
            .await
            .map_err(|e| SousouError::Internal(format!("remote indexer GET {path} failed: {e}")))?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let snippet: String = text.chars().take(256).collect();
            return Err(SousouError::Internal(format!(
                "remote indexer GET {path} returned {status}: {snippet}"
            )));
        }
        response
            .json()
            .await
            .map_err(|e| SousouError::Internal(format!("remote indexer GET {path} invalid response: {e}")))
    }
}

#[async_trait]
impl crate::ports::IndexStatsPort for HttpRemoteLexicalIndex {
    async fn peer_index_stats(&self, peer_ids: Option<&[i64]>) -> Result<Vec<PeerIndexStats>> {
        let path = match peer_ids {
            None => "/api/index/lexical/stats".to_string(),
            Some(ids) => format!(
                "/api/index/lexical/stats?peer_ids={}",
                ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
            ),
        };
        self.get::<Vec<PeerIndexStats>>(&path).await
    }
}

#[async_trait]
impl crate::ports::LexicalIndex for HttpRemoteLexicalIndex {
    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<Option<PublishReceipt>> {
        self.upsert_documents(std::slice::from_ref(doc)).await
    }

    async fn upsert_documents(
        &self,
        docs: &[IndexedDocument],
    ) -> Result<Option<PublishReceipt>> {
        let req = RemoteIndexerUpsertRequest {
            docs: docs.to_vec(),
            projections: Vec::new(),
            projected: false,
        };
        let reply: RemoteIndexerReply = self.post("/api/index/lexical/upsert", &req).await?;
        Ok(reply.receipt)
    }

    async fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        projection: &DocumentProjection,
    ) -> Result<Option<PublishReceipt>> {
        self.upsert_documents_projected(&[(doc, projection)]).await
    }

    async fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &DocumentProjection)],
    ) -> Result<Option<PublishReceipt>> {
        let req = RemoteIndexerUpsertRequest {
            docs: docs.iter().map(|(doc, _)| (*doc).clone()).collect(),
            projections: docs.iter().map(|(_, projection)| (*projection).clone()).collect(),
            projected: true,
        };
        let reply: RemoteIndexerReply = self.post("/api/index/lexical/upsert", &req).await?;
        Ok(reply.receipt)
    }

    async fn remove_documents(&self, doc_ids: &[String]) -> Result<()> {
        let req = RemoteIndexerRemoveRequest {
            doc_ids: doc_ids.to_vec(),
        };
        let _: serde_json::Value = self.post("/api/index/lexical/remove", &req).await?;
        Ok(())
    }

    async fn run_janitor(&self, policy: &RetentionPolicy) -> Result<IndexJanitorReport> {
        self.post("/api/index/lexical/janitor", policy).await
    }
    async fn facet_counts(&self, field: &str) -> Result<Vec<(String, usize)>> {
        let reply: RemoteFacetReply = self
            .get(&format!("/api/index/lexical/facets?field={field}"))
            .await?;
        Ok(reply.counts)
    }

    async fn catalog_snapshot(&self) -> Option<IndexCatalog> {
        match self.get::<Option<IndexCatalog>>("/api/index/lexical/catalog").await {
            Ok(catalog) => catalog,
            Err(e) => {
                tracing::warn!("remote indexer catalog snapshot failed: {e}");
                None
            }
        }
    }
}