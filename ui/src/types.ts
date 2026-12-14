export interface SessionSummary {
  id: string;
  agent_kind: string;
  project_path: string | null;
  title: string | null;
  started_at_ms: number;
  last_active_at_ms: number;
  event_count: number;
  alert_count: number;
  input_tokens: number;
  output_tokens: number;
  estimated_cost_usd: number;
}

export interface EventRow {
  seq: number;
  id: string;
  session_id: string;
  timestamp_ms: number;
  source: string;
  agent_kind: string;
  event_kind: string;
  tool_name: string | null;
  target: string | null;
  risk_level: number;
  decision: string;
  rule_id: string | null;
  duration_ms: number | null;
  summary: string;
  payload_json: string;
  match_snippet: string | null;
}

export interface ApprovalRequest {
  request_id: string;
  session_id: string;
  agent: string;
  rule_id: string;
  rule_name: string;
  risk_level: number;
  summary: string;
  detail: string;
  timeout_secs: number;
}
