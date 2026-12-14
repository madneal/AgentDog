pub mod query;
pub mod writer;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use agentdog_core::event::AgentEvent;
use rusqlite::{Connection, OpenFlags};
use tokio::sync::{mpsc, oneshot};

use crate::query::{EventRow, SearchFilter, SessionSummary};
use crate::writer::{open_write_connection, spawn_writer_actor, WriteCommand};

const INIT_SQL: &str = include_str!("../migrations/001_init.sql");

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("writer channel closed")]
    ChannelClosed,
    #[error("background task join error: {0}")]
    Join(#[from] tokio::task::JoinError),
    #[error("writer error: {0}")]
    Writer(String),
}

#[derive(Clone)]
pub struct Storage {
    write_tx: mpsc::Sender<WriteCommand>,
    read_conn: Arc<Mutex<Connection>>,
}

impl Storage {
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path: PathBuf = db_path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }

        {
            let conn = open_write_connection(&path)?;
            conn.execute_batch(INIT_SQL)?;
        }

        let (write_tx, write_rx) = mpsc::channel(1024);
        spawn_writer_actor(path.clone(), write_rx)?;

        let read_conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        read_conn.busy_timeout(std::time::Duration::from_secs(5))?;

        Ok(Self {
            write_tx,
            read_conn: Arc::new(Mutex::new(read_conn)),
        })
    }

    pub async fn record_event(&self, event: AgentEvent) -> Result<(), StorageError> {
        self.write_tx
            .send(WriteCommand::Event(event))
            .await
            .map_err(|_| StorageError::ChannelClosed)
    }

    pub async fn flush(&self) -> Result<(), StorageError> {
        let (tx, rx) = oneshot::channel();
        self.write_tx
            .send(WriteCommand::Flush(tx))
            .await
            .map_err(|_| StorageError::ChannelClosed)?;
        rx.await
            .map_err(|_| StorageError::ChannelClosed)?
            .map_err(StorageError::Writer)
    }

    pub async fn cleanup_older_than(&self, cutoff_ms: i64) -> Result<usize, StorageError> {
        let (tx, rx) = oneshot::channel();
        self.write_tx
            .send(WriteCommand::Cleanup { cutoff_ms, reply: tx })
            .await
            .map_err(|_| StorageError::ChannelClosed)?;
        rx.await
            .map_err(|_| StorageError::ChannelClosed)?
            .map_err(StorageError::Writer)
    }

    pub async fn shutdown(&self) {
        let (tx, rx) = oneshot::channel();
        if self.write_tx.send(WriteCommand::Shutdown(tx)).await.is_ok() {
            let _ = rx.await;
        }
    }

    pub async fn list_sessions(&self, limit: u32, offset: u32) -> Result<Vec<SessionSummary>, StorageError> {
        let conn = self.read_conn.clone();
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().unwrap();
            query::list_sessions(&guard, limit, offset)
        })
        .await?
        .map_err(StorageError::Sqlite)
    }

    pub async fn get_session_timeline(&self, session_id: String) -> Result<Vec<EventRow>, StorageError> {
        let conn = self.read_conn.clone();
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().unwrap();
            query::get_session_timeline(&guard, &session_id)
        })
        .await?
        .map_err(StorageError::Sqlite)
    }

    pub async fn search_events(&self, filter: SearchFilter) -> Result<Vec<EventRow>, StorageError> {
        let conn = self.read_conn.clone();
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().unwrap();
            query::search_events(&guard, &filter)
        })
        .await?
        .map_err(StorageError::Sqlite)
    }
}
