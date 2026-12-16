use std::net::SocketAddr;
use std::sync::Arc;

use agentdog_collectors::approval::{ApprovalBroker, ApprovalDecision};
use agentdog_collectors::hook_server::{serve_hooks, HookServerState};
use agentdog_core::policy::PolicyEngine;
use agentdog_core::redactor::Redactor;
use agentdog_storage::query::{EventRow, SearchFilter, SessionSummary};
use agentdog_storage::Storage;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Emitter, Manager, State, WindowEvent};

const DEFAULT_RULES_YAML: &str = include_str!("../../rules/default-rules.yaml");

struct AppState {
    storage: Storage,
    approvals: ApprovalBroker,
}

#[tauri::command]
async fn list_sessions(
    state: State<'_, AppState>,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<Vec<SessionSummary>, String> {
    state
        .storage
        .list_sessions(limit.unwrap_or(50), offset.unwrap_or(0))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_session_timeline(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<EventRow>, String> {
    state
        .storage
        .get_session_timeline(session_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_events(
    state: State<'_, AppState>,
    filter: SearchFilter,
) -> Result<Vec<EventRow>, String> {
    state
        .storage
        .search_events(filter)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn resolve_approval(
    state: State<'_, AppState>,
    request_id: String,
    allow: bool,
) -> Result<bool, String> {
    let decision = if allow {
        ApprovalDecision::Allow
    } else {
        ApprovalDecision::Deny
    };
    Ok(state.approvals.resolve(&request_id, decision))
}

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter("info,agentdog=debug")
        .init();

    let db_path = dirs::home_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(".agentdog")
        .join("data.db");

    tauri::Builder::default()
        .setup(move |app| {
            let storage = tauri::async_runtime::block_on(async { Storage::open(&db_path) })?;
            let policy = Arc::new(PolicyEngine::from_yaml(DEFAULT_RULES_YAML)?);
            let redactor = Arc::new(Redactor::default());
            let approvals = ApprovalBroker::new();

            // 监听高危审批请求并推送到前端弹窗
            let mut approval_rx = approvals.subscribe();
            let handle_for_events = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Ok(req) = approval_rx.recv().await {
                    if let Some(win) = handle_for_events.get_webview_window("main") {
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                    let _ = handle_for_events.emit("approval-required", &req);
                }
            });

            // 启动本地 Hook HTTP 服务
            let hook_state = HookServerState {
                storage: storage.clone(),
                policy,
                redactor,
                approvals: approvals.clone(),
            };
            tauri::async_runtime::spawn(async move {
                let addr: SocketAddr = "127.0.0.1:47291".parse().unwrap();
                if let Err(err) = serve_hooks(addr, hook_state).await {
                    tracing::error!("hook server error: {err}");
                }
            });

            app.manage(AppState { storage, approvals });

            // 托盘菜单
            let show_i = MenuItem::with_id(app, "show", "打开 AgentDog", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;

            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "quit" => {
                        let state = app.state::<AppState>();
                        let storage = state.storage.clone();
                        tauri::async_runtime::block_on(async move {
                            storage.shutdown().await;
                        });
                        app.exit(0);
                    }
                    _ => {}
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            // 点击关闭按钮时隐藏到菜单栏，不杀后台看门狗
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_sessions,
            get_session_timeline,
            search_events,
            resolve_approval
        ])
        .run(tauri::generate_context!())
        .expect("error while running AgentDog");
}
