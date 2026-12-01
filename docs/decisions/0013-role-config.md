# ADR 0013 · 角色配置文件的格式与配置项（§9#12）

- **状态**：提议
- **日期**：2026-12-01
- **关联**：规格「统一二进制与角色配置」；`C-ROLE-1`、`C-ROLE-2`、`C-ROLE-3`、`C-ROLE-4`、`C-ROLE-6`、
  `C-DISC-3`、`C-INC-7`、`B5`、`B8`；
  ADR-0002（费率）、ADR-0004（打洞）、ADR-0005（纠删）、ADR-0008（链）、ADR-0012（发现）；
  落点 `meshline-node`（`roles.rs` 的 `Role` 与 `Capability`）

## 背景

规格已确定：所有节点使用同一份编译产物，角色由配置切换（`C-ROLE-1`）；不得维护两套代码线或发行包，
也不得用编译特性把能力裁掉（`C-ROLE-2`）；普通设备默认客户端角色，自有服务器可启用公网 IP 并承担
relay 与 storage（`C-ROLE-3`）；同一软件具备全部能力（`C-ROLE-4`）；配置格式与清单留白
（`C-ROLE-6`），不得写进代码常数（`C-INC-7`、`B8`）。

`meshline-node` 已经有一个内存形状的 `RoleConfig`，含 `Role::{Client, Relay, Storage, Bootstrap}`
与一个与角色无关的 `Capability::COMPILED_IN` 常量。本条要给的是**落盘格式**，不是新的角色模型。

判据有三条：人能读能改、程序能严格校验、且**任何写错的配置都不会悄悄降级成一个功能残缺的节点**。

## 决策

### 1. 格式：TOML

单文件 TOML（`serde` + `toml` crate），带 `schema_version`。理由：能写注释（配置文件是给人读的）、
比 JSON 少一半括号、比 YAML 的隐式类型规则少得多坑（YAML 的 `on`/`no`/`1.10` 是运维事故的常见
来源）。

文件位置（优先级从低到高），移动端只有应用沙盒内的一份：

| 平台 | 系统级 | 用户级 |
| --- | --- | --- |
| Linux | `/etc/meshline/config.toml` | `~/.config/meshline/config.toml` |
| Windows | `%PROGRAMDATA%\Meshline\config.toml` | `%APPDATA%\Meshline\config.toml` |
| macOS | `/Library/Application Support/Meshline/config.toml` | 同路径，用户目录下 |
| Android / iOS | 应用沙盒内的 `config.toml` | 无 |

**角色只能来自配置文件**：不提供 `--role` 命令行开关，只提供 `--config <path>`。这是 `C-ROLE-1`
在接口层的落实。

### 2. 完整配置项

