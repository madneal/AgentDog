use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectorSource {
    FileWatcher,
    Hook,
    LocalProxy,
    McpProxy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "name", rename_all = "snake_case")]
pub enum AgentKind {
    ClaudeCode,
    Cursor,
    Codex,
    Windsurf,
    Custom(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum RiskLevel {
    Info = 0,
    Low = 1,
    Medium = 2,
    High = 3,
    Critical = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDecision {
    Allow,
    AuditOnly,
    UserApproved,
    UserDenied,
    AutoBlocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookPhase {
    Pre,
    Post,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOp {
    Read,
    Write,
    Edit,
    Delete,
    Chmod,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleHit {
    pub rule_id: String,
    pub rule_name: String,
    pub matched_snippet: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentEvent {
    pub id: String,
    pub session_id: String,
    pub trace_id: Option<String>,
    pub parent_event_id: Option<String>,
    pub timestamp_ms: i64,

    pub source: CollectorSource,
    pub agent: AgentKind,
    pub project_path: Option<String>,

    pub risk_level: RiskLevel,
    pub decision: PolicyDecision,
    pub rule_hit: Option<RuleHit>,
    pub duration_ms: Option<u64>,

    pub summary: String,
    pub payload: EventPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum EventPayload {
    UserPrompt {
        text: String,
        attachments: Vec<String>,
    },
    ModelCall {
        provider: String,
        model: String,
        input_tokens: u32,
        output_tokens: u32,
        cache_read_tokens: u32,
        estimated_cost_usd: Option<f64>,
        stop_reason: Option<String>,
    },
    ToolCall {
        phase: HookPhase,
        tool_name: String,
        mcp_server: Option<String>,
        input_preview: Option<String>,
        output_preview: Option<String>,
        is_error: bool,
    },
    ShellExec {
        phase: HookPhase,
        command: String,
        cwd: Option<String>,
        exit_code: Option<i32>,
        stdout_preview: Option<String>,
        stderr_preview: Option<String>,
    },
    FileChange {
        phase: HookPhase,
        op: FileOp,
        path: String,
        diff_preview: Option<String>,
        lines_added: Option<u32>,
        lines_removed: Option<u32>,
    },
    NetworkRequest {
        method: String,
        host: String,
        url_redacted: String,
        status_code: Option<u16>,
        bytes_sent: Option<u64>,
        bytes_received: Option<u64>,
    },
}
