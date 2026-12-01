// SPDX-License-Identifier: GPL-3.0-or-later
//! Coin 余额这条路：激励链客户端还没接通，先由一个**有名字的**替身占位。
//!
//! 名字是 [`IncentiveClientStandIn::NAME`]，界面把它原样显示出来。替身不给出任何数字——余额是链上
//! 事实，编一个 0 会被读成「余额是零」，那是一种假成功。节点自己的账本接缝（`node/ledger.rs`）也是
//! 内存替身，没有可读的余额来源，所以这条路上现在没有任何真实答案可给。

use crate::client::errors::ClientApiError;
use crate::client::types::CoinBalance;

/// 激励链客户端的替身。链节点（P6 的 client 部分）接通后被真正的 `meshline_incentive::ChainClient` 换掉。
pub(super) struct IncentiveClientStandIn;

impl IncentiveClientStandIn {
    /// 界面显示用的名字。
    pub(super) const NAME: &'static str = "IncentiveClientStandIn";

    /// 余额查询。
    ///
    /// # Errors
    ///
    /// 一律返回 [`ClientApiErrorKind::StandIn`]，并指名这个替身。
    ///
    /// [`ClientApiErrorKind::StandIn`]: crate::client::errors::ClientApiErrorKind::StandIn
    pub(super) fn balance(&self) -> Result<CoinBalance, ClientApiError> {
        Err(ClientApiError::stand_in(
            "coinBalance",
            Self::NAME,
            "链客户端还没接通（`meshline-node` 的账本接缝仍是内存实现），没有可读的余额来源",
        ))
    }
}
