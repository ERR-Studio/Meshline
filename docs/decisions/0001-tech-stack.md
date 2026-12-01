# ADR 0001 · 技术栈总览：Rust workspace + libp2p + Tauri，UI 选 Vue 3

- **状态**：提议
- **日期**：2026-12-01
- **关联**：规格「客户端技术栈」、「统一二进制与角色配置」、§2 网络层、§7 可扩展性、§8 组件关系；
  `C-UI-1`、`C-UI-3`、`C-ROLE-1`、`C-ROLE-2`、`C-NET-1`、`C-DISC-1`、`C-SEC-9`；`docs/ARCHITECTURE.md`

## 背景

规格已经把技术栈的骨架定死了三件事：客户端壳是 Tauri，不用 Electron（`C-UI-1`）；发布物按平台
打包，不按角色打包（`C-UI-3`）；所有节点跑同一份编译产物，角色由配置切换（`C-ROLE-1`）。

规格留白的只有一处：网页 UI 框架用 Vue 还是 React。但这条选择题同时牵连另外两个没有写下来、
却必须现在定的东西——网络层的具体实现库，以及"链的验证者二进制"与「只有一个可执行产物」之间
的关系。后者在 ADR-0008 里单独处理，本条只给出总览与依赖方向。

三条已确认约束决定了技术栈的形状：

1. **同一份二进制**（`C-ROLE-1`、`C-ROLE-2`）：relay、storage、client 三种职责必须能在同一个
   编译产物里按配置开关，因此语言不能按角色分家。
2. **端到端加密与元数据保护贯穿每一层**（§6，`C-SEC-2`）：密码学原语必须能在同一进程内被网络层、
   消息层、存储层共享类型，而不是跨语言通过线格式拼装。
3. **低端设备与断网可用**（「传输层」，`C-LINK-3`）：安装体积与运行时内存是硬指标，不是优化项。

## 决策

### 语言与工作区

Rust workspace，成员固定为 `docs/ARCHITECTURE.md` 列出的十个 crate，`meshline-node` 是唯一
可执行产物（`C-ROLE-2`）。本条不新增 crate、不改布局；P7 引入 Tauri 客户端 crate 时按
ARCHITECTURE.md 的说明变成十一个。

依赖方向仍然单向，且 `meshline-node` 是唯一读配置的地方：它根据角色开关装配组件，因此
「纯 relay 节点」只是没装配 `meshline-storage` 的存放后端，「客户端角色」只是没启用 relay 与
storage 的对外服务能力。**能力清单与角色无关**（`C-ROLE-4`），二进制里代码始终都在。

### 网络层：libp2p

互联网通道用 `libp2p`（Rust 实现），因为它一次性提供了本规格需要的四件东西，且四者之间的
互操作已经在真实网络里验证过：

- **DCUtR** 打洞（`libp2p-dcutr`），配合 `libp2p-autonat` 判定 NAT 类型 —— 落点 `meshline-internet`
  的 `DialPlan`，见 ADR-0004。
- **circuit relay v2**（`libp2p-relay`）作为可选回退路径，HOP/STOP 两侧都由同一二进制实现
  （`C-ROLE-5`）。
- **Kademlia**（`libp2p-kad`）做节点发现 —— 见 ADR-0012。
- **gossipsub** 做吊销广播与 bootstrap 列表传播等控制面扩散 —— 见 ADR-0006。

自研一套打洞 + DHT 会比用 libp2p 多花三到六个月，且几乎没有可能做得更稳。

### 消息与存储

两者都是工作区内的普通 crate，跑在 `tokio` 上，对外暴露窄 trait。二者之间**不得有编译期依赖**
（`C-MSG-1`），只通过 `meshline-core` 里的接缝类型协作。

### 链

链的 runtime 与验证者节点放在独立 workspace（`chain/`），不进入 `crates/` 工作区，见 ADR-0008。
客户端不跑全节点，用嵌入的 smoldot 轻客户端 + 可配置的 RPC 端点，因此不存在"必须经过某个 RPC
服务器"的中心依赖（`C-MAP-2`）。

### UI：Vue 3 + TypeScript + Vite

选 **Vue 3**（`<script setup>` + Composition API + TypeScript），不用 React。

理由两句话说完：Tauri 各平台的 webview 版本参差、低端安卓机上内存与启动时间是真实瓶颈，
Vue 3 的运行时体积（gzip 后约 34 KB）与细粒度响应式更新比 React 加调度器更省，直接对应规格
「适配低性能设备」的目标；同时 `<script setup>` 让组件的 props/emits 有完整类型推导，
在只有少数人读代码的仓库里比 `useEffect` 依赖数组更容易审查。

### 构建与工具链

- Rust 版本由仓库根的 `rust-toolchain.toml` 钉死，CI 与本地一致。
- 前端 `pnpm` + Vite，产物由 Tauri 打进壳；不用 SSR，因为没有任何服务端渲染需求。
- 跨 crate 的公开类型在 `meshline-core` 定义，内部结构与线格式分离。

## 备选方案

**Electron**：规格直接排除（`C-UI-1`）。安装体积、内存占用与低端设备适配三项全部不达标。

**自研打洞 + 自研 DHT**：DCUtR 与 Kademlia 的边界情况（对称 NAT、CGNAT、双栈、NAT 类型漂移）
是多年实测积累的，自研等于把最贵的风险放到项目最早期。

**Flutter / 原生 UI**：违反「同一套 web UI 框架、三端表现一致」的已确认约束，且需要三份 UI
代码线，与 `C-ROLE-2` 不允许功能分叉的精神冲突。

**React**：可行，但在这个项目里没有净收益。它的生态优势主要来自服务端渲染与大型组件库，本项目
两者都不用；代价是更大的运行时与更容易失控的重复渲染。团队若已深度熟悉 React，这一条可以推翻，
但必须在 P7 开始前推翻，不能中途换。

**用 TypeScript/Node 写服务端组件**：会让密码学类型跨语言，违反约束 2。Node 侧只剩 UI。

## 后果

- 构建时长会上升：Substrate runtime 的 wasm 编译在 ADR-0008 落地后显著拉长 CI。需要缓存
  `target/` 或上 sccache，否则 PR 反馈会慢到不可接受。这是 CI 变更，由 Captain 安排。
- 三个平台的 webview 差异（规格已预警，`C-UI-2`）全部落在 P7，需要真机回归清单：Windows
  WebView2 版本下限、Linux WebKitGTK 的字形与输入法、Android System WebView 的滚动惯性、
  iOS WKWebView 的后台策略。
- libp2p 的 MSRV 与本仓库的 `rust-version` 需要对齐；升级 libp2p 会让整个工作区跟着升级，
  这是 `C-EXT-2` 意义上的破坏性变更，PR 里必须写清。
- `meshline-node` 成为角色的唯一真实来源：任何「按平台编译条件剔除能力」的写法都视为违反
  `C-ROLE-4`。

## 待拍板

**已由 raiot 于 2026-12-01 拍板：接受本条建议** —— UI 框架采用 Vue 3（`<script setup>` +
TypeScript + Vite），不用 React。

其余两项是 Captain 默认，不另开问题：`meshline-node` 仍是唯一可执行产物；Tauri 客户端 crate 在 P7
引入，P1–P6 期间各能力都可装配但尚无 UI。

遗留问题：无。
