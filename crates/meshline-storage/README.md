# meshline-storage

存储微服务：本地加密 → 密文分片 → 纠删编码 → 分布到多个节点 → 按门槛重建。对应规格
「4. 存储层」与 `docs/PROJECT-CONSTRAINTS.md` 的 C-STO-1…C-STO-5。

## 分片摘要只防损坏，不承担认证

`ShardDigest` 是 BLAKE3-256 截断到 128 位（ADR-0006 把「内容寻址与完整性」定在 BLAKE3 上）。
它在清单里逐片记录，读取时用来发现**传输、落盘或核对过程中**的字节变化。

它**不**证明内容属于谁、也没有被伪造过：所有分片都是密文，密文的真实性与完整性由端侧 AEAD 在
解封时判定（ADR-0006 的 XChaCha20-Poly1305）。因此摘要只是一个廉价的自校验，换不来认证，也不
需要换：没有密钥的节点本来就无法伪造一份能被解开的密文。

分布计划里的 rendezvous 打分用 xxh3，那不是摘要而是排序哈希——它只需要稳定与便宜，与密码学
无关，故意不掺进内容寻址的算法族里。

## 模块分工

| 模块 | 职责 |
| --- | --- |
| `write_path` | 明文 → 密文 → 分片；写入顺序的唯一入口，`ContentSealer` 由 `meshline-crypto` 实现 |
| `ciphertext` | `Ciphertext` / `Sealed`：编码器只吃密文的类型级保证 |
| `codec` / `reed_solomon` / `rs_decode` | GF(2^16) Reed-Solomon 接缝、编码与重建（`reed-solomon-simd`，`k+m ≤ 65536`） |
| `tuning` / `stripe` | ADR-0005 的冗余档位表（10+4 默认）与条带划分（`stripe_count = ceil(len / (k × 16 MiB))`） |
| `placement` / `rendezvous` | rendezvous hashing 的分片落点，容量提示与「不落单节点」约束 |
| `read_path` | 取样、核摘要、按门槛重建；不足即失败关闭 |
| `repair` / `migration` | 缺片重建；改参时取代清单并保留旧世代 30 天（ADR-0005） |
| `store` | 分片搬运边界；故意没有删除方法（无远程擦除） |
| `manifest` / `ledger` | 不可变清单、世代与软删除记录 |
| `delete` | 软删除：本端隐藏 + 链上留痕 |

## 测试

```bash
cargo test -p meshline-storage
```

往返覆盖 0 B、1 B、恰好一个分片宽、多分片与 2 MiB；容错矩阵穷举 0…m 片丢失与 m+1 片丢失；
位翻转与截断必须报 `DigestMismatch`；另有分布确定性、修复计划摘要一致性、迁移宽限期与
节点不可达下的读取。
