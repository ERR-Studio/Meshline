# app/ — Tauri v2 外壳

一个窗口，装载 `ui/` 的构建产物，把角色配置文件读成界面能显示的角色，并把 `ClientApi` 接进 Tauri
的命令层。Rust 侧刻意薄：不做业务判断，不碰加密，不碰网络——那些属于 `meshline-node`（C-ROLE-1、
C-ROLE-2）。外壳不是第二个产品：产品始终只有 `meshline-node` 这一份二进制，桌面图标只是它的前端。

## 怎么跑

```bash
pnpm install                 # 只装 @tauri-apps/cli
pnpm --dir ../ui install     # UI 依赖

pnpm dev                     # 开发：起 Vite（5173）并打开窗口
pnpm build                   # 生产：构建 UI，编译 release，产出 .deb
```

Linux 需要系统库（CI 的 `app` job 就装这些）：

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

`pnpm check` 在 `src-tauri/` 里跑 `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
（不要直接在这个目录里跑 cargo：`app/` 自己没有 manifest，cargo 会退回根工作区，而外壳恰恰被根工作区排除了）。

`src-tauri` 是一个**独立 workspace**（根 `Cargo.toml` 用 `exclude` 把它排除）。原因很直接：Tauri
依赖 webkit2gtk 等系统库，如果混进根工作区，`ci.yml` 的 fmt / clippy / test 门禁就会在没装系统库的
runner 上失败。

## 角色配置

角色只从配置文件来，没有 `--role` 这类开关，也没有第二个入口（C-ROLE-1、C-ROLE-3）。格式按
ADR-0013（`docs/decisions/0013-role-config.md`）。

找文件顺序：

1. `--config <path>`（或 `--config=<path>`）；
2. 环境变量 `MESHLINE_CONFIG`；
3. 平台默认位置，用户级优先于系统级：
   - Linux：`$XDG_CONFIG_HOME/meshline/config.toml`（否则 `~/.config/meshline/config.toml`），其次 `/etc/meshline/config.toml`
   - macOS：`~/Library/Application Support/Meshline/config.toml`，其次 `/Library/Application Support/Meshline/config.toml`
   - Windows：`%APPDATA%\Meshline\config.toml`，其次 `%PROGRAMDATA%\Meshline\config.toml`

文件一个都找不到：按普通用户设备的默认角色（`client`）启动，界面显示「默认值」。文件存在却读不出来：
**报错并在启动页显示原因**，绝不退回一个猜出来的角色——那会让一台本该转发或存储的服务器悄悄降级。

```toml
schema_version = 1
profile_name   = "home-server"

[node]
roles = ["client", "relay", "storage"]

[network]
public_addresses = ["/ip4/203.0.113.7/tcp/4001"]
```

外壳按需读取，只认四样东西：`schema_version`、`profile_name`、`[node].roles`、`[network].public_addresses`。
整份 schema 的校验属于 `meshline-node check-config`（ADR-0013 §3），外壳不重做一遍——否则同一份文件会有
两套判定，节点接受的配置可能被界面拒绝。外壳自己只拒绝三种情况：TOML 读不出来、`schema_version`
不认识、启用了需要公网地址的角色却没有地址（与 `Role::needs_public_address` 一致）。角色的语义（四个
角色、谁需要公网地址、编译进来哪些能力）直接取自 `meshline-node` 的类型。

## ClientApi 接缝

- `src-tauri/src/client/api.rs`：`ClientApi` trait。读路径返回 `Startup` / 会话 / 消息，写路径返回
  `ClientApiError`（`node-unavailable`、`vault-locked`、`vault-tampered`、`stand-in`、`not-found`、
  `config-invalid`、`invalid-request`、`internal`；`node-not-wired` 只剩替身会用）。`vault-locked`
  是「问一次口令还能打开」，`vault-tampered` 是「文件变了，重输没有用」——两件事在界面上是两屏。
- `src-tauri/src/client/errors.rs`：失败形状。UI 只按类别分支，不解析后端文案。
- `src-tauri/src/client/types.rs`、`startup.rs`：线上形状，字段名与 `ui/src/api/types.ts` 一一对应，
  由单元测试钉住序列化结果。
- `src-tauri/src/client/node/`：**唯一的真实实现** `NodeClientApi`，背后是一个真的 `meshline_node::Node`。
  配置用节点自己的 `NodeConfig` 解析（不再有第二个读取器），角色、联系人、发送、三态状态全部走节点；
  Coin 余额由 `node/balance.rs` 里一个**有名字**的替身 `IncentiveClientStandIn` 顶着，界面显示这个名字。
- `src-tauri/src/client/standin.rs`、`catalogue.rs`：内存替身与样本，**只在测试里编译**（`#[cfg(test)]`）。
- `src-tauri/src/lib.rs`：`client()` 是整份外壳里**唯一**一次决定「数据从哪来」的地方。
- 命令层 `src-tauri/src/commands.rs` 只做转发，不吞错误；命令是 `async` 的，实际工作丢进阻塞线程池
  （节点要求在自己那个运行时上跑）。

