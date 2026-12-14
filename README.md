# AgentDog

面向个人开发者的本地 AI Agent 行为日志监控与安全看门狗（Rust + Tauri v2）。

- **纯离线隐私优先**：所有行为日志存储在本地 `~/.agentdog/data.db`（SQLite WAL + FTS5），零云端上报。
- **自动敏感信息脱敏**：落盘前自动遮罩 API Key、JWT、PEM 私钥，并将本机用户目录归一化为 `~`。
- **高危操作实时拦截**：通过本地 Hook 服务（`127.0.0.1:47291`）在 `PreToolUse` 阶段匹配规则并弹窗审批。
- **时间线回放与全文检索**：按会话串联用户输入、工具调用、Shell 执行与文件变更，支持中英文 FTS5 检索。

## 目录结构

```text
agentdog/
├── crates/
│   ├── agentdog-core/        # 事件模型、脱敏器、策略引擎、FTS5 文本提取
│   ├── agentdog-storage/     # SQLite WAL + FTS5、mpsc 微批写入 Actor
│   └── agentdog-collectors/  # axum 本地 Hook 服务、oneshot 阻塞审批通道
├── src-tauri/                # Tauri v2 桌面壳、托盘、IPC Commands
├── ui/                       # React + TypeScript + Tailwind CSS 界面
├── rules/default-rules.yaml  # 默认个人安全规则集
└── scripts/claude-hook.sh    # Claude Code Hook 接入脚本
```

## 快速启动

### 1. 环境准备
- Rust >= 1.78
- Node.js >= 20 & pnpm（或 npm）
- Tauri v2 系统依赖（macOS 仅需 Xcode Command Line Tools）

### 2. 验证 Rust 核心与单元测试
```bash
cargo test --workspace
```

### 3. 启动桌面端开发模式
```bash
cd ui && npm install
cd .. && cargo tauri dev
```

### 4. 接入 Claude Code Hook（示例）
将 `scripts/claude-hook.sh` 放到本机可执行路径，并在 `~/.claude/settings.json` 中配置：

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash|Write|Edit|Read",
        "hooks": [
          {
            "type": "command",
            "command": "/path/to/agentdog/scripts/claude-hook.sh pre"
          }
        ]
      }
    ],
    "PostToolUse": [
      {
        "matcher": "Bash|Write|Edit|Read",
        "hooks": [
          {
            "type": "command",
            "command": "/path/to/agentdog/scripts/claude-hook.sh post"
          }
        ]
      }
    ]
  }
}
```

> 注：如果 AgentDog 未运行，脚本默认放行（fail-open），不会卡死你的日常开发流程。
