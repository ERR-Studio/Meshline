# meshline-node

所有角色运行的唯一二进制：角色配置、身份落盘与服务装配。规格「统一二进制与角色配置」与
「8. 组件关系」的落点。配置格式见 `docs/decisions/0013-role-config.md`。

```
meshline --config <file>             # 启动；角色全部来自配置文件
meshline --config <file> --passphrase-fd 3   # 无人值守：口令从 fd 3 读，不进 argv 也不进环境
meshline check-config --config <file>  # 离线校验
meshline init-keystore --config <file> # 首次生成身份（0600）
meshline genesis --public <file> --secret <file> --entry <node-id>@<multiaddr>  # 创世仪式（≥3 条 --entry）
```

没有 `--role`：角色是配置，不是命令行开关（`C-ROLE-1`）。

## 装配顺序

身份 → 联系人 → 存储服务 → 账本接缝 → 消息服务 → 传输通道 → 发现。任何一步不可用即启动失败：
节点不在「少了一半服务但看起来正常」的状态下运行。

传输通道只起一次：节点拿着 `Arc<InternetChannel>` 收发消息，把**同一个句柄**交给发现层
（`Discovery::attach`），所以一个进程里只有一条 swarm、一个 libp2p 身份、一张路由表。

## 本端状态落盘

三种会话的历史都在 `node.data_dir` 下的 `history/`：一个会话一份只追加日志，重启之后照常分页读回。

- **群组可以从记录重放**：群状态写在 `groups/<id>.group`（群主、建群锚点、版本、群主签过的全部记录），
  启动时重放，并把一条更高纪元的发送链重新分发给成员。群名与它名下的历史因此活过重启。
- **Channel 的钥匙不落盘**：`meshline-crypto` 没有给 `Channel`/`ChannelKey` 任何序列化入口，所以频道
  订阅只在进程存活期间有效——重启之后订阅者要重新订阅（即重新走一次 `Subscribe` 与所有者的分发信封）。
  频道历史文件还在盘上，但没有钥匙就打不开它。
- 历史日志、群记录、频道记录、联系人簿与身份密钥文件**全部密文**（`crates/meshline-node/src/vault`）。
  设备密钥来自 OS 密钥库（Linux Secret Service / macOS Keychain / Windows Credential Manager），没有
  密钥库时由用户口令经 Argon2id 派生；两条都没有就拒绝启动，不会明文落盘、也不会用一份写死的钥匙。
  旧版本的明文状态在升级后第一次启动时逐份封盘（临时名 → fsync → rename），失败即停且原文件保持可读。
  威胁模型（防什么、不防什么、什么故意保持明文）、盘上格式与迁移行为写在
  `docs/at-rest-encryption.md`。

## 已知欠账（接手的人先看这里）

- **随二进制发布的创世材料仍是测试网的**：`assets/testnet-genesis.toml` 里的七把创世密钥由 crate
  内写明的测试种子确定性派生，公开、可复算、可伪造，只能用于测试网。生产材料由 `meshline genesis`
  生成：它写一份公开构件（节点靠它启动）与一份 `0600` 的私钥文件（节点运行期从不读它）。七把钥匙
  现由 raiot 单份保管、`4-of-7` 门槛不变（ADR-0012 §5），步骤见 `docs/genesis-ceremony.md`。换成
  生产材料时只换这份构件（或用 `[network].genesis` 指向它），装配代码不改。
- **发现层的时钟单位**：`meshline-discovery` 的时间戳是 Unix 秒（条目 `added_at`、名册 `seen_at`），
  节点在 `node/discovery.rs` 里把 `now_ms()` 换算成秒再交进去。改这一处之前先确认单位，否则每条
  条目都会被判成过期，启动时拿到的是一份空列表。
- **本 crate 直接依赖 `libp2p`**，只为 `Multiaddr`（`InternetConfig` 的监听地址）与 ed25519 传输身份。
  这是 `meshline-internet` 公开面的泄漏：本意是它提供地址 newtype，并由
  `start_with_seed(&[u8; 32], …)` 自己从种子造传输身份，节点就不必认识任何 libp2p 类型。
- **跨节点清单取回不存在**：附件只在共享存储面的一侧可重建。端到端测试因此共用同一个
  `StorageService`，并在测试名与注释里写明这一点。
- **存储候选节点来自联系人**：没有联系人时存储面只有一个候选节点，写入会被明确拒绝（`C-STO-3`）。
- **发现层已接线，但还没有对端来源**：入网（`join`）走的是签名 bootstrap 链 + DHT，`joined == false`
  不是启动失败（`C-DISC-3`）。测试网构件里只有一个不可达的条目，所以测试运行的节点入不了网；等
  discovery 侧给出「带容量的 peer」之后，存储候选节点才有第二个来源。
- **非 Unix 平台的 0600 语义待补**：Windows 上封盘文件用默认 ACL，没有显式的「只有本人可读」。
- **无人值守的凭据放在哪**：`--passphrase-fd <n>` 只保证口令不进 argv 与环境变量。凭据文件本身的
  权限、它所在的卷被谁读得到，这一层不管；见 `docs/at-rest-encryption.md` 与 ADR-0015 §1.5。
- **三个平台的密钥库成功路径没有在真机上跑过**：Linux Secret Service、macOS Keychain、Windows
  Credential Manager 的「存进去、取回来、删掉」都只在本机编过、调用过；测试覆盖的是**另一条分支**
  ——密钥库不可用（没有会话总线）时退回口令。真正的验证需要一台有登录会话的机器：在
  `#[cfg(test)]` 里存一条一次性的 throwaway 条目、读回来、删掉，用环境变量开关（例如
  `MESHLINE_KEYRING_IT=1`）守卫，没有会话总线时跳过——这种用例必须跑在 macOS / Windows 的 CI runner
  上，不能跑在容器里。本轮不建这个测试，只记录它需要什么。
