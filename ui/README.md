# ui/ — Meshline 客户端界面

一套网页 UI，同时给 Linux、Windows 与手机用；壳是 Tauri v2（见 `app/`），不是 Electron（C-UI-1）。
Vue 3 + Vite + TypeScript，包管理器是 pnpm。除 Vue 之外没有 UI 框架依赖，样式是仓库自己的 CSS。

## 怎么跑

```bash
pnpm install
pnpm typecheck     # vue-tsc --noEmit
pnpm test          # vitest run
pnpm build         # 产物在 ui/dist，由 app/ 打包进安装包
```

`pnpm dev` 起的是纯 Vite 服务。**在浏览器里看不到会话**：数据只能来自外壳里的 `ClientApi`，浏览器里
既没有角色配置也没有节点，界面会显示「没有 Tauri 外壳」而不是摆一个假的聊天列表。要看真实界面：

```bash
pnpm --dir ../app install
pnpm --dir ../app dev      # 同时起 Vite 与 Tauri 窗口
```

## 目录

| 目录 | 职责 |
| --- | --- |
| `src/api/` | `ClientApi` 接口与它的线上形状（`types.ts` 逐字对应 Rust 的 DTO）、Tauri 传输层、失败封装 |
| `src/domain/` | 规格约束的可执行判断：发送权限、状态文案、角色文案 |
| `src/state/` | 单例会话状态。所有字段都来自 `ClientApi`，界面不自造数据 |
| `src/components/` | 侧栏、会话行、消息气泡、三态徽章、输入框、空状态、失败条 |
| `src/screens/` | 私聊、群组、Channel、加联系人、设置 |
| `src/styles/` | 按职责拆开的 CSS，`index.css` 是入口 |

## 规格在代码里的落点

- **Channel 没有回复入口是结构性的**。`Composer.vue` 的 props 只接受 `ComposerGrant`，而这个类型
  只能由 `domain/capability.ts` 的 `composerGrant()` 产出，它对 `channel` 一律返回 `null`。所以
  Channel 视图根本组不出输入框，不是拿 CSS 藏起来。`src/structure.test.ts` 直接读源文件守着这条：
  只有 `DirectChatView.vue` 与 `GroupView.vue` 引用了 Composer。
- **三态状态机只有三个值**（C-SM-2）。`MessageState` 是封闭联合类型，界面没有「已读」可显示，
  每一条消息气泡都显式渲染「本地待上链 / 已上链待投递 / 已投递」。
- **角色只被显示，不被推断**（C-ROLE-3）。侧栏底部与设置页读的都是外壳给的 `startup.role`；
  界面没有「切换角色」的入口，因为角色只从配置文件来。
- **没有假成功**。发送、加好友、读余额在真实节点接线之前都会失败，界面把失败类别（例如
  `node-not-wired`）原样显示出来。
- **离线可用**：没有远程字体、CDN 脚本或任何网络请求，系统字体栈 + 本地 CSS。

## 体积

`pnpm build` 的实测（2026-12-01，Linux x86_64）：JS 85.4 kB（gzip 33.4 kB）、CSS 8.5 kB
（gzip 2.4 kB）、`ui/dist` 合计约 95 kB。CI 的 `ui` job 会把每次的数字写进 job summary。

## 平台差异

三端用的是同一个系统 webview 内核，表现不完全一致（C-UI-2）。逐平台要测的点在 `app/README.md`
的「webview 差异风险清单」里。

## 下一步

真实节点 API 落地后，改的是 Rust 侧的 `ClientApi` 实现；`ui/src/api/tauriClient.ts` 与所有界面
都不需要动。目前替身实现 `StandInClientApi` 会持续在界面顶部标注数据来源。
