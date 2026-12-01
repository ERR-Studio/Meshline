//! 频道的对外视图：所有者看得到自己建的频道，订阅者看得到自己订的频道。
//!
//! 两边看到的是同一个类型，但知道的东西不一样：所有者知道频道名与订阅者名单；订阅者只知道频道
//! 标识与所有者——分发信封不携带名字，所以订阅者侧的 `name` 是 `None`，界面据此显示标识前缀，
//! 而不是编一个名字出来。

use meshline_core::IdentityId;
use meshline_crypto::ChannelId;

use crate::node::Node;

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
}

impl Node {
    /// 本端建的全部频道，按频道标识排序。
    pub async fn owned_channels(&self) -> Vec<ChannelView> {
        let me = self.identity();
        self.channels
            .lock()
            .await
            .iter()
            .map(|(id, held)| ChannelView {
                id: *id,
                name: Some(held.name.clone()),
                owner: me,
                subscribers: Some(held.conversation.subscribers().copied().collect()),
            })
            .collect()
    }

    /// 本端订阅的全部频道，按频道标识排序。
    pub async fn subscribed_channels(&self) -> Vec<ChannelView> {
        self.subscriptions
            .lock()
            .await
            .iter()
            .map(|(id, subscribed)| ChannelView {
                id: *id,
                name: subscribed.name.clone(),
                owner: subscribed.owner,
                subscribers: None,
            })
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
            });
        }
        self.subscribed_channels()
            .await
            .into_iter()
            .find(|channel| channel.id == id)
    }
}
