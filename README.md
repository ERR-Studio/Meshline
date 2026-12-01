# Meshline

去中心化 P2P 消息与文件存储平台。消息与文件在离开设备之前就完成端到端加密，元数据同样经过加密
或混淆，中继与存储节点既读不到正文，也画不出通信关系图谱。所有节点运行同一份编译产物，角色由
配置文件切换：普通用户设备默认以客户端运行，自有服务器可启用公网 IP 并承担 relay 与 storage。

## 许可证

本项目以 **GPL-3.0-or-later** 发布，全文见仓库根目录的 [`LICENSE`](LICENSE)。`chain/` 的
runtime 与 pallets 依赖的是 registry 上的 Apache-2.0 crate，我们自己的代码同样适用 GPL-3.0-or-later；
链节点二进制会随发布提供，因此对应源码也必须随附或按 GPL 的方式提供——本仓库就是那份源码。


## 构建与测试

```bash
cargo build --workspace
cargo test --workspace
```

## 本地跑 CI 门禁

CI 的五道门禁都能在本地逐条复现，任何一道失败即视为不可合入：

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/check-file-size.sh
cargo deny check
```

`cargo deny check` 读取仓库根目录的 `deny.toml`，校验许可证与依赖来源。

`scripts/check-file-size.sh` 对超过 1000 行的源文件直接失败，超过 200 行给出警告。
`rustfmt.toml` 中的 `max_width = 100` 只是排版默认值，仓库没有行宽门禁：
中文正文与文档注释不受这一宽度约束。

## 文档

- `docs/PROPOSAL.md` — 规格原文，行为与约束的唯一来源。
- `docs/PROJECT-CONSTRAINTS.md` — 代码契约：文件行数、文档注释、测试与依赖规则。
- `docs/ARCHITECTURE.md` — 组件关系、crate 依赖方向与等待 ADR 的接缝。
- `docs/ROADMAP.md` — P0–P8 阶段计划、交付物与解锁条件。
- `docs/decisions/` — ADR：规格 §9 的待决问题在这里定案，代码之前先合 ADR。
