// SPDX-License-Identifier: GPL-3.0-or-later
//! 频道的对外视图：所有者看得到自己建的频道，订阅者看得到自己订的频道。
//!
//! 两边看到的是同一个类型，但知道的东西不一样：所有者知道频道名与订阅者名单；订阅者只知道频道
//! 标识与所有者——分发信封不携带名字，所以订阅者侧的 `name` 是 `None`，界面据此显示标识前缀，
//! 而不是编一个名字出来。

use meshline_core::IdentityId;
use meshline_crypto::ChannelId;

use crate::node::Node;
use crate::node::channel_store::{ChannelRecord, ChannelRole};

/// 一个订阅中的频道：所有者与频道名（分发信封不带名字，所以这里通常是 `None`）。
pub(crate) struct SubscribedChannel {
    /// 所有者身份：频道消息的签名只认它。
    pub(crate) owner: IdentityId,
    /// 订阅者看到的频道名。
    pub(crate) name: Option<String>,
    /// 本端停在第几代钥匙上（来自最近一份被接受的分发信封）。
    pub(crate) epoch: u32,
}

/// 一个频道的对外快照。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChannelView {
    /// 频道标识。
    pub id: ChannelId,
    /// 频道名；只有所有者知道。
    pub name: Option<String>,
    /// 所有者身份。
    pub owner: IdentityId,
    /// 订阅者名单；只有所有者知道（`None` 表示本端是订阅者）。
    pub subscribers: Option<Vec<IdentityId>>,
    /// 本端这次进程里有没有它的钥匙。没有的时候频道照旧在列表里、历史照旧读得到，但收发不了：
    /// 订阅者要重新订阅，所有者要用同一个名字重新建一次。
    pub locked: bool,
    /// 本端停在第几代钥匙上。所有者重建一次频道，这里就多一格：订阅者只有重新收到一份分发
    /// 信封才能跟上，界面据此说清楚「钥匙换了」。
    pub epoch: u32,
}

impl Node {
    /// 本端建的全部频道，按频道标识排序。
    pub async fn owned_channels(&self) -> Vec<ChannelView> {
        let me = self.identity();
        let live = self.channels.lock().await;
        let records = self.channel_records.lock().await;
        live.iter()
            .map(|(id, held)| ChannelView {
                id: *id,
                name: Some(held.name.clone()),
                owner: me,
                subscribers: Some(held.conversation.subscribers().copied().collect()),
                locked: false,
                epoch: held.channel.epoch(),
            })
            .chain(
                // 有记录、没有钥匙的：重启之后所有者的频道就是这样。
                records
                    .iter()
                    .filter(|(id, record)| {
                        record.role == ChannelRole::Owner && !live.contains_key(*id)
                    })
                    .map(|(id, record)| locked_view(*id, record)),
            )
            .collect()
    }

    /// 本端订阅的全部频道，按频道标识排序。
    pub async fn subscribed_channels(&self) -> Vec<ChannelView> {
        let live = self.subscriptions.lock().await;
        let records = self.channel_records.lock().await;
        live.iter()
            .map(|(id, subscribed)| ChannelView {
                id: *id,
                name: subscribed.name.clone(),
                owner: subscribed.owner,
                subscribers: None,
                locked: false,
                epoch: subscribed.epoch,
            })
            .chain(
                // 有记录、没有钥匙的：重启之后订阅者的频道就是这样。
                records
                    .iter()
                    .filter(|(id, record)| {
                        record.role == ChannelRole::Subscriber && !live.contains_key(*id)
                    })
                    .map(|(id, record)| locked_view(*id, record)),
            )
            .collect()
    }

    /// 一个频道的快照：本端持有或订阅过它才有。
    pub async fn channel_view(&self, id: ChannelId) -> Option<ChannelView> {
        if let Some(held) = self.channels.lock().await.get(&id) {
            return Some(ChannelView {
                id,
                name: Some(held.name.clone()),
                owner: self.identity(),
                subscribers: Some(held.conversation.subscribers().copied().collect()),
                locked: false,
                epoch: held.channel.epoch(),
            });
        }
        if let Some(subscribed) = self.subscriptions.lock().await.get(&id) {
            return Some(ChannelView {
                id,
                name: subscribed.name.clone(),
                owner: subscribed.owner,
                subscribers: None,
                locked: false,
                epoch: subscribed.epoch,
            });
        }
        self.channel_records
            .lock()
            .await
            .get(&id)
            .map(|record| locked_view(id, record))
    }
}

/// 一个「有记录、没钥匙」的频道视图。
fn locked_view(id: ChannelId, record: &ChannelRecord) -> ChannelView {
    ChannelView {
        id,
        name: record.name.clone(),
        owner: record.owner,
        subscribers: None,
        locked: true,
        epoch: record.epoch,
    }
}