```toml
schema_version = 1
profile_name   = "home-server"          # 人类可读标签，仅用于日志与 UI
[node]
# 角色是一组开关，与 Role 枚举一一对应；默认只含 "client"（C-ROLE-3）
roles             = ["client", "relay", "storage"]
data_dir          = "/var/lib/meshline"
identity_key_path = "/var/lib/meshline/identity.key"   # 路径，不是密钥本身（B5）
keystore          = "os"                 # os | file；file 时须 0600 权限
log_level         = "info"               # error | warn | info | debug
[network]
public_addresses   = ["/ip4/203.0.113.7/tcp/4001", "/ip4/203.0.113.7/udp/4001/quic-v1"]
announce_external  = true                 # 是否向 DHT 声明上述地址
observed_addr_ttl  = "6h"
genesis            = "/etc/meshline/network-genesis.toml"  # 省略＝随二进制发布的测试网构件
[network.nat]                             # ADR-0004
enabled            = true
# 没有 "relay_only" 选项：C-NET-1 把顺序固定为"先直连，失败后才中继"，
# 一个允许跳过直连的枚举值等于在配置层给这条约束开口子。
direct_timeout_ms  = 8000                 # 直连超时（回退触发条件 A）
max_punch_attempts = 6                    # 30 分钟窗口内的尝试上限
probe_interval     = "10m"                # 已在中继上时的后台直连探测
[bootstrap]                               # ADR-0012
mode      = "auto"                        # auto | custom | off
custom    = []                            # mode = custom 时的 peer 列表
serve     = false                         # 是否对外提供引导（roles 含 "bootstrap" 时为 true）
[relay]                                   # 独立开关，与 [storage] 无关（C-INC-1）
enabled            = true
max_circuits       = 64
per_peer_circuits  = 2
max_bandwidth_mbit = 50
price_class        = "standard"           # standard | low | premium
bond_coin          = 640                  # 64 电路 × 10 Coin（ADR-0002）
[storage]
enabled            = true
capacity_gib       = 2048
max_shard_size_mib = 16
bond_coin          = 2048                 # 2048 GiB × 1 Coin
price_class        = "standard"
repair_participate = true                 # 是否参与他人文件的修复（ADR-0005）
[storage.erasure]                         # ADR-0005
profile          = "auto"                 # auto | standard | hardened
data_blocks      = 10                     # profile = auto 时忽略
parity_blocks    = 4
shard_size_min   = "64KiB"
shard_size_max   = "16MiB"
anti_affinity    = ["node", "operator", "subnet", "asn"]
[transport]
enabled = ["internet", "bluetooth", "wifidirect"]
[transport.internet]
tcp  = { enabled = true, port = 4001 }
quic = { enabled = true, port = 4001, keepalive = "30s" }
prefer_quic_on_mobile = true
[transport.bluetooth]
enabled    = true
service_id = "6d657368-6c69-6e65-2d6c-696e6b0000"
mtu        = 512                          # 分片上限；hybrid 握手要拆包（ADR-0006）
[transport.wifidirect]
enabled     = true
group_owner = "auto"                      # auto | always | never
ssid_prefix = "meshline-"
[transport.lora]
enabled   = false
device    = "/dev/ttyUSB0"
freq_mhz  = 868.0
bandwidth = "125kHz"
spread    = 9                             # SF7–SF12
mesh_id   = 0
[chain]                                   # ADR-0008
rpc_endpoints = []                        # 留空 = 仅用嵌入式轻客户端
light_client  = true
network_id    = "meshline-mainnet"
submit_via    = "relay"                   # relay | direct（ADR-0009 第 5 节）
param_cache   = "6h"
[metadata]                                # ADR-0009
mailbox_decoys   = 7
size_classes_kib = [1, 4, 16, 64, 256, 1024, 4096]
timestamp_bucket = "1h"
hop_count        = 2                      # 1 | 2 | 3
cover_traffic    = "auto"                 # auto | always | never
[limits]
max_peers           = 400
max_queued_messages = 5000
max_rx_mib_per_hour = 2048
max_channel_subs    = 50000
[admin]
rpc_bind     = "127.0.0.1:0"              # 0 = 关闭；默认只绑本地
metrics_bind = ""                         # 空 = 关闭
```

### 3. 校验规则

- `schema_version` 不认识即拒绝启动。未知键默认**报错**并指出行号；放宽只允许在
  `[experimental] strict_unknown = false` 下生效，且启动日志中标注。
- `roles` 必须非空且只能取 `Role` 的四个值；`roles` 含 `relay`/`storage`/`bootstrap` 时必须能声明
  至少一个公网地址（与 `Role::needs_public_address` 一致），否则拒绝启动——一个既不可达又叫 relay
  的节点只会污染 DHT。
- 能力一致性：配置**不能**新增或移除 §5 之外的能力；`Capability::COMPILED_IN` 是常量，配置只管
  启用（`C-ROLE-4`）。配置里出现任何"关闭消息能力"之类的键都是非法的。
- 质押一致性：`relay.bond_coin ≥ max_circuits × 10`，`storage.bond_coin ≥ capacity_gib × 1`。
  低于门槛时**不静默缩容**，而是拒绝启动并说明差额。
