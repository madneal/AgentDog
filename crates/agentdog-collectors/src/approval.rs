use std::sync::Arc;
use std::time::Duration;

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, oneshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub request_id: String,
    pub session_id: String,
    pub agent: String,
    pub rule_id: String,
    pub rule_name: String,
    pub risk_level: u8,
    pub summary: String,
    pub detail: String,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Allow,
    Deny,
}

#[derive(Clone)]
pub struct ApprovalBroker {
    pending: Arc<DashMap<String, oneshot::Sender<ApprovalDecision>>>,
    events_tx: broadcast::Sender<ApprovalRequest>,
}

impl Default for ApprovalBroker {
    fn default() -> Self {
        Self::new()
    }
}

impl ApprovalBroker {
    pub fn new() -> Self {
        let (events_tx, _) = broadcast::channel(64);
        Self {
            pending: Arc::new(DashMap::new()),
            events_tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ApprovalRequest> {
        self.events_tx.subscribe()
    }

    /// 挂起等待前端审批决策，超时默认拒绝
    pub async fn request_approval(&self, req: ApprovalRequest) -> ApprovalDecision {
        let req_id = req.request_id.clone();
        let timeout = Duration::from_secs(req.timeout_secs);
        let (tx, rx) = oneshot::channel();
        self.pending.insert(req_id.clone(), tx);

        let _ = self.events_tx.send(req);

        let result = match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(decision)) => decision,
            _ => ApprovalDecision::Deny,
        };
        self.pending.remove(&req_id);
        result
    }

    pub fn resolve(&self, request_id: &str, decision: ApprovalDecision) -> bool {
        if let Some((_, tx)) = self.pending.remove(request_id) {
            tx.send(decision).is_ok()
        } else {
            false
        }
    }
}