`Startup` 里的 `provenance` 有三种取值，界面各有一套文案：

| provenance | 含义 | 界面 |
| --- | --- | --- |
| `node` | 背后是真节点 | 没有横幅；仍在替身上的那一小段（余额）在设置页里按名字列出 |
| `stand-in` | 整个后端是替身样本（只出现在测试构建里） | 横幅说出替身的名字 |
| `unavailable` | 节点没起来 | 横幅给出节点自己的原因，会话列表显示失败而不是空列表 |

### 收到的消息怎么进界面

节点在 `deliver_message` 里收到一条消息时会推一条 `NodeEvent`（`crates/meshline-node/src/node/events.rs`）。
外壳的 `client/node/pump.rs` 订阅它，把消息记进本端记录并 emit 成 Tauri 事件：

- `meshline://message`：一条收到的消息，UI 直接插进开着的会话，不刷新、不轮询；
- `meshline://message-state`：本端消息的状态推进（例如接收方确认后的「已投递」），UI 就地换徽标。

节点的这个事件流是可选接缝：没有订阅者时消息流程与之前完全一样，节点自己的
`tests/events.rs` 把两种情况都钉住了。

## 首次启动：配置与身份

装好的客户端第一次启动时，目录里什么都没有。外壳因此自己写下 C-ROLE-3 的默认值
（`src-tauri/src/client/provision.rs`）：一份 `client` 角色的配置，`data_dir` 在平台的应用数据
目录下，监听只开回环、端口交给内核挑。已有的配置文件一律不动，`--config` / `MESHLINE_CONFIG`
指过去了也不会被覆盖。

配置的 `keystore` 是 `file`，所以第一次启动会问一句口令（界面会让人确认一遍），状态库由这句口令
封盘；紧接着外壳用这把钥匙造一份设备身份（`host/vault.rs` 的 `ensure_identity`），身份文件已经
存在时不动它。`meshline-node init-keystore` 是同一件事的命令行版本。

默认只监听 `127.0.0.1` 是有意的：节点只把「已解析、非通配」的监听地址写进联系人卡片，默认的
`0.0.0.0:4001` 会被判成拨不通。要让别的机器连进来，把 `[network].public_addresses` 换成自己的
地址（同一台机器上的第二个实例还要换端口）。

## 打包和体积

`pnpm build` 按 `tauri.conf.json` 的 `bundle.targets` 打包：Linux 默认 `deb` + `appimage`。
其它平台用 `pnpm tauri build --bundles nsis`、`--bundles app,dmg` 覆盖（`targets` 里写着的
`deb` / `appimage` 在非 Linux 上不适用）。可下载的版本由 `.github/workflows/release.yml` 在
`v*` 标签上产出，三个平台一起。

安装包里只有外壳：节点被编进外壳自己的进程（`C-ROLE-1`），装好就能起一个真节点。想跑中继 / 存储 /
引导节点的用户下载同一个 Release 里的 `meshline-node`，它和外壳里编进去的是同一份产物。

