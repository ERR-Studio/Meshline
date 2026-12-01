# meshline-node

所有角色运行的唯一二进制：角色配置、身份落盘与服务装配。规格「统一二进制与角色配置」与
「8. 组件关系」的落点。配置格式见 `docs/decisions/0013-role-config.md`。

```
meshline --config <file>             # 启动；角色全部来自配置文件
meshline check-config --config <file>  # 离线校验
meshline init-keystore --config <file> # 首次生成身份（0600）
```

没有 `--role`：角色是配置，不是命令行开关（`C-ROLE-1`）。

## 装配顺序

身份 → 联系人 → 存储服务 → 账本接缝 → 消息服务 → 传输通道 → 发现。任何一步不可用即启动失败：
节点不在「少了一半服务但看起来正常」的状态下运行。

传输通道只起一次：节点拿着 `Arc<InternetChannel>` 收发消息，把**同一个句柄**交给发现层
（`Discovery::attach`），所以一个进程里只有一条 swarm、一个 libp2p 身份、一张路由表。

## 已知欠账（接手的人先看这里）

- **网络创世材料现在是测试网的**：`assets/testnet-genesis.toml` 里的七把创世密钥由 crate 内写明的
  测试种子确定性派生，公开、可复算、可伪造，只能用于测试网。生产创世密钥是七把分持的托管决策，还
  没拍板；换成生产材料时只换这份构件（或用 `[network].genesis` 指向它），装配代码不改。
- **本 crate 直接依赖 `libp2p`**，只为 `Multiaddr`（`InternetConfig` 的监听地址）与 ed25519 传输身份。
  这是 `meshline-internet` 公开面的泄漏：本意是它提供地址 newtype，并由
  `start_with_seed(&[u8; 32], …)` 自己从种子造传输身份，节点就不必认识任何 libp2p 类型。
- **跨节点清单取回不存在**：附件只在共享存储面的一侧可重建。端到端测试因此共用同一个
  `StorageService`，并在测试名与注释里写明这一点。
- **存储候选节点来自联系人**：没有联系人时存储面只有一个候选节点，写入会被明确拒绝（`C-STO-3`）。
- **发现层已接线，但还没有对端来源**：入网（`join`）走的是签名 bootstrap 链 + DHT，`joined == false`
  不是启动失败（`C-DISC-3`）。测试网构件里只有一个不可达的条目，所以测试运行的节点入不了网；等
  discovery 侧给出「带容量的 peer」之后，存储候选节点才有第二个来源。
- **没有 OS 密钥库绑定**：`keystore = "os"` 启动即失败并说明原因；非 Unix 平台的 0600 语义待补。
