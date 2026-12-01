# meshline-discovery

节点发现的实现：签名 bootstrap 版本链 + libp2p Kademlia（ADR-0012），对应规格「节点发现」与
`C-DISC-1`…`C-DISC-5`、`C-SEC-8`。

## 两条路径，谁都可以缺席

| 阶段 | 做什么 | 缺它会怎样 |
| --- | --- | --- |
| bootstrap | 读签名列表的活条目，**直接拨**这些地址 | 用本地名册里记住的对端代替 |
| 种子 | 拨上一次会话留下的对端 | 用不了就走 DHT 阶段 |
| DHT | 登记地址、发一次 Kademlia bootstrap 查询，之后由 kad 维护路由表 | 节点启动但暂时孤立 |

没有一段代码把「bootstrap 列表可达」写成入网前提。列表全挂、名册里还有一个认识的节点时，节点
照样入网（`tests/discovery.rs::every_list_entry_dead_still_joins_from_a_known_peer`）。

拨地址与写路由表是两件事，顺序有意：拨不通的地址只是一次失败的拨号，不会以「已知对端」的身份
躺在路由表里污染后续的查询与 bootstrap。

## bootstrap 版本链的接受规则

一份新版本要被接受，必须同时满足：

1. **版本前进**——版本号高于本端已知的最高版本；同版本只在签名者更多时替换。
2. **不跳过已知历史**——`prev_hash` 必须指向本端已知的某一版。指向未知版本的更高版本一律拒收
   （防分叉，也防「跨过 anchor 直接换表」）。
3. **对称差预算**——与 `anchor` 的条目对称差 ≤ `1/3`。基准钉在 `anchor` 上而不是上一版，所以
   「每次只换三分之一」的小步会累积：六次之后早已越界。
4. **签名门槛**——`4-of-7` 创世密钥环，或当前列表里 `≥3` 个不同运营者。

唯一例外是**升级门槛**：一份越预算的版本若带齐 `6-of-7` 创世签名与 `3` 个运营者签名，它被接受
——而这恰好也是 `anchor` 前移的门槛。换掉整张列表因此永远需要绝大多数人同意。

**这条链现在还动不了，原因是组织的，不是代码的。** `GenesisKeyring` 由装配层注入七把公钥，本 crate
没有硬编码任何一把——那把钥匙由谁保管是 ADR-0012 明确留下的待拍板项。在它定案之前，一个节点能
拿到的只有创世版本，`Chain::offer` 永远不会接受第二版。这是如实的状态，不是缺陷：写死七把测试钥匙
会让「谁能更新列表」这个本该由人决定的问题被代码悄悄决定掉。

## 查询隐私：残余风险（照实写）

`channel` 与 `inbox` 的键是 `H(类型 ‖ channel_id ‖ day)`，不是伪名——`channel_id` 是稳定标识，
公开频道还会被到处分享，所以任何知道它的人都能算出这个键。哈希一个已知标识不隐藏关联。因此：

- **天桶**：键里带天序号，同一频道的查询跨天不可关联；
- **一跳代理（默认，不是可选项）**：查询交给一个已建立连接的对端，由它去问 DHT。最终解析记录的
  节点看到的是代理者的地址，而不是请求者的。

**做不到的事**：这两条措施把「某个 IP 关注某个频道」的推断，压成「在持续观测、且已经知道目标
频道的前提下，可以确认某 IP 在某天查过这个频道」。具体地——

- 代理者本人知道**是谁**找过它（这条查询来自它的对端），只是不知道查的是什么之外的更多上下文；
- 代理者与最终解析节点如果串通，两条记录合起来就能还原「哪个 IP 在哪天查了哪个键」；
- 天桶只把关联窗口压到一天，跨天的长期行为仍然可以按天拼接；
- 代理不可用时本 crate 会退回到直接查询，并在结果里把路径标成 `LookupRoute::Direct`——调用方
  看得见这次查询暴露了自己的地址。

查询不是不可关联的，只是关联成本被抬高了。

## 装配：节点要调用什么，按什么顺序

装配层（`meshline-node`）只需要这一串调用。`seed` 是持久化的 32 字节节点种子——**同一份种子同时
交给 libp2p 身份与记录签发钥匙**，于是 `peer`/`relay`/`storage` 记录的键正好落在本端节点标识上
（`one_seed_gives_one_node_identity_for_the_swarm_and_for_its_peer_record` 钉住这条不变量）。

