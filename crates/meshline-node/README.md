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

## 已知欠账（接手的人先看这里）

- **`meshline-crypto::Channel` 不是 `Clone`，`ChannelOutlet` 也不还句柄**，所以一个频道对象在一次
  发布之后就不能再用。多发布需要 crypto 侧给出可取回的句柄（后续 issue 在做），节点现在如实拒绝
  第二次发布，不假装。
- **本 crate 直接依赖 `libp2p`**，只为 `Multiaddr`（`InternetConfig` 的监听地址）与 ed25519 传输身份。
  这是 `meshline-internet` 公开面的泄漏：本意是它提供地址 newtype，并由
  `start_with_seed(&[u8; 32], …)` 自己从种子造传输身份，节点就不必认识任何 libp2p 类型。
- **跨节点清单取回不存在**：附件只在共享存储面的一侧可重建。端到端测试因此共用同一个
  `StorageService`，并在测试名与注释里写明这一点。
- **存储候选节点来自联系人**：没有联系人时存储面只有一个候选节点，写入会被明确拒绝（`C-STO-3`）。
- **发现层接线未完成**：等 `meshline-discovery` 的 `Discovery::start_from_seed` 合入。种子里程碑是
  密钥文件里的**传输种子**——发现层的 `Key::from_seed` 必须复用同一份，绝不能另起第二条 swarm 或
  第二份身份。
- **没有 OS 密钥库绑定**：`keystore = "os"` 启动即失败并说明原因；非 Unix 平台的 0600 语义待补。
