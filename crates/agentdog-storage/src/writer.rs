use std::path::PathBuf;
use std::time::Duration;

use agentdog_core::event::{AgentEvent, AgentKind, EventPayload, RiskLevel};
use rusqlite::{params, Connection, TransactionBehavior};
use tokio::sync::{mpsc, oneshot};

const MAX_BATCH_SIZE: usize = 64;
const FLUSH_INTERVAL: Duration = Duration::from_millis(200);

pub enum WriteCommand {
    Event(AgentEvent),
    Flush(oneshot::Sender<Result<(), String>>),
    Cleanup {
        cutoff_ms: i64,
        reply: oneshot::Sender<Result<usize, String>>,
    },
    Shutdown(oneshot::Sender<()>),
}

enum SyncJob {
    Batch(Vec<AgentEvent>, Option<oneshot::Sender<Result<(), String>>>),
    Cleanup(i64, oneshot::Sender<Result<usize, String>>),
    Shutdown(oneshot::Sender<()>),
}

pub fn open_write_connection(path: &PathBuf) -> Result<Connection, rusqlite::Error> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;",
    )?;
    Ok(conn)
}

pub fn spawn_writer_actor(
    db_path: PathBuf,
    mut rx: mpsc::Receiver<WriteCommand>,
) -> Result<(), rusqlite::Error> {
    let mut conn = open_write_connection(&db_path)?;
    let (tx_sync, rx_sync) = std::sync::mpsc::sync_channel::<SyncJob>(32);

    std::thread::Builder::new()
        .name("agentdog-sqlite-writer".into())
        .spawn(move || {
            while let Ok(job) = rx_sync.recv() {
                match job {
                    SyncJob::Batch(events, reply) => {
                        let res = write_batch(&mut conn, &events).map_err(|e| e.to_string());
                        if let Some(ch) = reply {
                            let _ = ch.send(res);
                        } else if let Err(err) = res {
                            tracing::error!("sqlite batch write failed: {err}");
                        }
                    }
                    SyncJob::Cleanup(cutoff_ms, reply) => {
                        let res = run_cleanup(&mut conn, cutoff_ms).map_err(|e| e.to_string());
                        let _ = reply.send(res);
                    }
                    SyncJob::Shutdown(reply) => {
                        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
                        let _ = reply.send(());
                        break;
                    }
                }
            }
        })
        .expect("failed to spawn sqlite writer thread");

    tokio::spawn(async move {
        let mut buffer: Vec<AgentEvent> = Vec::with_capacity(MAX_BATCH_SIZE);
        let mut ticker = tokio::time::interval(FLUSH_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if !buffer.is_empty() {
                        let batch = std::mem::replace(&mut buffer, Vec::with_capacity(MAX_BATCH_SIZE));
                        let _ = tx_sync.send(SyncJob::Batch(batch, None));
                    }
                }
                cmd = rx.recv() => {
                    match cmd {
                        Some(WriteCommand::Event(ev)) => {
                            buffer.push(ev);
                            if buffer.len() >= MAX_BATCH_SIZE {
                                let batch = std::mem::replace(&mut buffer, Vec::with_capacity(MAX_BATCH_SIZE));
                                let _ = tx_sync.send(SyncJob::Batch(batch, None));
                            }
                        }
                        Some(WriteCommand::Flush(reply)) => {
                            let batch = std::mem::take(&mut buffer);
                            let _ = tx_sync.send(SyncJob::Batch(batch, Some(reply)));
                        }
                        Some(WriteCommand::Cleanup { cutoff_ms, reply }) => {
                            if !buffer.is_empty() {
                                let batch = std::mem::take(&mut buffer);
                                let _ = tx_sync.send(SyncJob::Batch(batch, None));
                            }
                            let _ = tx_sync.send(SyncJob::Cleanup(cutoff_ms, reply));
                        }
                        Some(WriteCommand::Shutdown(reply)) => {
                            if !buffer.is_empty() {
                                let batch = std::mem::take(&mut buffer);
                                let _ = tx_sync.send(SyncJob::Batch(batch, None));
                            }
                            let _ = tx_sync.send(SyncJob::Shutdown(reply));
                            break;
                        }
                        None => {
                            if !buffer.is_empty() {
                                let batch = std::mem::take(&mut buffer);
                                let _ = tx_sync.send(SyncJob::Batch(batch, None));
                            }
                            break;
                        }
                    }
                }
            }
        }
    });

    Ok(())
}