```rust
let seed: [u8; 32] = node_seed_from_config();          // 持久化，跨重启不变
let record_key = Key::from_seed(&seed);

// 1. 版本链：静态创世版本 + 注入的七键钥匙环
let keyring = GenesisKeyring::new(seven_public_keys)?;
let chain = Chain::genesis(genesis_publication, keyring)?;

// 2. 节点自己起通道并持有它（同一份 seed 决定 libp2p 身份），发现只拿同一个句柄
let channel = Arc::new(InternetChannel::start_from_seed(&seed, internet_config).await?);
let mut discovery = Discovery::attach(Arc::clone(&channel), chain, policy)?;

// 3. 上一次会话留下的对端（可 0..n 条），然后入网
discovery.remember(peer, addresses, now);
let report = discovery.join(now, JOIN_BUDGET).await?;   // report.joined() 为假不是错误

// 4. 记录：签名 → 发布；按策略解析
let record = Record::seal(payload, now, &record_key)?;
let outcome = discovery.publish(&record, now).await?;   // outcome.replicated 为假表示只在本地
let found = discovery.resolve(record.key(), now).await?; // found.route: Local / Proxy{peer} / Direct

// 5. 维护（每次唤醒/定时）
discovery.absorb(now).await?;                            // 把路由表对端记进名册
discovery.offer_publication(candidate, now)?;            // 6 小时一次的列表检查
```

`internet_config` 里 `DhtConfig::mode` 默认 `Auto`（确认外部地址后才转服务端，符合 `C-ROLE-3`）；
只有确实对外可达的节点才应显式设成 `Server`。

**传输归节点，发现借用它。** 单二进制产品里只能有一条 swarm、一个 libp2p 身份：节点起通道、用它
收发消息，`Discovery::attach` 收的是同一个句柄。发现不会另起 swarm——`tests/discovery_transport.rs`
里节点 A 只持有通道、没有任何发现实例，仍然能看到 B 拨进来的连接，就是这条的证明。
`Discovery::start` 与 `start_from_seed` 保留给测试和独立跑的场合使用。

## 记录

九种类型（`peer`、`relay`、`storage`、`mailbox`、`inbox`、`channel`、`manifest`、`bootstrap`、
`revocation`），全部自签名、自校验：签名覆盖类型、键、签发时间、有效期与负载，键由负载与签发者
算出来。字段里**没有**任何通信关系（没有好友、没有成员、没有订阅者），满足 `C-SEC-8`。

## 实现注记：拨号不要复用监听端口

libp2p 的 `Swarm::dial(multiaddr)` 默认**复用监听端口**发起连接。在「一条 bootstrap 条目已死、另一条
活着」这种最常见的形态里，先对死地址拨号失败、紧接着拨活地址会直接拿到 `EADDRINUSE`：内核里上一次
拨号的 socket 还压在同一个本地端口上。症状是「Kademlia 时灵时不灵」，根因却在拨号参数上。

因此 `meshline-internet` 的拨号一律走 `DialOpts` + `allocate_new_port()`，由内核挑空闲端口；解析对端
身份时取地址里**最后一个** `/p2p/`（电路地址的第一个是中继的 id，不是目的地）。重构拨号路径时请保留
这两点，否则 `C-DISC-3` 的「部分 bootstrap 不可用」会退化成偶发失败。

## 实现注记：拨号必须钉住条目身份，代理失败不是「不存在」

- **拨号与身份绑定。** 版本链比对的是条目里的 `peer_id`，不比对地址里的 `/p2p/`。所以拨 bootstrap
  条目时走 `DhtHandle::dial_for(peer_id, addresses)`：只有最后一个 `/p2p/` 与条目身份一致的地址才会
  被拨。否则一条签名完全合法的条目就能把地址指向别人的节点，等于让签名列表对「谁在应答」失去意义。
- **代理查询有三种答复，不是两种。** `0 = 没有这条记录`、`1 = 有`、`2 = 查询失败`。把「代理没能查」
  回成「没有」，会让请求方把一次失败的查询当成权威结论，既不换代理也不退回直查。查询失败时
  `Discovery::resolve_with` 会换下一个代理，全部失败后才直查。
- **入站记录先过准入再落盘。** Kademlia 服务端收到任何对端投来的记录都要先过 `Admission`（验签、
  键归属、时钟、每签发者配额）。读取侧的验证拦得住坏记录被信任，拦不住它们占容量。

## 这里没有什么

消息路由、分片传输、链、UI 都不在这里；bootstrap 列表的分发介质（DNS、IPFS、HTTP 镜像）也不在
这里——本 crate 实现签名出版的格式与校验，不实现托管。
