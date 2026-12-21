# RouterX-Zero 设计文档

> All In（Android/Java 1.3.0-test build 214）的 100% Rust 重写。
> 桌面端（Arch / Debian / Windows / macOS）+ Android（API 24+）共享一份核心与一套 Slint UI。
> 与 all-in-desktop 并存，不兼容其数据目录，全新开始。
>
> - 仓库：`github.com/SandroneTeamDev/RouterX-Zero`
> - 许可：GPL-3.0-only（Slint 的 GPLv3 选项）
> - 状态：设计已确认（2026-12-19），进入 M0

---

## 1. 目标与范围

### 1.1 要做

- **入站协议**：`/v1/chat/completions`、`/v1/messages`（Anthropic）、`/v1/responses`（OpenAI Responses）、`/v1beta/models/{model}:generateContent` 与 `:streamGenerateContent`（Gemini）、
  `/v1/images/generations`、`/v1/images/edits`、`/v1/videos`、`/v1/videos/{id}`、`/v1/videos/{id}/content`、`/v1/models`
- **供应商**：27 个内置全部实现（原 All In 的 6 个 placeholder 也要真正实现）+ 自定义 API（chat / responses / anthropic / gemini，多 Key，自定义请求头）
- **账号**：多账号 / 多 Key 管理、启停、冷却、刷新、导出导入
- **模型目录**：自动拉取 + 手选 + 手动补充 + 别名
- **路由**：路由组（`order` / `rotate` / `usage` / `manual`）、账号路由（`rotate` / `usage` / `pace`）、模型白名单、裸模型兜底、会话亲和
- **用量**：账本（月度 jsonl）、统计、热力图、CSV 导出（明细 / 仅失败 / 汇总）
- **隐私**：脱敏规则（邮箱 / 手机 / 座机 / 银行卡 / 身份证 / API Key / 自定义正则）
- **备份**：`.rxbk` 加密信封（PBKDF2-HMAC-SHA256 600k + AES-256-GCM，40 字节头作 AAD）
- **模型能力**：上下文 / 最大输入输出 / 思考档 / 预算 / vllm priority
- **签到**：WorkBuddy、ZCode 赠送、Qoder、MiniMax、Trae；WorkBuddy 成长任务
- **诊断**：失败分类、供应商运行状态、请求明细
- **中间件**：think 标签、system prompt、word guard、model map、参数覆写
- **Guard**：上下文裁剪（maxContextTokens / keepRecent / reserveTokens）、请求体上限、超时
- **Quirks**：签名供应商规则包（照 All In 的 SignedQuirksStore：RSA 验签、版本单调、原子落盘）
- **保活**：KeepAlive / 前台常驻 / 开机自启
- **首次启动**：setup 向导

### 1.2 不做

- 不兼容 All In 的数据（config.json / ledger / AIBK 一概不读）
- 不做 Web 面板（UI 直接调 core）
- 不做 iOS
- 不做托管服务

---

## 2. 技术选型

| 层 | 选择 |
| --- | --- |
| 语言 | Rust 2024 edition |
| UI | Slint 1.19+，`ui-libraries/material`（官方 MD3 组件，MIT）随仓库 vendored |
| 异步 | tokio |
| HTTP 服务 | hyper 1.x + http-body-util |
| HTTP 客户端 | reqwest（rustls）+ 裸 hyper 做 SSE 精细控制 |
| TLS | rustls |
| 序列化 | serde / serde_json |
| 压缩 | zstd、flate2 |
| 加密 | RustCrypto：aes-gcm、pbkdf2、sha2、rand |
| 日志 | tracing |
| 正则 | regex |
| CLI | clap |
| 桌面平台 | winit（Slint 后端）、tray-icon、auto-launch、单实例 |
| Android | Slint `backend-android-activity-06` + android-activity 0.6 + ndk；cargo-apk / cargo-ndk + Gradle |
| 桌面 WebView 登录 | wry |

