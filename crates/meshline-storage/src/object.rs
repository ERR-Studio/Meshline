// SPDX-License-Identifier: GPL-3.0-or-later
//! 一个对象在本端账本里的样子：当前清单、还在宽限期里的旧世代、软删除记录、下一个迁移世代。
//!
//! 这张记录是「对象」在本端的全部定义——分片说明内容在哪，它说明内容由哪些片、按什么参数拼回来。

use crate::{delete::SoftDelete, manifest::ObjectManifest, supersede::SupersededManifest};

/// 服务侧持有的一个对象。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ManagedObject {
    /// 当前清单。
    pub current: ObjectManifest,
    /// 已被取代、仍在宽限期内的旧清单。
    pub superseded: Vec<SupersededManifest>,
    /// 软删除记录；有值即本端隐藏。
    pub deleted: Option<SoftDelete>,
    /// 下一个可以留给迁移的世代号。
    ///
    /// 迁移世代在受理计划时就预留，避免两份基于同一份旧清单的计划写进同一个键。
    pub next_generation: u32,
}

impl ManagedObject {
    /// 当前是否本端可见。
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.deleted.is_none()
    }
}