`bundle.resources` 与 `bundle.deb.files` 把仓库根目录的 `LICENSE` 放进包里
（`.deb` 落在 `/usr/share/doc/meshline/copyright`）：分发的每一份都带着 GPL-3.0-or-later 的全文。

CI 的 `app` job 会把可执行文件与 `.deb` 的字节数写进 job summary，随时看「几 MB」这个目标有没有
跑偏。规格的目标是单数字 MB 级别；系统 webview 由系统提供，不随包分发，这是这个方案能小的原因。

## webview 差异风险清单（C-UI-2）

三端不是同一个内核，不能假定行为一致。上线前每端至少验证下面这些：

### Linux / WebKitGTK（本 PR 的打包目标）

- **系统版本跨度**：Ubuntu 22.04 是 WebKitGTK 2.36，24.04 是 2.5x；`color-mix()`、`@import` 顺序、
  `:has()` 的实现差别要实测。界面用到的 CSS 尽量停在两年前就稳定的特性集。
- **字体**：无 `Noto Sans CJK` 的机器会退到别的 CJK 字体，中文行高与截断会变，需要看窄宽度下的
  省略号行为。
- **输入法**：IBus / Fcitx5 的候选窗定位与 `keydown.enter` 的交互——回车发送与候选确认容易打架，
  必须用真实输入法测，不能只用 ASCII。
- **高 DPI**：HiDPI 缩放下 1px 边框与头像形状（圆形 / 圆角方 / 方角）是否仍可区分。
- **深色模式**：`prefers-color-scheme` 是否跟随系统；不跟随的发行版要考虑后续手动开关。
- **渲染后端**：无 GPU 或软件渲染（`WEBKIT_DISABLE_COMPOSITING_MODE=1`）下滚动与渐变是否正常。

### Windows / WebView2

- **运行时依赖**：WebView2 采用常青版还是固定版；没装运行时的新机器是否需要引导安装。
- **内核差异**：Chromium 系，但 `position: sticky`、`backdrop-filter`、滚动条样式与 Linux 不同。
- **字体**：默认 `Microsoft YaHei` 的中文度量与 Linux 不同，会话行里的单行截断要重看。
- **输入法**：微软拼音的候选窗与 Ctrl+Enter 之类组合键的冲突。
- **剪贴板与拖拽**：后续粘贴短码要测系统剪贴板权限。
- **文件名与路径**：角色配置路径是 `%APPDATA%`，含空格与中文用户名时启动要能读到。

### iOS / WKWebView（后续）

- **没有二级窗口**：只能单视图，Tauri 的多窗口方案在这里不可用。
- **安全区**：刘海与底部条需要 `env(safe-area-inset-*)`，否则输入框会被遮住。
- **键盘**：软键盘顶起布局的方式与桌面完全不同，`100vh` 会失真，需要 `100dvh` 或等价处理。
- **输入事件**：`keydown` 的 Enter 语义在软键盘上不可靠，移动端应以按钮提交为主。
- **渲染细节**：`color-mix()` 从 iOS 16.4 才有，老设备会掉色；滚动惯性（`-webkit-overflow-scrolling`）。
- **后台与唤醒**：App 切后台后 webview 可能被挂起，长连接状态需要由节点侧维护，界面重进时重新拉。

## 平台矩阵

三端用同一份代码构建，但「CI 里真的编译过」和「打算支持」是两件事，这张表说的是前者。

| 目标 | 谁在验证 | 验证到哪一步 | 还缺什么 |
| --- | --- | --- | --- |
| Linux x86_64 | `ci.yml`（根工作区 fmt / clippy / test / deny / 文件大小）与 `client.yml` 的 `app` job | 全量编译与测试；`pnpm tauri build --bundles deb` 产出 `.deb`，体积写进 job summary | 无 |
| Windows x86_64（msvc） | `platforms.yml`（每周一次 + 手动触发，不在 PR 上）与 `release.yml`（标签） | 同上，外加 `release.yml` 在 `windows-latest` 上真的打出 NSIS `.exe` | 未签名（用户会看到一次 SmartScreen）；窗口在 CI 里没有起过 |
| macOS（arm64） | 同上 | 同上，链 WKWebView，并打出 `.dmg` 与 `.app.zip` | 未签名、未公证：没有 Apple Developer 证书，用户要用右键 → 打开 |
| iOS | 无 | 从未编译 | 见下方「移动端为什么不在 CI 里」 |
| Android | 无 | 从未编译 | 同上 |

