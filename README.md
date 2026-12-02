<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Meshline

*A decentralized peer-to-peer messaging and file-storage platform: messages and files are
end-to-end encrypted before they leave the device, metadata is encrypted or obscured, and relays
and storage nodes see neither plaintext nor a social graph. One binary for every role, selected
by configuration file.*

去中心化 P2P 消息与文件存储平台。消息与文件在离开设备之前就完成端到端加密，元数据同样经过加密
或混淆，中继与存储节点既读不到正文，也画不出通信关系图谱。所有节点运行同一份编译产物，角色由
配置文件切换：普通用户设备默认以客户端运行，自有服务器可启用公网 IP 并承担 relay 与 storage。

## 状态：原型 / 测试网

**这不是一个可以拿来保护真实通信的版本。** 现在能跑起来的东西是真的（真加密、真 libp2p 连接、
真状态机），但有几条事实必须先读：

- **创世密钥是公开的。** 随二进制发布的 `crates/meshline-node/assets/testnet-genesis.toml` 里七把
  创世公钥，全部由 `crates/meshline-node/src/node/genesis.rs` 里写明的测试种子（ASCII `A`–`G`）确定性
  派生。任何人拿到这份仓库都能重算它们、用它伪造整个测试网。这**是刻意的**：它让网络在没有托管决策
  之前也能起来。生产密钥的分持与托管是 ADR-0012 记下的、还没拍板的问题。
- **没有经过外部安全审计。** 密码学套件（Ed25519、混合 X25519/ML-KEM-768、XChaCha20-Poly1305、
  BLAKE3）与协议都是自研组合，审计是 P8 的门。
- **本端状态由一句口令封盘**（ADR-0015）：设备密钥优先放 OS 密钥库，没有密钥库就由 Argon2id 从口令派生。防的是盘被拷走，不防正在运行的机器。
- **跨节点的存储清单取回尚未实现**，附件端到端测试因此共用同一个存储面。

测试网的用途是：验证协议行为、跑兼容性、给协议设计找反例。不要用它承载任何你在意的数据。

## 下载与试用

Releases 里有三个平台的安装包：Linux 的 `.deb` 与 AppImage、Windows 的 NSIS `.exe`、macOS 的
`.dmg`（Apple 芯片；同一个 `.app` 也单独打包了一份）。Windows 这一版没有 `.msi`：WiX 要求预发布
标识是纯数字，`0.1.0-alpha.1` 不是。每个 Release 还附同一版本的 `meshline-node`、`LICENSE` 与
`SHA256SUMS.txt`。

**包未签名**（没有 Apple 与 Windows 的签名证书）：macOS 第一次打开要右键 → 打开，Windows 会有一次
SmartScreen 提示。装好之后第一次启动会自己写下配置与身份、问你一句口令；试用步骤（一台机器上跑两个
客户端互发一条消息）见 [`docs/release-notes/v0.1.0-alpha.1.md`](docs/release-notes/v0.1.0-alpha.1.md)。

## 许可证

以 **GPL-3.0-or-later** 发布，全文见仓库根目录的 [`LICENSE`](LICENSE)。每个源文件头部有一行
SPDX 标识；每个 `Cargo.toml` 与 `package.json` 都声明同一许可证。`chain/` 的 runtime 与 pallets 依赖
registry 上的 Apache-2.0 crate，我们自己的代码仍是 GPL-3.0-or-later；链节点二进制随发布提供，
因此对应源码也必须随附或按 GPL 的方式提供——本仓库就是那份源码。

## 构建

Rust 1.99（`rust-toolchain.toml` 会固定下来）、Node 24 与 pnpm（只有 UI 需要）。

```bash
cargo build --workspace                     # 根工作区：全部 crate，产出单个 meshline 二进制
(cd chain && cargo build)                   # 激励链（独立的 workspace，不参与根工作区）
(cd ui && pnpm install && pnpm build)       # Vue 前端；Tauri 外壳在 app/，见 app/README.md
```

## 跑一个双节点测试

最小的「两个节点真的互相说话」的验收在 `app/src-tauri/tests/two_nodes.rs`：两份临时配置、两把真的
身份密钥、两条真的 libp2p swarm 在 `127.0.0.1` 上以 TCP + Noise 互连，A 加 B 的联系人卡片、发一条
消息，B 的客户端把消息显示出来，两边都看到「已投递」。

```bash
cd app/src-tauri && cargo test --test two_nodes -- --nocapture
```

不需要网络、不需要配置文件、不占固定端口：每个节点用临时目录与随机端口。同一类测试在
`crates/meshline-node/tests/` 下按能力分文件（`direct.rs`、`groups.rs`、`shards.rs`、`attachment.rs`、
`channel.rs`、`relay_disabled.rs`……），`cargo test --workspace` 会把它们全跑一遍。

想手工起两个真进程（而不是测试里的两个节点），见 `crates/meshline-node/README.md`：`meshline
init-keystore` 生成身份，`meshline check-config` 离线校验，`meshline --config <file>` 启动。测试网
的 bootstrap 条目是 `.invalid` 域名，所以两个手工节点要直接把对方的地址写进各自的 bootstrap 配置。

## 本地跑 CI 门禁

五道门禁都能在本地逐条复现，任何一道失败即视为不可合入：

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/check-file-size.sh
cargo deny check
```

`cargo deny check` 读取仓库根目录的 `deny.toml`，校验许可证与依赖来源。`scripts/check-file-size.sh`
对超过 1000 行的源文件直接失败，超过 200 行给出警告。`rustfmt.toml` 中的 `max_width = 100` 只是排版
默认值，仓库没有行宽门禁：中文正文与文档注释不受这一宽度约束。

## 文档

- `docs/PROPOSAL.md` — 规格原文，行为与约束的唯一来源。
- `docs/PROJECT-CONSTRAINTS.md` — 代码契约：文件行数、文档注释、测试与依赖规则。
- `docs/ARCHITECTURE.md` — 组件关系、crate 依赖方向与等待 ADR 的接缝。
- `docs/ROADMAP.md` — P0–P8 阶段计划、交付物与解锁条件。
- `docs/decisions/` — ADR：规格 §9 的待决问题在这里定案，代码之前先合 ADR。
- `docs/genesis-ceremony.md` — 从零跑一次创世仪式（会生成网络的根信任，只在发布生产网络时做）。
- `docs/go-public.md` — 仓库转为公开时的操作清单与安全设置。

## 参与

这是早期项目，接口会变。提 issue 与 PR 前请先读 `docs/PROJECT-CONSTRAINTS.md`：文件长度、文档注释、
测试与依赖的门槛是硬的，CI 会挡。安全问题请勿公开提 issue，见 `SECURITY.md`。
