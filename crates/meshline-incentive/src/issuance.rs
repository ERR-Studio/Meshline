// SPDX-License-Identifier: GPL-3.0-or-later
//! 初始发行路径（规格「初始 coin 发行」）。
//!
//! 规格把发行路径写死了：创世预挖进基金会金库，再按规则渐进释放，用于引导早期的存储与转发
//! 节点；不采用 ICO 发售，也不走完全公平启动。这里用一个只有单个变体的枚举把这条变成不可
//! 误用的类型：代码里不存在另一条发行路径可以被配置打开。
//!
//! 预挖数量、释放节奏与金库治理见规格 §9 第 2 项，由 ADR 定稿；本模块不写任何比例。

/// 系统中唯一的发行方式。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Issuance {
    /// 创世块预挖，进入基金会金库后按规则释放。
    GenesisPreMine,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issuance_has_exactly_one_path() {
        // 这条穷尽匹配是护栏：将来若有人新增 ICO 或公平启动变体，这里会编译失败。
        let only = Issuance::GenesisPreMine;
        let name = match only {
            Issuance::GenesisPreMine => "genesis-pre-mine",
        };
        assert_eq!(name, "genesis-pre-mine");
    }
}
