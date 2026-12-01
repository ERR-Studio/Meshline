# Meshline 架构

本文只固定组件边界与 crate 依赖方向，不新增规格未陈述的功能。规格原文见 `docs/PROPOSAL.md`，
代码契约见 `docs/PROJECT-CONSTRAINTS.md`。规格留白之处在文中标注为待决问题，由 `docs/decisions/`
下的 ADR 先行定案，再进入实现。

## 组件关系

下图对应规格 §8「组件关系」，只固定调用边界。所有节点运行同一份编译产物，角色由配置切换：
普通用户设备默认以客户端角色运行，自有服务器可启用公网 IP 并承担 relay 与 storage 职责。

```mermaid
flowchart TD
    subgraph CLIENT["客户端（移动端 / Linux / Windows，同一套 Tauri 外壳）"]
        UI["端侧加解密、本地联系人、群主授权、Channel 发布、硬币展示"]
        SM["消息状态机：本地待上链 → 已上链待投递 → 已投递"]
    end

    subgraph SVC["同一份编译产物内的微服务"]
        MSG["消息微服务：私聊 / 群组 / Channel 的发送与接收协调"]
        STORE["存储微服务：分片、纠删编码、跨节点分布"]
        INC["激励链：自建链，贡献记账与软删除留痕"]
    end

    TL["传输层：可插拔 Channel 抽象"]
    INET["互联网通道：打洞直连"]
    RELAY["可选中继：circuit relay 回退，同一份二进制"]
    LOCAL["本地链路：蓝牙 / Wi-Fi Direct / LoRa"]
    BOOT["bootstrap 列表 + DHT 节点发现"]

    UI --> MSG
    UI --> STORE
    UI --> INC
    UI --> TL
    SM -.-> MSG
    BOOT -.->|提供 peer 地址| TL
    TL --> INET
    TL --> LOCAL
    INET -->|直连失败后才回退| RELAY
    MSG --> STORE
    MSG --> INC
    STORE --> INC
    RELAY -->|转发贡献| INC
```

读图的三条边界：

- 消息微服务与存储微服务是并列关系，不是上下级。消息层需要持久化或大对象存放时调用存储服务，
  需要计费或写入软删除标记时向激励链上报，自己不做分片存放，也不记账发币。
- 中继只出现在互联网通道的回退路径上。它不持有明文，不充当身份注册中心、群目录或频道目录，
  也不是存储、激励或消息状态的权威来源。
- 群消息与 Channel 消息在端到端加密后分发到群成员设备或订阅者设备，转发路径上的节点只看到密文
  与经过加密或混淆的元数据。

## Rust workspace crate 布局

工作区固定为十个 crate。职责只覆盖规格已陈述的能力，边界以便于独立替换为准。

| crate | 职责 |
| --- | --- |
| `meshline-core` | 共享类型、标识、错误、服务接缝（含内容存放接缝的 trait） |
| `meshline-crypto` | 身份密钥、设备子密钥、会话密钥、元数据封装 |
| `meshline-transport` | 可插拔通道 `Channel` trait，所有传输的接缝 |
| `meshline-internet` | libp2p 互联网通道：先打洞直连，失败再走可选中继 |
| `meshline-local-link` | 蓝牙 / Wi-Fi Direct / LoRa 本地链路 |
| `meshline-discovery` | bootstrap 列表 + DHT 路由 |
| `meshline-message` | 消息微服务：三种会话、三态状态机 |
| `meshline-storage` | 加密 → 分片 → 纠删编码 → 分布式存放 |
| `meshline-incentive` | 链客户端 + 贡献事件 |
| `meshline-node` | 角色配置与服务装配；所有角色运行的唯一二进制 |

Tauri 客户端外壳（`app/`）由 P7 引入，但**不在这个 workspace 里**：它依赖 webkit2gtk 等系统库，
混进来会让本文件的 fmt / clippy / test 门禁在没有系统库的机器上失败。它是一个独立 workspace，
根 `Cargo.toml` 用 `exclude` 明确排除。工作区因此仍是这十个 crate，`meshline-node` 依旧是唯一的
可执行产物，P1–P6 的全部能力都装配进它，靠配置决定启用哪些职责。不得为 relay 或 storage 角色单独
编译另一份二进制。

## 依赖方向

