// SPDX-License-Identifier: GPL-3.0-or-later
//! 联系人簿：只在本地保存，交换在线下完成（`C-ID-1`、`C-ID-2`）。
//!
//! 一条联系人记录包含三样东西，缺一不可：
//!
//! - 联系人邀请（`ContactOffer`）：线下核对过的身份与设备清单；
//! - 设备授权记录：没有它就无法判断「这台设备此刻是否仍被授权」（`C-DEV-1`）；
//! - 对端的通道端点：介质不同（互联网 / 蓝牙 / 直连），上层的职责只是原样保存。
//!
//! 文件是 TOML，落在密钥文件旁边；一份备份带走身份与联系人。

mod record;

use std::path::{Path, PathBuf};

use meshline_core::{IdentityId, NodeId};
use meshline_crypto::ContactOffer;
use meshline_crypto::device::{DeviceAuthorization, DeviceRegistry};

use crate::NodeError;
use crate::vault::Vault;

pub use record::ContactRecord;
use record::{ContactFile, parse_record, record_of};

/// 一份已经校验过的联系人。
#[derive(Clone, Debug)]
pub struct Contact {
    /// 线下交换来的邀请。
    pub offer: ContactOffer,
    /// 对端节点标识。
    pub node: NodeId,
    /// 对端的通道端点。
    pub addr: String,
    /// 对端设备的授权状态。
    pub registry: DeviceRegistry,
    /// 对端交给我们的授权记录原文，写回联系人簿时要逐字节还给文件。
    pub authorizations: Vec<DeviceAuthorization>,
    /// 对端在邀请里声明自己对外承接存储分片。
    pub storage: bool,
}

impl Contact {
    /// 联系人身份。
    #[must_use]
    pub fn identity(&self) -> IdentityId {
        self.offer.identity().id()
    }

    /// 显示名。
    #[must_use]
    pub fn name(&self) -> &str {
        self.offer.display_name()
    }
}

/// 本端的联系人簿。
///
/// 盘上那份是 [`Vault`] 的密文：联系人里对端是谁、交换过哪些设备授权，本身就是一张通信关系图，
/// 不该以明文躺在一份可以被拷走的目录里。
pub struct ContactBook {
    vault: Option<Vault>,
    path: Option<PathBuf>,
    contacts: Vec<Contact>,
}

impl ContactBook {
    /// 从文件读取联系人；文件不存在时是一本空簿（首次交换之前本来就没人）。
    ///
    /// # Errors
    ///
    /// 文件存在但读不出来、不是合法 TOML、或某条记录校验失败时返回错误。
    pub fn load(vault: &Vault, path: Option<PathBuf>, now_ms: u64) -> Result<Self, NodeError> {
        let Some(path) = path else {
            return Ok(Self {
                vault: None,
                path: None,
                contacts: Vec::new(),
            });
        };
        let bytes = vault.read(&path)?;
        let Some(bytes) = bytes else {
            return Ok(Self {
                vault: Some(vault.clone()),
                path: Some(path),
                contacts: Vec::new(),
            });
        };
        let text = String::from_utf8(bytes).map_err(|_| NodeError::Contact {
            reason: format!(
                "{}: the decrypted contact book is not UTF-8",
                path.display()
            ),
        })?;
        let file: ContactFile = toml::from_str(&text).map_err(|error| NodeError::Contact {
            reason: format!("{}: {error}", path.display()),
        })?;
        let mut contacts = Vec::with_capacity(file.contact.len());
        for record in &file.contact {
            contacts.push(parse_record(record, now_ms)?);
        }
        Ok(Self {
            vault: Some(vault.clone()),
            path: Some(path),
            contacts,
        })
    }

    /// 收下一段交换来的联系人文本并持久化。
    ///
    /// # Errors
    ///
    /// 文本不合法、授权记录验签失败、或写文件失败时返回错误。
    pub fn accept(&mut self, text: &str, now_ms: u64) -> Result<IdentityId, NodeError> {
        let record: ContactRecord = toml::from_str(text).map_err(|error| NodeError::Contact {
            reason: error.to_string(),
        })?;
        let contact = parse_record(&record, now_ms)?;
        let identity = contact.identity();
        self.contacts
            .retain(|existing| existing.identity() != identity);
        self.contacts.push(contact);
        self.save()?;
        Ok(identity)
    }

    fn save(&self) -> Result<(), NodeError> {
        let Some(vault) = &self.vault else {
            return Err(NodeError::Contact {
                reason: "no vault is configured for the contact book".to_owned(),
            });
        };
        let Some(path) = &self.path else {
            return Err(NodeError::Contact {
                reason: "no contact book path is configured".to_owned(),
            });
        };
        let file = ContactFile {
            contact: self.contacts.iter().map(record_of).collect(),
        };
        let text = toml::to_string(&file).map_err(|error| NodeError::Contact {
            reason: error.to_string(),
        })?;
        vault.publish(path, text.as_bytes())?;
        Ok(())
    }

    /// 按身份查联系人。
    #[must_use]
    pub fn get(&self, identity: &IdentityId) -> Option<&Contact> {
        self.contacts
            .iter()
            .find(|contact| contact.identity() == *identity)
    }

    /// 按通道端点查联系人身份。收到的帧只带端点，身份要在这里换回来。
    #[must_use]
    pub fn identity_of_node(&self, node: &NodeId) -> Option<IdentityId> {
        self.contacts
            .iter()
            .find(|contact| contact.node == *node)
            .map(Contact::identity)
    }

    /// 全部联系人。
    #[must_use]
    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    /// 文件路径。
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
}
