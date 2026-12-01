# 决策记录（ADR）

规格 `docs/PROPOSAL.md` 的「9. 待决问题」列了 12 个尚未拍板、且会显著影响实现的选择。**这些问题
在编码之前必须先有 ADR**：先合入 `docs/decisions/NNNN-*.md`，再写依赖它的代码。

规则：

1. **ADR 先行。** 任何 crate 的实现若依赖 §9 的某个未决问题，先合 ADR。骨架阶段的做法是把接缝留成
   trait 并在文档注释里指向对应条目，而不是就地选一个方案。
2. **一份 ADR 只回答一个问题。** 编号连续，`0000` 是模板，已合入的编号不复用。
3. **ADR 不是草稿区。** 写进「决策」一节就是团队的当前答案；改动只能通过新的 ADR 取代旧的。

   **3a · 就地更正的唯一例外。** 一条 ADR 可以就地更正，但必须三条同时成立：(a) 改动只是把措辞
   对齐到一个**已经拍板**的结论，它本身不带来新结论——「已经拍板」指那一步的决定已经由拍板人做
   出，不是更正时才定的；(b) 替换掉的原文以引用块原样留在改动处，旁边标注拍板人与日期；(c) 由
   Captain 批准，并已向 raiot 报告。**任何改变决策实质、而不只是措辞的改动，仍然必须用新的 ADR
   取代旧的。** 最后这句是这条例外的边界：它挡住「更正措辞」被用来把一个决策悄悄改过评审。

   就地更正不改变生效时间。raiot 已拍板的，更正只是如实反映已生效的结论；由 Captain 按 (c) 拍板
   并报告的，按 (b) 在改动处标注「待 raiot 追认」，**追认前仍是提案，不构成生效约束**。所以
   (c) 的「报告」不等于「追认」，两者不可互换。

4. **不就地发明策略。** 经济参数、密码算法、冗余默认值、配置格式这些「规格没写」的东西，不得在代码
   里顺手定下来，也不得写进常量（见 `docs/PROJECT-CONSTRAINTS.md` 的 C-INC-7、C-STO-5、C-ROLE-6、
   C-SEC-9）。
5. **「待拍板」一节不许留空。** 没有遗留问题就明确写「无」；有，就写清还差谁的决定。

## 与规格 §9 的对应

| 规格 §9 | 待决问题 | 影响 |
| --- | --- | --- |
| 1 | 硬币经济如何设计 | `meshline-incentive` |
| 2 | 创世预挖的数量与释放规则 | `meshline-incentive` |
| 3 | NAT 打洞的可靠性 | `meshline-internet`、`meshline-transport` |
| 4 | 纠删编码参数如何选取 | `meshline-storage` |
| 5 | 密码算法与吊销传播 | `meshline-crypto` |
| 6 | 贡献证明如何核验 | `meshline-incentive` |
| 7 | 自建链框架选用（Substrate / Cosmos SDK） | `meshline-incentive` |
| 8 | 元数据保护的具体机制 | `meshline-crypto`、`meshline-message` |
| 9 | 群与 Channel 的密钥分发与更新 | `meshline-crypto`、`meshline-message` |
| 10 | Channel 的订阅与退出方式 | `meshline-message` |
| 11 | DHT 算法与 bootstrap 列表维护 | `meshline-discovery` |
| 12 | 角色配置文件的格式与配置项 | `meshline-node` |

这张表只是索引，不是决策。表里每一行都要等到对应编号的 ADR 合入，才算有了答案。
