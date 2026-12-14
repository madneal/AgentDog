import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ApprovalRequest, EventRow, SessionSummary } from "./types";

const RISK_LABELS = ["Info", "Low", "Medium", "High", "Critical"];
const RISK_STYLES = [
  "bg-slate-700/70 text-slate-300",
  "bg-sky-900/60 text-sky-300",
  "bg-amber-900/60 text-amber-300",
  "bg-orange-900/70 text-orange-200",
  "bg-rose-900/80 text-rose-200",
];

export default function App() {
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [activeSession, setActiveSession] = useState<string | null>(null);
  const [events, setEvents] = useState<EventRow[]>([]);
  const [query, setQuery] = useState("");
  const [onlyAlerts, setOnlyAlerts] = useState(false);
  const [approval, setApproval] = useState<ApprovalRequest | null>(null);

  const loadSessions = async () => {
    const list = await invoke<SessionSummary[]>("list_sessions", { limit: 50, offset: 0 });
    setSessions(list);
    if (!activeSession && list.length > 0) {
      setActiveSession(list[0].id);
    }
  };

  const loadEvents = async () => {
    if (query.trim() || onlyAlerts) {
      const rows = await invoke<EventRow[]>("search_events", {
        filter: {
          query,
          min_risk: onlyAlerts ? 2 : null,
          limit: 100,
        },
      });
      setEvents(rows);
    } else if (activeSession) {
      const rows = await invoke<EventRow[]>("get_session_timeline", {
        sessionId: activeSession,
      });
      setEvents(rows);
    }
  };

  useEffect(() => {
    loadSessions();
    const timer = setInterval(loadSessions, 4000);
    const unlistenPromise = listen<ApprovalRequest>("approval-required", (e) => {
      setApproval(e.payload);
    });
    return () => {
      clearInterval(timer);
      unlistenPromise.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    loadEvents();
  }, [activeSession, query, onlyAlerts]);

  const handleDecision = async (allow: boolean) => {
    if (!approval) return;
    await invoke("resolve_approval", { requestId: approval.request_id, allow });
    setApproval(null);
    setTimeout(() => {
      loadSessions();
      loadEvents();
    }, 300);
  };

  return (
    <div className="flex h-screen bg-[#181c22] text-slate-100">
      {/* 左侧会话栏 */}
      <aside className="w-72 border-r border-slate-800 bg-[#1e242c] flex flex-col">
        <div className="p-4 border-b border-slate-800 flex items-center justify-between">
          <div>
            <h1 className="text-base font-semibold tracking-tight text-slate-100">AgentDog</h1>
            <p className="text-xs text-slate-400">本地看门狗 · 127.0.0.1:47291</p>
          </div>
          <span className="h-2.5 w-2.5 rounded-full bg-emerald-400" title="监听中" />
        </div>

        <div className="flex-1 overflow-y-auto p-2 space-y-1">
          {sessions.length === 0 && (
            <div className="p-4 text-xs text-slate-400 leading-relaxed">
              暂无会话记录。配置 Claude Code Hook 后，Agent 行为会实时出现在这里。
            </div>
          )}
          {sessions.map((s) => (
            <button
              key={s.id}
              onClick={() => {
                setQuery("");
                setOnlyAlerts(false);
                setActiveSession(s.id);
              }}
              className={`w-full text-left p-3 rounded-lg transition ${
                activeSession === s.id && !query && !onlyAlerts
                  ? "bg-[#4f6272]/40 border border-[#6e8496]/50"
                  : "hover:bg-slate-800/70 border border-transparent"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-slate-200 truncate">
                  {s.title || s.id.slice(0, 12)}
                </span>
                {s.alert_count > 0 && (
                  <span className="px-1.5 py-0.5 text-[10px] rounded bg-rose-900/70 text-rose-200">
                    {s.alert_count} 告警
                  </span>
                )}
              </div>
              <div className="mt-1 flex items-center justify-between text-[11px] text-slate-400">
                <span>{s.agent_kind}</span>
                <span>{s.event_count} 事件</span>
              </div>
            </button>
          ))}
        </div>
      </aside>

      {/* 右侧时间线与检索 */}
      <main className="flex-1 flex flex-col min-w-0">
        <header className="p-3 border-b border-slate-800 flex items-center gap-3 bg-[#1b2028]">
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="全文检索命令、文件路径、规则名..."
            className="flex-1 bg-[#14181e] border border-slate-700/80 rounded-lg px-3 py-1.5 text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-[#6e8496]"
          />
          <button
            onClick={() => setOnlyAlerts((v) => !v)}
            className={`px-3 py-1.5 rounded-lg text-xs font-medium border transition ${
              onlyAlerts
                ? "bg-rose-900/60 border-rose-700 text-rose-100"
                : "bg-slate-800/70 border-slate-700 text-slate-300 hover:bg-slate-700/70"
            }`}
          >
            仅看告警
          </button>
        </header>

        <section className="flex-1 overflow-y-auto p-4 space-y-2.5">
          {events.map((ev) => (
            <div
              key={ev.id}
              className="p-3.5 rounded-xl bg-[#202630] border border-slate-800/90 hover:border-slate-700 transition"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <span
                    className={`px-2 py-0.5 rounded text-[11px] font-medium ${
                      RISK_STYLES[ev.risk_level] || RISK_STYLES[0]
                    }`}
                  >
                    {RISK_LABELS[ev.risk_level] || "Info"}
                  </span>
                  <span className="text-xs font-mono text-slate-400">{ev.event_kind}</span>
                  <span className="text-sm text-slate-100 truncate">{ev.summary}</span>
                </div>
                <span className="text-[11px] text-slate-500 shrink-0">
                  {new Date(ev.timestamp_ms).toLocaleTimeString()}
                </span>
              </div>
              <div className="mt-2 flex items-center gap-3 text-[11px] text-slate-400">
                <span>决策: {ev.decision}</span>
                {ev.rule_id && <span className="text-amber-300">规则: {ev.rule_id}</span>}
                {ev.target && <span className="font-mono truncate">目标: {ev.target}</span>}
              </div>
            </div>
          ))}
        </section>
      </main>

      {/* 高危操作实时审批弹窗 */}
      {approval && (
        <div className="fixed inset-0 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4 z-50">
          <div className="w-full max-w-lg rounded-2xl bg-[#222934] border border-slate-700 shadow-2xl p-5">
            <div className="flex items-center justify-between">
              <span className="text-xs font-semibold uppercase tracking-wider text-amber-300">
                AgentDog 高危操作拦截
              </span>
              <span className="text-xs text-slate-400">{approval.agent}</span>
            </div>
            <h2 className="mt-2 text-lg font-semibold text-white">{approval.rule_name}</h2>
            <p className="mt-1 text-sm text-slate-300">{approval.summary}</p>
            <pre className="mt-3 p-3 rounded-lg bg-[#14181e] text-xs font-mono text-slate-200 overflow-x-auto whitespace-pre-wrap max-h-48">
              {approval.detail}
            </pre>
            <div className="mt-5 flex justify-end gap-2.5">
              <button
                onClick={() => handleDecision(false)}
                className="px-4 py-2 rounded-lg text-sm font-medium bg-rose-700 hover:bg-rose-600 text-white"
              >
                拒绝执行
              </button>
              <button
                onClick={() => handleDecision(true)}
                className="px-4 py-2 rounded-lg text-sm font-medium bg-[#4f6272] hover:bg-[#5e7487] text-white"
              >
                仅本次放行
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