- `profile = "standard"` 时 `data_blocks`/`parity_blocks` 必须等于档位表的值（10/4），`hardened`
  必须是 10/6；`auto` 时忽略这两项（`C-STO-5`）。
- 密钥永不出现在配置文件里，只能是路径；`keystore = "file"` 时检查 0600 权限，否则拒绝（`B5`）。
- `meshline check-config --config <path>` 做离线校验；`meshline config-schema` 输出上文带注释的
  完整示例。

### 4. 客户端与服务器是同一份文件格式

默认客户端配置就是上文删掉 `[relay]`/`[storage]` 段、`roles = ["client"]`、`public_addresses`
留空的结果。移动端首次启动生成一份最小配置（`profile_name = "mobile"`，
`[transport] enabled = ["internet", "bluetooth"]`）。**没有第二套 schema**，这是 `C-ROLE-2` 在
配置层的落实。

## 备选方案

**YAML**：缩进敏感、隐式类型转换多（`on` 被读成布尔、`1.10` 被读成浮点），报错质量差。

**JSON**：不能写注释；一份 60 行的配置在 JSON 里会变成 90 行且无法解释。

**命令行开关切换角色（`--role relay`）**：直接违反 `C-ROLE-1`，也会让运维在两处定义同一件事。

**环境变量为主的配置**：能藏密钥但不可审计，"这个节点承担什么角色"变得不可见。

**内置 SQLite 之类的配置库**：需要工具才能改，`git diff` 不可读。

**把角色做成编译特性**：`C-ROLE-2` 直接排除。

**把密钥直接写进配置**：违反 `B5`，且会让配置备份变成密钥备份。

## 后果

- `meshline-node` 需要手写 `deny_unknown_fields` 的 serde 结构（约 400 行），按职责拆成
  `config/schema.rs` 与 `config/validate.rs`，满足 `B1`。属性测试：任意合法配置序列化再反序列化
  等值。
- 每个新增能力都要同时改 schema、校验、示例与 `check-config` 测试，否则会出现"代码支持但配置
  写不进去"。这条要写进 `docs/PROJECT-CONSTRAINTS.md`。
- `schema_version` 升级需要迁移函数：旧版本读入 → 转换 → 新结构。必须保留至少一条旧版本迁移路径，
  否则用户升级后节点起不来。
- 移动端只有一份配置，"多账号"场景要另外设计（本期不做，属 `C-SCOPE-1` 的未讨论范围）。
- `bond_coin` 写进配置是隐患：质押额是链上参数（ADR-0002），配置里的值只是"期望值"，实际以链上
  为准。校验器必须在链参数变化后重新核对，避免启动时通过、运行时被限流。
- `toml` 与 `serde` 是新增依赖，按 `B10` 须经 `cargo deny` 并附加入理由。

## 补记（2026-12-01）：网络创世材料

`[network].genesis` 指向一份**网络级**构件：一份已签名的创世版本，加七把创世公钥，节点用它
校验同一条 bootstrap 版本链（ADR-0012）。它是**网络事实**，不是每台节点的选择——把这份材料交给
每个运营者往自己的配置里抄，抄错一个字就会让那台节点悄悄信任另一个网络，所以默认值随二进制一起
发布，这个键只在接入别的网络（测试网、私有部署）时才出现。

仓库里现在发布的那份是**测试网**材料：七把密钥由节点 crate 里写明的测试种子确定性派生，公开、
可复算，任何拿到仓库的人都能重算并伪造整个测试网。生产创世密钥是七把分持的托管决策，还没拍板，
所以构件与加载器都写明它只能用于测试网，不假装存在「那七把」。

## 待拍板

本条**不需要 raiot 的个人判断**：格式与键名是工程约定，随 `schema_version` 演进。

唯一建议确认的是**两个默认值在移动端的观感**：`hop_count = 2` 与 `cover_traffic = "auto"`
（ADR-0009 第 4、6 节）直接决定耗电与流量。若希望默认更省电，把 `cover_traffic` 默认改成 `never`
即可，隐私强度随之下降，机制不变。