Windows 与 macOS 为什么不在 PR 上跑：每个平台一次 5–15 分钟（Windows 实测约 12 分钟、macOS 约 5 分钟），
每个 PR 都付这份等待没有意义。它们放在 `platforms.yml` 里，每周一次、也可以手动触发
（`gh workflow run platforms`），所以一台平台上的位腐最晚要等到下一次周跑才知道。这证明的是**能编译、能链接、
测试能过**，不是窗口起得来：runner 上没有显示器，也没有人点按钮。运行时该看的东西仍在上面的 webview
差异清单里，那一栏没有因为这两个 job 变绿而缩短。

`chain/` 是独立工作区（见 `chain/VERSIONS.md`），CI 不编译它之外任何平台的东西：链只在 Linux 上编译过。

### 移动端为什么不在 CI 里

iOS 与 Android 的 Tauri 目标不是「加一个 rustup target」就能验证的，缺的是三样东西，而且都不在仓库里：

1. **工程本身**。移动端要 `pnpm tauri ios init` / `android init` 在 `src-tauri/gen/` 下生成 Xcode 工程或 Gradle 工程；仓库里没有这个目录，没有工程就无从 `tauri build --target …`。生成出来的工程要不要提交、移动端与桌面端是不是同一个 `tauri.conf.json`，是待定问题，不是这次能顺手决定的事。
2. **签名凭据**。iOS 要 Apple 开发者账号、描述文件与真机调试；Android 要 JDK 17、SDK、NDK 与 keystore。这些都不该进仓库，所以移动端的绿灯只能在有凭据的机器上亮。
3. **布局与 webview 代码**。iOS 是 WKWebView、Android 是系统 WebView，安全区、软键盘、单视图这些差异要改代码（见上面 WKWebView 那一节），改之前编译过也不等于能用。

能在 CI 里做的最便宜一步，是移动端工程生成之后只编 Rust 侧（`cargo build --target aarch64-apple-ios` / `aarch64-linux-android`），它诚实地只证明 Rust 代码可移植。这一步要等第 1 条落地，本 PR 不做。

## 已知欠账

- 只有 Linux 打包。Windows / macOS 的编译与测试进了 CI，打包仍是欠账（见上表最后一列与下节）。
- `cargo deny` 由 `app` job 单独扫外壳 workspace（`--manifest-path app/src-tauri/Cargo.toml`），
  用同一份 `deny.toml`。MPL-2.0 的 5 个 crate 来自 Tauri 的 HTML/CSS 解析栈，按 crate 逐条放行，
  没有整体放开这一许可证。
- 图标是按几何图形生成的占位图，没有做正式品牌设计。

## 打包所需工具链

| 目标 | 打包还缺什么 |
| --- | --- |
| Linux | 无：`release.yml` 在 `ubuntu-latest` 上产出 `.deb` 与 AppImage。 |
| Windows | `release.yml` 在 `windows-latest` 上产出 NSIS `.exe`（WebView2 缺失时由安装包引导下载）。`.msi` 打不出来：WiX 要求预发布标识是纯数字，`0.1.0-alpha.1` 不是；把版本改成数字只是为了打包，会与标签不符。**未签名**：用户会看到一次 SmartScreen。 |
| macOS | `release.yml` 在 `macos-latest` 上产出 `.dmg` 与 `.app.zip`。**未签名、未公证**：没有 Apple Developer 证书，用户要用右键 → 打开。 |
| iOS | 见上文「移动端为什么不在 CI 里」：工程、签名凭据、布局三样都缺。 |
| Android | 同上。 |