```mermaid
flowchart BT
    core["meshline-core"]
    crypto["meshline-crypto"] --> core
    transport["meshline-transport"] --> core
    discovery["meshline-discovery"] --> core
    discovery --> internet
    incentive["meshline-incentive"] --> core
    internet["meshline-internet"] --> core
    internet --> transport
    local["meshline-local-link"] --> core
    local --> transport
    message["meshline-message"] --> core
    message --> transport
    message --> crypto
    storage["meshline-storage"] --> core
    storage --> incentive
    storage --> transport
    node["meshline-node"]
    node --> transport
    node --> crypto
    node --> internet
    node --> local
    node --> discovery
    node --> message
    node --> storage
    node --> incentive
    node --> core
```

规则可以逐条核对：

- `meshline-core` 是唯一的叶子，不依赖工作区内的任何其他 crate。
- `meshline-crypto`、`meshline-transport`、`meshline-incentive` 只依赖 core。
- `meshline-internet` 与 `meshline-local-link` 依赖 core + transport：互联网打洞与本地链路是
  `Channel` 抽象下的两种实现，不是唯二实现。
- `meshline-discovery` 依赖 core + internet。DHT 行为必须活在同一份 swarm 里：一个节点只有
  **一个** libp2p 身份、一组连接，发现的键空间与打洞直连的端点因此是同一个节点。为此定位成
  「发现挂在互联网通道之上」，而不是让 internet 反向依赖 discovery（那会形成环），也不是各建一条
  swarm（那会让节点出现两套身份）。记录语义、bootstrap 版本链、查询策略仍在 discovery，
  internet 只提供 `kad` 行为与记录存取句柄。
- `meshline-message` 依赖 core + transport + crypto，`meshline-storage` 依赖 core + incentive +
  transport；两者互为平级，彼此之间没有编译期依赖（`C-MSG-1`）。
- `meshline-storage` 需要 transport，是因为跨节点搬运只经 `Channel` trait（`C-LINK-2`）：它不知道
  链路是互联网、蓝牙还是 LoRa，也不 import 任何一种链路实现。
  message 依赖 crypto 是因为它必须**先封装再上路**：正文与信封字段都由 `meshline_crypto` 的
  `Sealer` 封好之后才交给账本与通道，封装不能挪到别的 crate 里做。
- 消息服务与激励链之间没有编译期依赖：上链与墓碑走 `meshline-message` 公开的 `LedgerPort` 接缝，
  由 `meshline-node` 在装配时注入链客户端的实现。少了这条边，替换链客户端不会牵动消息层。
- `meshline-node` 依赖其余全部 crate，且没有任何 crate 依赖 `meshline-node`。

三条不可回退的规则：

- 没有任何 crate 依赖 `meshline-node`。装配只发生在最外层，装配逻辑不得被下层反向引用。
  唯一例外是应用边界本身：`app/` 的桌面外壳依赖 `meshline-node`，因为它就是那个「最外层」——
  它不是库 crate，没有任何东西依赖它，它只把真正的节点装进窗口里。角色词汇、`needs_public_address`
  与 `Capability::COMPILED_IN` 从节点取，不在外壳里重写一遍，否则 C-ROLE-2 说的「两套代码线」
  就会从角色规则这里长出来。
- `meshline-message` 与 `meshline-storage` 之间没有编译期依赖。两者协作走内容存放接缝：
  `meshline_core::service::ContentStore` 定义在 core，由 `meshline-node` 在启动时注入具体实现。
  storage 在 P5 实现它，message 只持有它；换掉 storage 的内部实现不迫使 message 改代码。

## 接缝与待决问题

每一处规格留白的接缝都先有 ADR 再有代码。下表是接缝与它所等待的规格 §9 问题编号。

| 接缝 | 所在 crate | 等待的 ADR |
| --- | --- | --- |
| `Channel` trait | `meshline-transport` | §9#3 NAT 打洞的可靠性 |
| bootstrap 版本链与发现记录 | `meshline-discovery` | §9#11 DHT 算法与 bootstrap 列表维护（已由 ADR-0012 定案） |
| DHT 路由与 bootstrap 维护 | `meshline-discovery` | §9#11 DHT 算法与 bootstrap 列表维护 |
| 纠删编码参数 | `meshline-storage` | §9#4 纠删编码参数如何选取 |
| 密钥与元数据封装 | `meshline-crypto` | §9#5 密码算法与吊销传播、§9#8 元数据保护机制 |
| 群组与 Channel 密钥分发 | `meshline-crypto` | §9#9 群与 Channel 的密钥分发与更新 |
| 链框架与贡献核算 | `meshline-incentive` | §9#7 自建链框架选用、§9#1 硬币经济如何设计 |

接缝的签名在 ADR 定案前只允许长出形状，不允许长出策略。例如 `Channel` trait 可以先有
`send`/`recv` 与错误类型，但打洞重试次数与中继回退触发条件必须等 §9#3 的 ADR。