**「100% Rust」边界**：网关核心、全部 UI、全部逻辑 = Rust。
唯一例外是 `android/` 下的薄平台胶水（前台服务、BootReceiver、WebView 登录 Activity，Java，预计 200–400 行），
因为 Android 系统层没有 Rust 接口。

---

## 3. 仓库结构

```
RouterX-Zero/
├─ Cargo.toml                     workspace
├─ crates/
│  ├─ rx-core/                    配置模型、存储、状态机、路由策略、账本
│  ├─ rx-proto/                   chat / messages / responses / gemini 类型 + 转换 + SSE
│  ├─ rx-providers/               Provider trait + 27 适配器 + 凭据刷新
│  ├─ rx-gateway/                 hyper 服务、鉴权、管线、调度、重试、用量
│  ├─ rx-media/                   图片 / 视频
│  ├─ rx-secure/                  备份信封、隐私脱敏、密钥
│  ├─ rx-ui/                      Slint 页面（.slint）+ 桥接
│  ├─ rx-desktop/                 桌面入口（窗口、托盘、自启）
│  ├─ rx-android/                 Android 入口（android_main）+ JNI
│  └─ rx-cli/                     `rx serve` 等无头命令
├─ ui-libraries/material/         Slint 官方 MD3 组件（MIT，vendored）
├─ android/                       平台胶水（Manifest、前台服务、WebView 登录）
├─ brand/                         logo（2880×2880，gpt-image-2.6-sunburst）
├─ docs/                          DESIGN.md 等
└─ .github/workflows/             CI
```

---

## 4. 进程模型与端口

| | 桌面 | Android |
| --- | --- | --- |
| 形态 | 单进程 GUI（Slint 窗口 + 进程内 tokio 网关）；可选 `rx serve` 无头 | 一个 APK：Activity（UI）+ 前台 Service（网关），同进程 |
| 监听 | `0.0.0.0:3435`（网关 + 管理 API 同口） | 同左 |
| 管理 API | `/api/*` 默认只 loopback | 同左 |
| 备份 | 进程内 | 进程内 |

默认端口 **3435**（避开 3425/3426/9876）。`server.host` 默认 `0.0.0.0`。

---

## 5. 数据目录（全新格式）

| 系统 | 路径 |
| --- | --- |
| Linux | `$XDG_DATA_HOME/routerx-zero/`（默认 `~/.local/share/routerx-zero/`） |
| Windows | `%APPDATA%\RouterX-Zero\` |
| macOS | `~/Library/Application Support/RouterX-Zero/` |
| Android | app 私有 `files/` |

```
config.json            主配置（含凭据，0600）
config.json.bak-<ts>   写前自动备份，保留最近 5 个
ledger-YYYYMM.jsonl    用量账本，月度追加，单行紧凑 JSON
caps/model-caps.json   模型能力
caps/manual-caps.json  人工核实的能力
caps/quirks/           已验签 Quirks 缓存
checkin/records.json   签到记录
logs/                  滚动日志
```

`config.json` 顶层：

```jsonc
{
  "version": 1,
  "server": { "host": "0.0.0.0", "port": 3435, "authKey": "rx-…", "managementKey": "…" },
  "setup":  { "done": true, "doneAt": 0 },
  "providers": [],
  "groups":  [],
  "routing": { "groupsEnabled": false, "bareModelFallback": false, "modelWhitelist": [] },
  "guard": { "enabled": false, "maxContextTokens": 0, "reserveTokens": 4096,
             "keepRecent": 12, "maxOutputTokens": 0, "maxBodyBytes": 1950351,
             "requestTimeoutSeconds": 120, "connectTimeoutSeconds": 30 },
  "privacy": { "enabled": true, "maskEmails": true, "maskPhones": true, "maskLandlines": true,
               "maskBankCards": true, "maskIds": true, "maskApiKeys": true, "customPatterns": [] },
  "middleware": { "thinkTags": { "enabled": true, "mode": "strip" }, "systemPrompt": "",
                  "wordGuard": { "enabled": true, "mode": "mask", "maskWith": "***",
                                 "words": [], "patterns": [] },
                  "modelMap": {}, "paramOverride": { "set": {} } },
  "resilience": { "patienceMillis": 0, "heartbeat": true },
  "affinity": { "enabled": true },
  "network": { "mode": "default" },
  "checkin": { "workers": {} }
}
```

---

## 6. 供应商

```jsonc
// 内置（id 固定，27 个），只需账号/Key/开关
{ "id": "workbuddy", "kind": "native", "enabled": true,
  "accounts": [ { "id": "wb_…", "label": "…", "enabled": true,
                  "access": "…", "refresh": "…", "uid": "…", "domain": "…",
                  "expiresAt": 0, "refreshExpiresAt": 0 } ],
  "models": ["auto", "hy4flash"], "modelMeta": {} }

