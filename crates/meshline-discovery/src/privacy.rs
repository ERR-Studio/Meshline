// SPDX-License-Identifier: GPL-3.0-or-later
//! 查询隐私（ADR-0012 第 4 节）。
//!
//! ADR 的结论很硬：`channel` 与 `inbox` 的键不是伪名。`channel_id` 是稳定标识，公开频道还会被
//! 到处分享，所以任何知道它的人都能算出键——哈希一个已知标识不隐藏关联。两条措施因此同时生效：
//!
//! 1. **天桶**：键里带天序号（[`crate::key::RecordKey::channel`]），同一频道的查询跨天不可关联；
//! 2. **一跳代理（默认开启）**：查询交给一个已建立连接的对端，由它去问 DHT。最终解析记录的节点
//!    看到的是代理者的地址，而不是请求者的。
//!
//! 残余风险写在 [`LookupPolicy`] 的文档与 crate README 里，不假装查询不可关联。直接的 DHT 查询
//! 仍然保留为代理不可用时的退路，并会被如实标记成 [`LookupRoute::Direct`]——调用方看得见这次
//! 查询暴露了自己的地址。

use std::time::Duration;

use meshline_core::NodeId;

/// 一次查询实际走的路径。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LookupRoute {
    /// 本地记录池命中，没有产生任何网络查询。
    Local,
    /// 经一个已连接的对端转发，本端地址没有出现在查询路径上。
    Proxy {
        /// 代理者。
        peer: NodeId,
    },
    /// 直接查询。最终解析记录的节点看到了本端地址。
    Direct,
}

/// 查询策略。
///
/// 默认 `proxy = true`：ADR 把一跳代理写成**不是可选项**，所以默认路径不会直接暴露地址。
/// `direct_fallback = true` 表示代理不可用时仍走一次直接查询——宁可拿得到记录、并在结果里
/// 标明 [`LookupRoute::Direct`]，也不要静默失败。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LookupPolicy {
    /// 是否把查询交给一个已连接的对端转发。
    pub proxy: bool,
    /// 代理不可用时是否退回到直接查询。
    pub direct_fallback: bool,
    /// 单条记录值的上限（防止对端塞回一个巨大的答复）。
    pub value_limit: usize,
    /// 单次查询的预算。
    pub budget: Duration,
}

impl Default for LookupPolicy {
    fn default() -> Self {
        Self::proxied(Duration::from_secs(30))
    }
}

impl LookupPolicy {
    /// 默认策略：一跳代理 + 直接退路。
    #[must_use]
    pub fn proxied(budget: Duration) -> Self {
        Self {
            proxy: true,
            direct_fallback: true,
            value_limit: 8 * 1024,
            budget,
        }
    }

    /// 明确要求直接查询（例如本端还没有任何已连接对端）。
    #[must_use]
    pub fn direct(budget: Duration) -> Self {
        Self {
            proxy: false,
            direct_fallback: true,
            ..Self::proxied(budget)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_policy_proxies_by_default() {
        let policy = LookupPolicy::default();
        assert!(policy.proxy, "ADR-0012: the one-hop proxy is not optional");
        assert!(
            policy.direct_fallback,
            "a failed proxy must not lose the lookup"
        );
    }

    #[test]
    fn a_direct_policy_says_so_in_the_result() {
        let policy = LookupPolicy::direct(Duration::from_secs(5));
        assert!(!policy.proxy);
        assert_eq!(policy.budget, Duration::from_secs(5));
    }
}
