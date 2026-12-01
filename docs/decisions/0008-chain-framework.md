# ADR 0008 · 自建链框架：选 Substrate（§9#7）

- **状态**：提议
- **日期**：2026-12-01
- **关联**：规格 §5 激励层；`C-INC-6`、`C-INC-7`、`C-ROLE-1`、`C-ROLE-2`、`C-MAP-2`、`C-EXT-2`；
  ADR-0002（计价）、ADR-0003（预挖与金库）、ADR-0007（核验）

## 背景

规格把框架限定为 Substrate 或 Cosmos SDK 二选一，不得改成中心数据库记账（`C-INC-6`）；软删除
标记等留痕写在链上；激励模块只上报事件、不内置账本（`C-INC-5`）。同时规格要求所有节点跑同一
份编译产物、只允许一个可执行入口（`C-ROLE-1`、`C-ROLE-2`）。

选择必须同时满足三件事：

1. 一条有创世预挖、并需要在数月到数年内**分阶段释放金库**的账本（ADR-0003）；
2. 一个**自定义贡献证明**模块（PDP 校验、收据聚合、质押罚没、费率参数，见 ADR-0007），其校验
   逻辑是密码学而非通用智能合约；
3. 与 Rust 侧的节点共享同一批密码学类型（Ed25519、BLAKE3、Merkle 根）。

## 决策

**选 Substrate（Polkadot SDK / FRAME）。**

### 为什么是它

**第一，FRAME 里已经有本规格需要的账本原语，且不需要写合约。** 预挖进金库 =
`pallet-balances` 的 genesis config + `pallet-treasury`；分阶段释放 = treasury spend 提案加
`pallet-scheduler`；质押与罚没 = `pallet-staking` 的表结构直接可借；治理切换 =
`pallet-collective`。ADR-0003 里"3-of-5 多签 → 第 12 月转 7 席理事会"在 Substrate 里是配置加
一层过渡，在 Cosmos 里要自己写 vesting 定制与一个新的预挖发放 module。

**第二，贡献证明的校验必须是 runtime 里的原生代码。** ADR-0007 的 PDP 是"给定 Merkle 路径与
4 KiB 叶子，校验根"——在 Solidity 里很贵，在 CosmWasm 里也不便宜；在 FRAME 里它就是一个
`no_std` Rust 函数，可以直接复用 `meshline-crypto` 与 `meshline-core` 里的类型。整条
「节点产生证明 → 链校验证明」的路径不跨语言、不跨序列化边界。这是本条最强的理由：Cosmos 路线
要把这套逻辑用 Go 重写一遍，并保证两份实现对边界情况的理解逐位一致（Merkle 路径的奇偶填充、
根编码、域分离前缀），这是实际会出错的地方。

**第三，weight 计量与 runtime 升级。** 链的负载形状特殊：每天一次结算，每次结算要有大量 Merkle
校验与转移。Substrate 的 weight/benchmarking 让"一次 epoch 结算最多装多少收据"成为可测量的
常量；runtime 升级走 wasm + 治理 timelock，不需要停机。

### 与"只有一个可执行入口"的关系

这是本条必须正面回答的约束冲突：链的验证者节点天然是一个独立程序，而 `C-ROLE-1` 规定工作区只有
一个可执行入口（`meshline-node`），`C-ROLE-2` 规定不得出现第二个二进制 target。

处理方式：**链的 runtime 与节点放在独立 Cargo workspace（仓库内 `chain/` 目录），并在根
`Cargo.toml` 里 `exclude` 掉。** 因此：

- 在仓库根 `cargo build` 仍然只产出 `meshline-node`，`C-ROLE-2` 字面成立；
- `chain/` 是账本层基础设施，不是 Meshline 的"服务端包"，它不承担 relay、storage 或 client
  任何一种角色，也不分发消息；
- 两者唯一的耦合是 `meshline-crypto` 与 `meshline-core` 被 `chain/` 以 path 依赖引用（单向，
  不影响 `crates/` 的依赖图）。

如果 raiot 认为这仍然触犯了 `C-ROLE-2` 的字面意思，替代方案是把 runtime 留在本仓库、验证者节点
用上游现成的 Substrate 节点模板在仓库外运行（只分发 chain spec）。代价是验证者运维脱离本仓库的
CI 覆盖，我不推荐。

### 部署与轻客户端

