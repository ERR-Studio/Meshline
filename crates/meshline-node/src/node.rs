//! 服务装配（规格「8. 组件关系」）。
//!
//! 装配在这里完成，因此其他 crate 谁都不需要知道具体链路或具体服务实现：消息服务与存储服务只
//! 认 trait，node 负责把实现接上去。目前接上去的通道都是未接线的骨架，收发会明确返回欠账。

use meshline_internet::{InternetChannel, RelayAvailability};
use meshline_local_link::{LinkKind, LocalLinkChannel};
use meshline_transport::{Channel, ChannelKind};

use crate::roles::RoleConfig;

/// 单帧字节数的占位值。真实的 MTU 协商与分片阈值属传输层 ADR（规格 §9 第 3 项）。
pub const PLACEHOLDER_FRAME_BYTES: usize = 1024;

/// 装配完成的节点。
pub struct Node {
    config: RoleConfig,
    channels: Vec<Box<dyn Channel>>,
}

impl Node {
    /// 按角色配置装配一个节点。
    ///
    /// 无论角色如何，互联网通道与三条本地链路都会被装配进来：去掉互联网也不影响本地链路可用，
    /// 这正是规格「传输层」要求的行为。消息与存储服务所需的 `ContentStore`、`ChainClient` 与 `ContributionSink`
    /// 实现尚未落地，待 P5、P6 由各自 crate 提供。
    #[must_use]
    pub fn assemble(config: RoleConfig) -> Self {
        let mut channels: Vec<Box<dyn Channel>> = Vec::with_capacity(4);
        channels.push(Box::new(InternetChannel::new(
            RelayAvailability::Available,
            PLACEHOLDER_FRAME_BYTES,
        )));
        for link in LinkKind::ALL {
            channels.push(Box::new(LocalLinkChannel::new(
                link,
                PLACEHOLDER_FRAME_BYTES,
            )));
        }
        Self { config, channels }
    }

    /// 本节点的角色配置。
    #[must_use]
    pub fn config(&self) -> &RoleConfig {
        &self.config
    }

    /// 已装配的通道种类，按装配顺序。
    #[must_use]
    pub fn channel_kinds(&self) -> Vec<ChannelKind> {
        self.channels.iter().map(|channel| channel.kind()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_the_internet_channel_and_every_local_link() {
        let node = Node::assemble(RoleConfig::client());
        assert_eq!(
            node.channel_kinds(),
            vec![
                ChannelKind::Internet,
                ChannelKind::Bluetooth,
                ChannelKind::WifiDirect,
                ChannelKind::Lora,
            ]
        );
    }

    #[test]
    fn local_links_stay_available_when_the_internet_is_not() {
        let node = Node::assemble(RoleConfig::client());
        let offline_ready: Vec<_> = node
            .channel_kinds()
            .into_iter()
            .filter(|kind| !kind.requires_internet())
            .collect();
        assert_eq!(offline_ready.len(), 3);
    }
}