// 自定义 API
{ "type": "custom-api", "id": "amd", "name": "AMD", "baseUrl": "https://…/v1",
  "protocol": "chat|responses|anthropic|gemini", "authMode": "auto|bearer|x-api-key|x-goog-api-key|headers|none",
  "headers": {}, "keys": [ { "id": "k_…", "label": "主", "value": "sk-…", "enabled": true } ],
  "models": [], "catalogModels": [], "modelAliases": {}, "enabled": true }
```

### 27 个内置

| 类 | 供应商 |
| --- | --- |
| API Key 直通（8） | `deepseek` `siliconflow` `openai` `anthropic` `openrouter` `tencent` `workbuddy-ai` `loomy` |
| 订阅 / 逆向（11） | `zcode` `trae-cn` `catpaw` `deepseek_web` `qoder_cn` `cline` `codex` `antigravity` `github-copilot` `minimax-code` `doubao-work` |
| 账号池（2） | `workbuddy`、`raccoon`（小浣熊） |
| 原 placeholder，**全部实现**（6） | `agentmore` `wenxin_web` `meoo` `runable` `dangbei` `tabbit` |

统一 trait：

```rust
trait Provider {
    fn catalog(&self, ctx: &Ctx) -> Result<Vec<ModelInfo>>;
    fn chat(&self, req: CanonicalRequest) -> Result<SseStream>;
    fn images(&self, req: MediaRequest) -> Result<MediaResponse>;   // 可选
    fn videos(&self, req: VideoRequest) -> Result<VideoResponse>;   // 可选
    fn refresh(&self, cred: &Cred) -> Result<Cred>;                 // 可选
    fn allowance(&self, acc: &Account) -> Option<Allowance>;        // 可选
    fn checkin(&self, acc: &Account) -> Result<CheckinResult>;      // 可选
}
```

---

## 7. 入站管线

```
accept
 → 读 body（上限 maxBodyBytes，超出 413）
 → 鉴权（Authorization: Bearer / x-api-key / ?key=；管理接口另用 managementKey）
 → privacy 脱敏
 → middleware：systemPrompt → modelMap → paramOverride → wordGuard → thinkTags
 → 路由解析：group/<id> | provider/model | 裸模型兜底
 → 候选选择：账号路由 + Key 池 + 冷却过滤 + 在途预留
 → guard：按 maxContextTokens 裁历史（保留 keepRecent）
 → 协议桥：入站格式 → 上游协议的 CanonicalRequest
 → 发送：connectTimeout、requestTimeout、SSE heartbeat
 → 失败分类 → 可重试才重试（换账号 / Key / 目标，最多 failover.maxTargets）
 → SSE 回传（必要时翻译事件）
 → 用量吸收 → 账本落盘 → 计数 → 响应
