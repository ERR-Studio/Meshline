// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道 trait 与报文类型（规格「传输层」、§6「安全与隐私」）。

use async_trait::async_trait;
use meshline_core::NodeId;

use crate::{Capability, ChannelError, PeerAddr};

/// 一条链路属于哪一类传输。
///
/// 规格「传输层」要求新增一种链路不修改消息服务或存储服务的内部实现，因此链路种类只出现在
/// 通道实现内部与运维视图里，不出现在上层流程中。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ChannelKind {
    /// 互联网上的打洞直连与其可选的中继回退（规格「2. 网络层」）。
    Internet,
    /// 蓝牙。
    Bluetooth,
    /// Wi-Fi Direct。
    WifiDirect,
    /// LoRa 等远距低速链路。
    Lora,
}

impl ChannelKind {
    /// 全部通道种类，用于遍历与装配。
    pub const ALL: [Self; 4] = [
        Self::Internet,
        Self::Bluetooth,
        Self::WifiDirect,
        Self::Lora,
    ];

    /// 该链路是否以「能访问互联网」为前提。
    ///
    /// 规格「传输层」不允许把互联网可用写成系统可用的前提，所以本地链路一律返回 `false`。
    #[must_use]
    pub const fn requires_internet(self) -> bool {
        matches!(self, Self::Internet)
    }
}

/// 一次发送的回执。
///
/// 只表示报文已被通道接受并交给对端设备，不表示对端已阅读——规格 §3 明确不做已读回执。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Receipt {
    /// 交给链路的总字节数。
    pub bytes: usize,
}

/// 通道交上来的一条入站报文。
///
/// `payload` 只允许是密文：规格 §6 要求转发路径上不存在明文。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Inbound {
    /// 报文的来源端点。
    pub from: NodeId,
    /// 密文字节。
    pub payload: Vec<u8>,
}

/// 一条可插拔传输通道。
///
/// 实现方负责寻址、重传与链路保活；上层只管把密文交进来，把密文收上去。实现**不得**查看载荷
/// 内容：规格 §6 要求中继与任何中间节点都只搬运密文，所以通道能用的信息只有长度和目的地址。
#[async_trait]
pub trait Channel: Send + Sync {
    /// 该通道的种类。
    fn kind(&self) -> ChannelKind;

    /// 该通道的真实传输特性（单帧上限、可靠性、成本、可用条件、带宽、时延）。
    fn capability(&self) -> Capability;

    /// 单帧能承载的最大字节数。上层须在这之上自行分片（规格「4. 存储层」）。
    fn max_payload(&self) -> usize {
        self.capability().mtu
    }

    /// 把一个报文交给 `peer`。
    ///
    /// # Errors
    ///
    /// 报文超过 [`Channel::max_payload`]、对端不可达或链路尚未接线时返回错误。
    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError>;

    /// 取下一条入站报文。
    ///
    /// # Errors
    ///
    /// 链路关闭或解码失败时返回错误。
    async fn recv(&self) -> Result<Inbound, ChannelError>;

    /// 登记一个通道自有的对端地址，让 [`Channel::send`] 能连上此前不认识的对端。
    ///
    /// 地址字节由通道自己解释；不认识的格式必须报错而不是猜。默认实现表示该通道不需要登记
    /// （例如只能跟自己说话的回环通道）。
    ///
    /// # Errors
    ///
    /// 地址格式不被该通道接受，或对端无法解析时返回错误。
    async fn register(&self, _addr: &PeerAddr) -> Result<(), ChannelError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Availability, CostClass, Reliability};

    #[test]
    fn only_the_internet_channel_needs_the_internet() {
        assert!(ChannelKind::Internet.requires_internet());
        for kind in ChannelKind::ALL {
            if kind != ChannelKind::Internet {
                assert!(!kind.requires_internet(), "{kind:?} must work offline");
            }
        }
        assert_eq!(ChannelKind::ALL.len(), 4);
    }

    #[test]
    fn max_payload_follows_the_capability_mtu() {
        struct OnlyCapability;
        #[async_trait]
        impl Channel for OnlyCapability {
            fn kind(&self) -> ChannelKind {
                ChannelKind::Lora
            }
            fn capability(&self) -> Capability {
                Capability {
                    kind: ChannelKind::Lora,
                    mtu: 51,
                    reliability: Reliability::BestEffort { loss_permille: 50 },
                    cost: CostClass::Free,
                    availability: Availability::DutyCycled,
                    bandwidth_bps: 1_200,
                    rtt_millis: 2_000,
                }
            }
            async fn send(&self, _peer: &NodeId, _payload: &[u8]) -> Result<Receipt, ChannelError> {
                Err(ChannelError::Unavailable {
                    kind: ChannelKind::Lora,
                    pending: "test double",
                })
            }
            async fn recv(&self) -> Result<Inbound, ChannelError> {
                Err(ChannelError::Unavailable {
                    kind: ChannelKind::Lora,
                    pending: "test double",
                })
            }
        }

        let channel = OnlyCapability;
        assert_eq!(channel.max_payload(), 51);
        assert_eq!(channel.capability().mtu, 51);
    }
}
