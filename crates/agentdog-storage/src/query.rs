use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub agent_kind: String,
    pub project_path: Option<String>,
    pub title: Option<String>,
    pub started_at_ms: i64,
    pub last_active_at_ms: i64,
    pub event_count: i64,
    pub alert_count: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub estimated_cost_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRow {
    pub seq: i64,
    pub id: String,
    pub session_id: String,
    pub timestamp_ms: i64,
    pub source: String,
    pub agent_kind: String,
    pub event_kind: String,
    pub tool_name: Option<String>,
    pub target: Option<String>,
    pub risk_level: u8,
    pub decision: String,
    pub rule_id: Option<String>,
    pub duration_ms: Option<i64>,
    pub summary: String,
    pub payload_json: String,
    pub match_snippet: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SearchFilter {
    pub query: String,
    pub min_risk: Option<u8>,
    pub agent_kind: Option<String>,
    pub event_kind: Option<String>,
    pub limit: Option<u32>,
}

pub fn list_sessions(conn: &Connection, limit: u32, offset: u32) -> Result<Vec<SessionSummary>, rusqlite::Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, agent_kind, project_path, title, started_at_ms, last_active_at_ms,
                event_count, alert_count, input_tokens, output_tokens, estimated_cost_usd
         FROM sessions
         ORDER BY last_active_at_ms DESC
         LIMIT ?1 OFFSET ?2",
    )?;

    let rows = stmt.query_map(params![limit, offset], |r| {
        Ok(SessionSummary {
            id: r.get(0)?,
            agent_kind: r.get(1)?,
            project_path: r.get(2)?,
            title: r.get(3)?,
            started_at_ms: r.get(4)?,
            last_active_at_ms: r.get(5)?,
            event_count: r.get(6)?,
            alert_count: r.get(7)?,
            input_tokens: r.get(8)?,
            output_tokens: r.get(9)?,
            estimated_cost_usd: r.get(10)?,
        })
    })?;

    rows.collect()
}

pub fn get_session_timeline(conn: &Connection, session_id: &str) -> Result<Vec<EventRow>, rusqlite::Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, id, session_id, timestamp_ms, source, agent_kind, event_kind,
                tool_name, target, risk_level, decision, rule_id, duration_ms,
                summary, payload_json
         FROM events
         WHERE session_id = ?1
         ORDER BY timestamp_ms ASC, seq ASC",
    )?;

    let rows = stmt.query_map(params![session_id], |r| map_event_row(r, None))?;
    rows.collect()
}

pub fn search_events(conn: &Connection, filter: &SearchFilter) -> Result<Vec<EventRow>, rusqlite::Error> {
    let limit = filter.limit.unwrap_or(50).min(200);
    let trimmed = filter.query.trim();

    if trimmed.is_empty() {
        let mut stmt = conn.prepare_cached(
            "SELECT seq, id, session_id, timestamp_ms, source, agent_kind, event_kind,
                    tool_name, target, risk_level, decision, rule_id, duration_ms,
                    summary, payload_json
             FROM events
             WHERE (?1 IS NULL OR risk_level >= ?1)
               AND (?2 IS NULL OR agent_kind = ?2)
               AND (?3 IS NULL OR event_kind = ?3)
             ORDER BY timestamp_ms DESC, seq DESC
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![filter.min_risk, filter.agent_kind, filter.event_kind, limit],
            |r| map_event_row(r, None),
        )?;
        return rows.collect();
    }

    if let Some(fts_expr) = build_trigram_fts_query(trimmed) {
        let mut stmt = conn.prepare_cached(
            "SELECT e.seq, e.id, e.session_id, e.timestamp_ms, e.source, e.agent_kind, e.event_kind,
                    e.tool_name, e.target, e.risk_level, e.decision, e.rule_id, e.duration_ms,
                    e.summary, e.payload_json,
                    snippet(events_fts, 3, '<mark>', '</mark>', '...', 24) AS match_snippet
             FROM events_fts f
             JOIN events e ON e.seq = f.rowid
             WHERE events_fts MATCH ?1
               AND (?2 IS NULL OR e.risk_level >= ?2)
               AND (?3 IS NULL OR e.agent_kind = ?3)
               AND (?4 IS NULL OR e.event_kind = ?4)
             ORDER BY e.timestamp_ms DESC
             LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![fts_expr, filter.min_risk, filter.agent_kind, filter.event_kind, limit],
            |r| map_event_row(r, r.get(15)?),
        )?;
        return rows.collect();
    }

    let like_pattern = format!(
        "%{}%",
        trimmed
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    let mut stmt = conn.prepare_cached(
        "SELECT seq, id, session_id, timestamp_ms, source, agent_kind, event_kind,
                tool_name, target, risk_level, decision, rule_id, duration_ms,
                summary, payload_json
         FROM events
         WHERE (summary LIKE ?1 ESCAPE '\\' OR search_text LIKE ?1 ESCAPE '\\')
           AND (?2 IS NULL OR risk_level >= ?2)
           AND (?3 IS NULL OR agent_kind = ?3)
           AND (?4 IS NULL OR event_kind = ?4)
         ORDER BY timestamp_ms DESC
         LIMIT ?5",
    )?;
    let rows = stmt.query_map(
        params![like_pattern, filter.min_risk, filter.agent_kind, filter.event_kind, limit],
        |r| map_event_row(r, None),
    )?;
    rows.collect()
}

fn build_trigram_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() || tokens.iter().any(|t| t.chars().count() < 3) {
        return None;
    }
    let escaped: Vec<String> = tokens
        .into_iter()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    Some(escaped.join(" AND "))
}

fn map_event_row(r: &rusqlite::Row<'_>, match_snippet: Option<String>) -> Result<EventRow, rusqlite::Error> {
    Ok(EventRow {
        seq: r.get(0)?,
        id: r.get(1)?,
        session_id: r.get(2)?,
        timestamp_ms: r.get(3)?,
        source: r.get(4)?,
        agent_kind: r.get(5)?,
        event_kind: r.get(6)?,
        tool_name: r.get(7)?,
        target: r.get(8)?,
        risk_level: r.get(9)?,
        decision: r.get(10)?,
        rule_id: r.get(11)?,
        duration_ms: r.get(12)?,
        summary: r.get(13)?,
        payload_json: r.get(14)?,
        match_snippet,
    })
}
