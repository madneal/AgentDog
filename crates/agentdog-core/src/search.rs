use crate::event::{AgentEvent, EventPayload};

const MAX_FIELD_CHARS: usize = 1024;

impl EventPayload {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::UserPrompt { .. } => "user_prompt",
            Self::ModelCall { .. } => "model_call",
            Self::ToolCall { .. } => "tool_call",
            Self::ShellExec { .. } => "shell_exec",
            Self::FileChange { .. } => "file_change",
            Self::NetworkRequest { .. } => "network_request",
        }
    }

    pub fn tool_name(&self) -> Option<&str> {
        match self {
            Self::ToolCall { tool_name, .. } => Some(tool_name.as_str()),
            Self::ShellExec { .. } => Some("shell"),
            Self::FileChange { .. } => Some("file"),
            _ => None,
        }
    }

    pub fn target(&self) -> Option<&str> {
        match self {
            Self::FileChange { path, .. } => Some(path.as_str()),
            Self::NetworkRequest { host, .. } => Some(host.as_str()),
            Self::ShellExec { command, .. } => command.split_whitespace().next(),
            Self::ModelCall { model, .. } => Some(model.as_str()),
            Self::ToolCall { mcp_server, tool_name, .. } => {
                mcp_server.as_deref().or(Some(tool_name.as_str()))
            }
            Self::UserPrompt { .. } => None,
        }
    }

    pub fn to_search_text(&self) -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(6);

        match self {
            Self::UserPrompt { text, attachments } => {
                push_truncated(&mut parts, text);
                for att in attachments.iter().take(5) {
                    push_truncated(&mut parts, att);
                }
            }
            Self::ModelCall {
                provider,
                model,
                stop_reason,
                ..
            } => {
                parts.push(provider);
                parts.push(model);
                if let Some(reason) = stop_reason {
                    parts.push(reason);
                }
            }
            Self::ToolCall {
                tool_name,
                mcp_server,
                input_preview,
                output_preview,
                ..
            } => {
                parts.push(tool_name);
                if let Some(srv) = mcp_server {
                    parts.push(srv);
                }
                if let Some(inp) = input_preview {
                    push_truncated(&mut parts, inp);
                }
                if let Some(out) = output_preview {
                    push_truncated(&mut parts, out);
                }
            }
            Self::ShellExec {
                command,
                cwd,
                stdout_preview,
                stderr_preview,
                ..
            } => {
                push_truncated(&mut parts, command);
                if let Some(dir) = cwd {
                    parts.push(dir);
                }
                if let Some(err) = stderr_preview {
                    push_truncated(&mut parts, err);
                }
                if let Some(out) = stdout_preview {
                    push_truncated(&mut parts, out);
                }
            }
            Self::FileChange {
                path, diff_preview, ..
            } => {
                parts.push(path);
                if let Some(diff) = diff_preview {
                    push_truncated(&mut parts, diff);
                }
            }
            Self::NetworkRequest {
                method,
                host,
                url_redacted,
                ..
            } => {
                parts.push(method);
                parts.push(host);
                push_truncated(&mut parts, url_redacted);
            }
        }

        parts.join(" ")
    }
}

impl AgentEvent {
    pub fn build_search_text(&self) -> String {
        let mut out = self.payload.to_search_text();
        if let Some(ref project) = self.project_path {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(project);
        }
        if let Some(ref hit) = self.rule_hit {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&hit.rule_id);
            out.push(' ');
            out.push_str(&hit.rule_name);
        }
        out
    }
}

fn push_truncated<'a>(parts: &mut Vec<&'a str>, s: &'a str) {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return;
    }
    let slice = match trimmed.char_indices().nth(MAX_FIELD_CHARS) {
        Some((byte_idx, _)) => &trimmed[..byte_idx],
        None => trimmed,
    };
    parts.push(slice);
}