- 出块：**创世起 Aura + GRANDPA，验证者为 5 个可信运营者地址（PoA）**。引导期不能要求验证者有
  经济抵押，否则又是一个冷启动门槛。第 12 个月随治理切换同步改为提名 PoS（`pallet-staking`），
  提名者即 ADR-0002 的质押运营者。
- 客户端**不跑全节点**，用嵌入的 smoldot 轻客户端追踪 GRANDPA 最终性；同时允许配置最多 4 个
  RPC 端点（自建或公共）作为加速通道，端点列表从 DHT 获取（ADR-0012）。因此不存在"必须用某个
  RPC 服务器"的中心点（`C-MAP-2`）。断网时客户端只签名交易并排队，恢复后提交。
- 出块间隔目标 ≤ 6 秒（ADR-0009 第 5 节要求消息承诺与发送同拍提交，链的最终性因此压在消息
  发送路径上）。

## 备选方案

**Cosmos SDK**：最强的备选。优势明确——成熟的 `x/auth`/`x/bank`/`x/vesting`、IBC 生态、Go 上手
成本低、CometBFT 单块即最终性。但在这个项目里三条都不占优：(a) 我们不用 IBC 与跨链；(b) 贡献
证明的密码学校验要在 Go 里重写（上文本条最贵的代价）；(c) Cosmos 的定制 module 主要用 protobuf
+ keeper 模式，gas 计费与 ADR-0002 的"按字节计价"模型并不天然对齐，要额外加一层适配。若团队里
Go 的人远多于 Rust、或未来确定需要 IBC，可以推翻——但要在写第一个 pallet 之前推翻。

**以太坊 L2 / 通用 EVM 链**：不在规格允许的两个框架内，且手续费模型与 ADR-0002 冲突。

**中心数据库记账 + 定期哈希上链（"锚定式"账本）**：`C-INC-6` 明确排除。

**纯侧链 + 独立结算服务**：会把结算变成中心服务，违反 §5。

## 后果

- CI 需要两套构建：根 workspace 与 `chain/`。Substrate runtime 的 wasm 编译首次可能 20–40 分钟，
  必须上缓存，否则 PR 反馈不可接受。这是 CI 变更，由 Captain 安排。
- `B1` 的「单文件 <200 行」在 pallet 里很难实现：一个 `lib.rs` 含 storage、events、errors、calls
  很快超过 200 行。**建议把 `chain/**/src/lib.rs` 的硬上限保持 1000 行、豁免 200 行的警告**，
  并写进 `docs/PROJECT-CONSTRAINTS.md` 的 B1 条目；pallet 内部仍按 `impl` 拆文件。这条需要
  Captain 决定是否改约束文档。
- `chain/` 与 `crates/` 共享类型意味着 `meshline-crypto` 必须 `no_std` 友好（至少 ADR-0007 用到
  的哈希与 Merkle 部分）。这是一条从现在起就要遵守的编码约束，否则将来要把类型复制一份进
  runtime——那正是本 ADR 想避免的事。
- 5 个 PoA 验证者是明确的中心化起点。必须在 `docs/ROADMAP.md` 里写死切换条件（时间 + 治理路径），
  否则会长期停在 PoA。同时：验证者不获得任何消息元数据特权，它们只看到结算记录。
- 罚没与质押在 PoA 阶段不生效，意味着 ADR-0007 的惩罚阶梯要到第 12 个月才真正有牙齿。引导期靠
  ADR-0003 的"申请 + 批准"流程约束，这一点必须写清，避免误以为早期就有完整激励安全。
- 需要维护 smoldot 与 runtime 的版本兼容：链升级后旧轻客户端要能跟上，否则用户升级后无法广播
  交易。P6 验收必须包含"runtime 升级后旧客户端仍能同步"。

## 待拍板

本条建议 raiot **拍板接受 Substrate**，理由是第一条与第二条：不是"哪个更流行"，而是本设计的校验
逻辑必须与节点共享同一批 Rust 类型。

同时需要 raiot 对**一个约束解释**表态：链的验证者节点放在仓库内独立的 `chain/` workspace，
`crates/` 工作区仍然只有一个可执行入口。若 raiot 认为这仍违反 `C-ROLE-2` 的字面意思，就必须选
"runtime 留仓库、验证者节点用上游模板在仓库外跑"的替代方案，代价是验证者运维脱离 CI 覆盖。

若 raiot 或实现者更熟悉 Go 并愿意承担重写的代价，Cosmos 也是可以推翻的选项；那个代价会在 P6
集中爆发。