```

取消语义：客户端断开即取消上游（`downstream_cancel`）。所有上游响应有字节上限。

---

## 8. 协议桥

- 四个协议各有类型：`ChatRequest` / `MessagesRequest` / `ResponsesRequest`
- 中间规范形 `CanonicalRequest { messages: [{role, parts: [Text|Image|ToolUse|ToolResult|Thinking]}], tools, tool_choice, max_tokens, temperature, top_p, stop, stream, reasoning }`
- `chat ↔ messages ↔ responses ↔ gemini` 双向转换；SSE 逐事件翻译，Gemini 原生字段、工具签名和多模态 Part 保留
- 工具调用、图片输入、推理字段（reasoning_content / thinking blocks / reasoning_effort）、缓存 token 计数
- 无法安全转换 → 报错（不静默丢）
- golden 测试

---

## 9. 账号与凭据

- 账号对象：`{ id, providerId, label, enabled, addedAt, lastUsedAt, lastError, state }`，凭据按 provider 不同
- Key 池：最多 256 把，逐把冷却
- 刷新：过期前单飞（mutex + 双检），失败标 `needs_relogin`；刷新防重放（每次成功刷新记录，拒绝重复使用同一 refresh token）
- 登录：OAuth loopback / PKCE（codex、antigravity）；device code（cline、github-copilot、qoder_cn、minimax-code、zcode、catpaw）；网页 state 轮询（workbuddy、workbuddy-ai）；WebView 抓取（raccoon、deepseek_web、doubao-work、trae-cn、loomy 及 6 个原 placeholder）；粘贴 Token / JSON 导入（全部兜底）
- WebView：Android 用薄 Java Activity，桌面用 wry
- 导出：JSON（选中/整池），导入合并

---

## 10. 路由

**路由组**：`order` 顺序主备 / `rotate` 轮询 / `usage` 低负载 / `manual` 指定。
**账号路由**：`rotate` / `usage` / `pace`。
**亲和**：`affinity.enabled` 同会话固定账号。
**冷却**：401/429/超时按策略冷却，自动恢复。
**白名单**：`routing.modelWhitelist`；**裸模型兜底**：`routing.bareModelFallback`。

---

## 11. 账本 / 统计 / CSV

账本行（`ledger-YYYYMM.jsonl`）：

```jsonc
{"t":1794500000,"reqId":"…","prov":"workbuddy","model":"glm-5.3",
 "req":"workbuddy/glm-5.3","in":1200,"out":456,"reas":0,"cr":800,"cw":0,
 "ms":2345,"ttftMs":500,"st":200,"attempt":1,"tries":1,
 "usageSource":"known","failureKind":"","session":"h…"}
