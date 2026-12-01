// SPDX-License-Identifier: GPL-3.0-or-later
//! 频道密钥簿：按频道记「当前这一代钥匙」，并按纪元决定要不要换掉它。
//!
//! 分发信封可以重发、可以后到，而同一个频道也会**换钥匙**——所有者用同一个名字重建频道时频道
//! 标识不变、纪元抬高、钥匙重生成。所以登记一把钥匙不是一次写入，而是一个有序的决定：
//!
//! - 纪元更高：新一代的分发，装上去；
//! - 纪元更低：被取代的旧信封后到，丢掉——装上去会让之后在新钥匙下封出来的消息全都解不开；
//! - 纪元相同、材料相同：同一份信封的重复投递，丢掉；
//! - 纪元相同、材料不同：两份信封互相排不出先后，保留先到的那把，拒绝后来的。
//!
//! 最后一条是这次改动的要点。过去的实现按纪元无条件覆盖，理由是 `Channel::create` 恒用纪元 0，
//! 不覆盖就永远收不到重建后的钥匙。纪元现在真的前进了，覆盖不再需要：同纪元不同材料只可能是
//! 一份被取代的信封在重建之后才到，覆盖它就是把新钥匙换成旧的。

use std::cmp::Ordering;
use std::collections::BTreeMap;

use meshline_crypto::{ChannelId, ChannelKey};

/// 一次频道密钥登记的结果。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChannelKeyUpdate {
    /// 装上了一把新的钥匙：首次登记，或纪元更高。
    Installed,
    /// 同一个纪元、同一份材料：重发的信封，丢掉。
    Duplicate,
    /// 纪元更低：被取代的旧信封后到，丢掉。
    Stale,
    /// 同一个纪元却是另一把钥匙：排不出先后，保留先到的那把，拒绝后来的。
    Conflicting,
}

impl ChannelKeyUpdate {
    /// 本端是否停在登记前的那个纪元上（结论文旧信封、以及排不出先后的那种）。
    #[must_use]
    pub const fn kept_previous(self) -> bool {
        matches!(self, Self::Stale | Self::Conflicting)
    }
}

/// 本端持有的频道钥匙，按频道标识索引。
///
/// 钥匙与它的纪元放在同一条记录里：两份并列的表会在某一分支上分叉，而「第几代的钥匙」只有一个
/// 真值。
#[derive(Default)]
pub(crate) struct ChannelKeys {
    held: BTreeMap<ChannelId, HeldKey>,
}

struct HeldKey {
    key: ChannelKey,
    epoch: u32,
}

impl ChannelKeys {
    /// 按纪元登记一把频道钥匙，返回这次登记做了什么。
    pub(crate) fn install(
        &mut self,
        channel: ChannelId,
        key: ChannelKey,
        epoch: u32,
    ) -> ChannelKeyUpdate {
        if let Some(held) = self.held.get(&channel) {
            let update = match epoch.cmp(&held.epoch) {
                Ordering::Less => ChannelKeyUpdate::Stale,
                Ordering::Equal if held.key.matches(&key) => ChannelKeyUpdate::Duplicate,
                Ordering::Equal => ChannelKeyUpdate::Conflicting,
                Ordering::Greater => return self.replace(channel, key, epoch),
            };
            return update;
        }
        self.replace(channel, key, epoch)
    }

    fn replace(&mut self, channel: ChannelId, key: ChannelKey, epoch: u32) -> ChannelKeyUpdate {
        self.held.insert(channel, HeldKey { key, epoch });
        ChannelKeyUpdate::Installed
    }

    /// 本端此刻为这个频道持有的钥匙与它的纪元。
    pub(crate) fn get(&self, channel: &ChannelId) -> Option<(&ChannelKey, u32)> {
        self.held.get(channel).map(|held| (&held.key, held.epoch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel() -> ChannelId {
        ChannelId::from_bytes([7; 32])
    }

    #[test]
    fn an_older_channel_key_never_rolls_the_epoch_back() {
        // 所有者重建频道时标识不变、纪元加一；重发的旧分发信封可能后到。让旧的覆盖新的，之后在
        // 新钥匙下封出来的消息就全都解不开了。
        let mut keys = ChannelKeys::default();
        let newer = ChannelKey::from_bytes([0x11; 32]);
        let older = ChannelKey::from_bytes([0x22; 32]);
        assert_eq!(
            keys.install(channel(), newer, 2),
            ChannelKeyUpdate::Installed
        );
        assert_eq!(keys.install(channel(), older, 1), ChannelKeyUpdate::Stale);
        assert_eq!(
            keys.get(&channel())
                .map(|(key, epoch)| (key.matches(&ChannelKey::from_bytes([0x11; 32])), epoch)),
            Some((true, 2)),
            "a lower epoch is ignored, and the key installed at the higher epoch stays"
        );
    }

    #[test]
    fn a_higher_epoch_replaces_the_key() {
        let mut keys = ChannelKeys::default();
        keys.install(channel(), ChannelKey::from_bytes([0x11; 32]), 1);
        let bumped = ChannelKey::from_bytes([0x33; 32]);
        assert_eq!(
            keys.install(channel(), bumped, 2),
            ChannelKeyUpdate::Installed
        );
        let (key, epoch) = keys.get(&channel()).expect("a key");
        assert_eq!(epoch, 2);
        assert!(key.matches(&ChannelKey::from_bytes([0x33; 32])));
    }

    #[test]
    fn the_same_envelope_twice_at_one_epoch_is_a_duplicate() {
        let mut keys = ChannelKeys::default();
        let key = ChannelKey::from_bytes([0x11; 32]);
        keys.install(channel(), key, 4);
        // 重发：同一纪元、同一份材料。
        assert_eq!(
            keys.install(channel(), ChannelKey::from_bytes([0x11; 32]), 4),
            ChannelKeyUpdate::Duplicate
        );
    }

    #[test]
    fn a_same_epoch_key_with_other_material_is_refused() {
        // 两份同纪元的信封互不排序：先到的那把留着，后来的既不覆盖也不推进。
        let mut keys = ChannelKeys::default();
        keys.install(channel(), ChannelKey::from_bytes([0x11; 32]), 1);
        let update = keys.install(channel(), ChannelKey::from_bytes([0x44; 32]), 1);
        assert_eq!(update, ChannelKeyUpdate::Conflicting);
        assert!(update.kept_previous());
        let (key, epoch) = keys.get(&channel()).expect("a key");
        assert_eq!(epoch, 1);
        assert!(
            key.matches(&ChannelKey::from_bytes([0x11; 32])),
            "the first key at this epoch is the one that stays"
        );
    }
}