fn write_batch(conn: &mut Connection, events: &[AgentEvent]) -> Result<(), rusqlite::Error> {
    if events.is_empty() {
        return Ok(());
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    {
        let mut stmt_ensure_session = tx.prepare_cached(
            "INSERT OR IGNORE INTO sessions (
                id, agent_kind, project_path, title, started_at_ms, last_active_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        )?;

        let mut stmt_insert_event = tx.prepare_cached(
            "INSERT OR IGNORE INTO events (
                id, session_id, trace_id, parent_event_id, timestamp_ms,
                source, agent_kind, event_kind, project_path,
                tool_name, target, risk_level, decision, rule_id, duration_ms,
                summary, payload_json, search_text
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5,
                ?6, ?7, ?8, ?9,
                ?10, ?11, ?12, ?13, ?14, ?15,
                ?16, ?17, ?18
             )",
        )?;

        let mut stmt_update_session = tx.prepare_cached(
            "UPDATE sessions SET
                last_active_at_ms  = MAX(last_active_at_ms, ?2),
                project_path       = COALESCE(project_path, ?3),
                title              = COALESCE(title, ?4),
                event_count        = event_count + 1,
                alert_count        = alert_count + ?5,
                input_tokens       = input_tokens + ?6,
                output_tokens      = output_tokens + ?7,
                estimated_cost_usd = estimated_cost_usd + ?8
             WHERE id = ?1",
        )?;

        for ev in events {
            let agent_str = agent_kind_str(&ev.agent);
            let source_str = serde_json::to_string(&ev.source).unwrap_or_default().trim_matches('"').to_string();
            let decision_str = serde_json::to_string(&ev.decision).unwrap_or_default().trim_matches('"').to_string();
            let payload_json = serde_json::to_string(&ev.payload).unwrap_or_else(|_| "{}".into());
            let search_text = ev.build_search_text();

            let maybe_title = match &ev.payload {
                EventPayload::UserPrompt { text, .. } => Some(truncate_title(text, 60)),
                _ => None,
            };

            stmt_ensure_session.execute(params![
                ev.session_id,
                agent_str,
                ev.project_path,
                maybe_title,
                ev.timestamp_ms,
            ])?;

            let inserted = stmt_insert_event.execute(params![
                ev.id,
                ev.session_id,
                ev.trace_id,
                ev.parent_event_id,
                ev.timestamp_ms,
                source_str,
                agent_str,
                ev.payload.kind_str(),
                ev.project_path,
                ev.payload.tool_name(),
                ev.payload.target(),
                ev.risk_level as u8,
                decision_str,
                ev.rule_hit.as_ref().map(|h| h.rule_id.as_str()),
                ev.duration_ms.map(|d| d as i64),
                ev.summary,
                payload_json,
                search_text,
            ])?;

            if inserted == 1 {
                let alert_inc: i64 = if ev.risk_level >= RiskLevel::Medium { 1 } else { 0 };
                let (in_tok, out_tok, cost) = match &ev.payload {
                    EventPayload::ModelCall {
                        input_tokens,
                        output_tokens,
                        estimated_cost_usd,
                        ..
                    } => (*input_tokens as i64, *output_tokens as i64, estimated_cost_usd.unwrap_or(0.0)),
                    _ => (0, 0, 0.0),
                };

                stmt_update_session.execute(params![
                    ev.session_id,
                    ev.timestamp_ms,
                    ev.project_path,
                    maybe_title,
                    alert_inc,
                    in_tok,
                    out_tok,
                    cost,
                ])?;
            }
        }
    }

    tx.commit()
}

fn run_cleanup(conn: &mut Connection, cutoff_ms: i64) -> Result<usize, rusqlite::Error> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let deleted = tx.execute("DELETE FROM events WHERE timestamp_ms < ?1", params![cutoff_ms])?;
    tx.execute(
        "DELETE FROM sessions WHERE last_active_at_ms < ?1 AND NOT EXISTS (
            SELECT 1 FROM events WHERE events.session_id = sessions.id
        )",
        params![cutoff_ms],
    )?;
    tx.execute("INSERT INTO events_fts(events_fts) VALUES ('optimize')", [])?;
    tx.commit()?;
    Ok(deleted)
}

fn agent_kind_str(kind: &AgentKind) -> String {
    match kind {
        AgentKind::ClaudeCode => "claude_code".into(),
        AgentKind::Cursor => "cursor".into(),
        AgentKind::Codex => "codex".into(),
        AgentKind::Windsurf => "windsurf".into(),
        AgentKind::Custom(name) => format!("custom:{name}"),
    }
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    match line.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}...", &line[..idx]),
        None => line.to_string(),
    }
}