```

- 汇总：天 / 模型 / 供应商；请求数、失败数、token、缓存命中率、平均 TTFT、平均耗时、解码速率
- 热力图：小时 × 星期
- CSV：①全部流水（42 列）②仅失败与异常诊断 ③模型/供应商汇总（16 列 + TOTAL）
  UTF-8 BOM、公式注入中和、移动端上限 5000 行 / 6 MiB
- 时间范围：今天 / 近 1 天 / 7 天 / 30 天 / 指定日期 / 全部
- 内存聚合 + 重启回放，不建 SQLite

---

## 12. 诊断与失败分类

kind：`auth | rate_limit | context_length | policy_refusal | local_refusal | downstream_cancel | request | overload | upstream_explicit_error | network | timeout | unknown`
记录：阶段、upstreamStatus、kind、transport、重试次数。
供应商级运行状态：推理结果 / 额度观测 / 凭据续期。

---

## 13. 隐私 / 中间件 / Guard

- 脱敏正则照 All In：API Key（`sk-` `ghp_` `github_pat_` `xox` `AIza` `Bearer`）、邮箱、手机、座机、银行卡、身份证、自定义
- 中间件：thinkTags、systemPrompt、wordGuard、modelMap、paramOverride
- Guard：超 maxContextTokens 从最旧消息裁，保留 keepRecent；maxBodyBytes 读取时掐

---

## 14. 加密备份 `.rxbk`

- magic `RXBK`，version，flags，kdf，iterations，salt 16B，nonce 12B，40 字节头作 AAD
- PBKDF2-HMAC-SHA256 600000 + AES-256-GCM
- 内容：config.json（不含网关口令/管理口令）+ 账号凭据
- 导出选密码 / 导入弹密码（合并或覆盖）
- Android 走 SAF

---

## 15. 管理 API（`/api/*`，loopback）

`status`、`config`、`providers`（CRUD/启停）、`providers/custom/catalog`、`auth/<provider>/init|poll`、
`account-ops/*`、`keys`、`groups`、`routing`、`usage/summary|heatmap|csv`、`privacy`、`middleware`、
`guard`、`diagnostics`、`quota`、`checkin/*`、`workbuddy/tasks/*`、`backup/export|import`、`setup`、`quirks`

---

## 16. UI（Slint + MD3）

- **桌面**：左侧 NavigationRail（总览 / 接入 / 供应商 / 路由 / 用量 / 隐私 / 签到 / 设置），内容区 MD3 Card / List / FAB；托盘、关窗最小化、开机自启、单实例
- **Android**：底部 NavigationBar（总览 / 供应商 / 路由 / 用量 / 设置）；OOBE 向导；安全区 padding
- 组件：`ui-libraries/material` 的 AppBar、NavigationRail/NavigationBar、Card、ListItem、Chip、TextField、
  Switch、Dialog、SnackBar、FAB、Tabs、SegmentedButton 等
- 视觉参考 RikkaHub 的材质用法，不抄布局

---

## 17. Android 平台层

- 权限：`INTERNET`、`FOREGROUND_SERVICE`、`FOREGROUND_SERVICE_DATA_SYNC`、`POST_NOTIFICATIONS`(13+)、`RECEIVE_BOOT_COMPLETED`、`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`
- NativeActivity（android-activity 0.6）→ `android_main`
- 前台服务（常驻通知 + 停止）、BootReceiver、电池优化引导、WifiLock/WakeLock
- WebView 登录 Activity（Java，约 100 行）
- 网络：同桌面 `network` 配置

---

## 18. CI/CD（GitHub Actions）

- push `main`、tag `v*`
- `fmt` / `clippy` / `cargo test`
- desktop：ubuntu `.deb` + `.tar.gz`；windows `.zip`；macos `.dmg`/`.zip`（x86_64 + aarch64）
- android：ubuntu + NDK 28 + cargo-ndk → arm64-v8a + armeabi-v7a + x86_64 → 签名 APK（keystore secrets）
- release：tag 打 GitHub Release
- 签名：TsukiLight keystore（别名 `yuexusi`，OU Trivium），secrets 注入

---

## 19. 测试

- `rx-proto`：三协议互转 golden + SSE 增量（半包、乱序、注释、`[DONE]`）
- `rx-core`：路由策略、账号路由、账本聚合、CSV 注入中和
- `rx-secure`：备份往返 + 篡改检测；脱敏正则
- `rx-gateway`：mock 上游，整条管线 + 取消 + 超时 + 重试
- 桌面 `cargo test`；Android 真机/模拟器手测（minSdk 24）

---

## 20. 里程碑

| 阶段 | 内容 | 验收 |
| --- | --- | --- |
| M0 | 骨架 + CI + Slint hello（桌面窗口 + Android APK） | CI 绿，二端能跑 |
| M1 | config/存储 + API Key 供应商 + 自定义 API + `/v1/chat/completions` + `/v1/models` + 账本 | curl 通 |
| M2 | `/v1/messages` `/v1/responses` 协议桥 + SSE + images/videos | 三协议互测 |
| M2.5 | Gemini 上游与 `/v1beta` 原生入站 + 多模态/工具/思考签名 | Gemini 协议互测 |
| M3 | 账号池 + 登录流程 | 真号登录成功 |
| M4 | 路由 + guard + 中间件 + 隐私 + 诊断 + CSV + quirks | 单测 + 手测 |
| M5 | Slint UI 全页面 + Android 前台服务/自启/保活 | 真机可用 |
| M6 | 备份 + 签到 + 打包 + Release | v0.1.0 |
