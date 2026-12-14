use std::net::SocketAddr;
use std::sync::Arc;

use agentdog_core::event::{
    AgentEvent, AgentKind, CollectorSource, EventPayload, FileOp, HookPhase, PolicyDecision,
    RiskLevel,
};
use agentdog_core::policy::{PolicyEngine, RuleAction};
use agentdog_core::redactor::Redactor;
use agentdog_storage::Storage;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::approval::{ApprovalBroker, ApprovalDecision, ApprovalRequest};

#[derive(Clone)]
pub struct HookServerState {
    pub storage: Storage,
    pub policy: Arc<PolicyEngine>,
    pub redactor: Arc<Redactor>,
    pub approvals: ApprovalBroker,
}

#[derive(Deserialize)]
struct HookQuery {
    phase: Option<String>,
}

#[derive(Deserialize)]
struct ClaudeHookInput {
    session_id: Option<String>,
    cwd: Option<String>,
    tool_name: Option<String>,
    tool_input: Option<Value>,
    tool_response: Option<Value>,
}

#[derive(Serialize)]
struct HookResponse {
    decision: &'static str,
    reason: Option<String>,
}

pub async fn serve_hooks(addr: SocketAddr, state: HookServerState) -> Result<(), std::io::Error> {
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/hooks/claude", post(handle_claude_hook))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("AgentDog hook server listening on http://{addr}");
    axum::serve(listener, app).await
}

async fn handle_claude_hook(
    State(state): State<HookServerState>,
    Query(q): Query<HookQuery>,
    Json(body): Json<ClaudeHookInput>,
) -> (StatusCode, Json<HookResponse>) {
    let phase = match q.phase.as_deref() {
        Some("post") => HookPhase::Post,
        _ => HookPhase::Pre,
    };

    let session_id = body
        .session_id
        .unwrap_or_else(|| "default-session".to_string());
    let tool_name = body.tool_name.unwrap_or_else(|| "unknown".to_string());
    let input_val = body.tool_input.unwrap_or(Value::Null);
    let output_preview = body
        .tool_response
        .map(|v| serde_json::to_string(&v).unwrap_or_default());

    let (summary, payload) = build_payload(phase, &tool_name, &input_val, output_preview, body.cwd.clone());

    let mut event = AgentEvent {
        id: Uuid::now_v7().to_string(),
        session_id: session_id.clone(),
        trace_id: None,
        parent_event_id: None,
        timestamp_ms: Utc::now().timestamp_millis(),
        source: CollectorSource::Hook,
        agent: AgentKind::ClaudeCode,
        project_path: body.cwd,
        risk_level: RiskLevel::Info,
        decision: PolicyDecision::Allow,
        rule_hit: None,
        duration_ms: None,
        summary,
        payload,
    };

    let mut block_reason: Option<String> = None;

    // 仅在 Pre 阶段执行阻塞审批；先用原始事件做规则判定，再脱敏落盘
    if phase == HookPhase::Pre {
        if let Some(matched) = state.policy.evaluate(&event) {
            event.risk_level = matched.risk_level;
            event.rule_hit = Some(matched.hit.clone());

            match matched.action {
                RuleAction::AuditOnly => {
                    event.decision = PolicyDecision::AuditOnly;
                }
                RuleAction::AutoBlock => {
                    event.decision = PolicyDecision::AutoBlocked;
                    block_reason = Some(format!("Blocked by rule: {}", matched.hit.rule_name));
                }
                RuleAction::PromptUser => {
                    let detail_redacted = state.redactor.redact(&event.payload.to_search_text()).into_owned();
                    let summary_redacted = state.redactor.redact(&event.summary).into_owned();
                    let req = ApprovalRequest {
                        request_id: Uuid::now_v7().to_string(),
                        session_id,
                        agent: "Claude Code".into(),
                        rule_id: matched.hit.rule_id.clone(),
                        rule_name: matched.hit.rule_name.clone(),
                        risk_level: matched.risk_level as u8,
                        summary: summary_redacted,
                        detail: detail_redacted,
                        timeout_secs: 30,
                    };
                    match state.approvals.request_approval(req).await {
                        ApprovalDecision::Allow => {
                            event.decision = PolicyDecision::UserApproved;
                        }
                        ApprovalDecision::Deny => {
                            event.decision = PolicyDecision::UserDenied;
                            block_reason = Some(format!("Denied by user ({})", matched.hit.rule_name));
                        }
                    }
                }
            }
        }
    }

    // 落盘前统一脱敏
    state.redactor.redact_event(&mut event);
    let _ = state.storage.record_event(event).await;
    if block_reason.is_some() {
        let _ = state.storage.flush().await;
    }

    match block_reason {
        Some(reason) => (
            StatusCode::FORBIDDEN,
            Json(HookResponse {
                decision: "deny",
                reason: Some(reason),
            }),
        ),
        None => (
            StatusCode::OK,
            Json(HookResponse {
                decision: "allow",
                reason: None,
            }),
        ),
    }
}

fn build_payload(
    phase: HookPhase,
    tool_name: &str,
    input: &Value,
    output_preview: Option<String>,
    cwd: Option<String>,
) -> (String, EventPayload) {
    match tool_name {
        "Bash" => {
            let cmd = input
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let summary = format!("Bash: {cmd}");
            (
                summary,
                EventPayload::ShellExec {
                    phase,
                    command: cmd,
                    cwd,
                    exit_code: None,
                    stdout_preview: output_preview,
                    stderr_preview: None,
                },
            )
        }
        "Read" | "Write" | "Edit" | "MultiEdit" => {
            let path = input
                .get("file_path")
                .or_else(|| input.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let op = match tool_name {
                "Read" => FileOp::Read,
                "Write" => FileOp::Write,
                _ => FileOp::Edit,
            };
            let summary = format!("{tool_name}: {path}");
            (
                summary,
                EventPayload::FileChange {
                    phase,
                    op,
                    path,
                    diff_preview: None,
                    lines_added: None,
                    lines_removed: None,
                },
            )
        }
        _ => {
            let input_str = serde_json::to_string(input).ok();
            let summary = format!("Tool: {tool_name}");
            (
                summary,
                EventPayload::ToolCall {
                    phase,
                    tool_name: tool_name.to_string(),
                    mcp_server: None,
                    input_preview: input_str,
                    output_preview,
                    is_error: false,
                },
            )
        }
    }
}
