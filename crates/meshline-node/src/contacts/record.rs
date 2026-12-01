// SPDX-License-Identifier: GPL-3.0-or-later
//! 联系人记录的线格式：一段文本就是一次线下交换。

use meshline_core::NodeId;
use meshline_crypto::ContactOffer;
use meshline_crypto::device::{DeviceAuthorization, DeviceRegistry};
use serde::{Deserialize, Serialize};

use super::Contact;
use crate::NodeError;
use crate::hex;

/// 一份联系人的线格式。它同时是联系人簿里的一行和两节点之间交换的那段文本。
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactRecord {
    /// 联系人邀请的二维码文本（`MHC1-…`）。
    pub offer: String,
    /// 对端的节点标识，十六进制。
    pub node: String,
    /// 对端的通道端点（multiaddr）。
    pub addr: String,
    /// 对端签发给它自己设备的授权记录，十六进制，一条一行。
    #[serde(default)]
    pub auth: Vec<String>,
    /// 对端是否对外承接存储分片。缺省为否：没声明过的对端不该被当成存储节点。
    #[serde(default)]
    pub storage: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactFile {
    #[serde(default)]
    pub(crate) contact: Vec<ContactRecord>,
}

pub(crate) fn parse_record(record: &ContactRecord, now_ms: u64) -> Result<Contact, NodeError> {
    let offer =
        ContactOffer::from_compact_string(&record.offer).map_err(|error| NodeError::Contact {
            reason: format!("contact offer is invalid: {error}"),
        })?;
    let node_bytes = hex::decode(&record.node).map_err(|_| NodeError::Contact {
        reason: "node id is not hex".to_owned(),
    })?;
    let node_bytes: [u8; NodeId::LEN] = node_bytes.try_into().map_err(|_| NodeError::Contact {
        reason: "node id must be 32 bytes".to_owned(),
    })?;
    let node = NodeId::from_bytes(node_bytes);
    let mut registry = DeviceRegistry::new();
    let mut authorizations = Vec::with_capacity(record.auth.len());
    for encoded in &record.auth {
        let bytes = hex::decode(encoded).map_err(|_| NodeError::Contact {
            reason: "device authorization is not hex".to_owned(),
        })?;
        let authorization =
            DeviceAuthorization::from_bytes(&bytes).map_err(|error| NodeError::Contact {
                reason: format!("device authorization is invalid: {error}"),
            })?;
        if authorization.identity() != offer.identity().id() {
            return Err(NodeError::Contact {
                reason: "a device authorization was issued by a different identity".to_owned(),
            });
        }
        if !offer.devices().contains(authorization.device_descriptor()) {
            return Err(NodeError::Contact {
                reason: "a device authorization names a device the offer does not list".to_owned(),
            });
        }
        registry
            .authorize(&authorization, offer.identity(), now_ms)
            .map_err(|error| NodeError::Contact {
                reason: format!("device authorization was refused: {error}"),
            })?;
        authorizations.push(authorization);
    }
    if registry.identity().is_none() {
        return Err(NodeError::Contact {
            reason: "the contact carries no device authorization".to_owned(),
        });
    }
    Ok(Contact {
        offer,
        node,
        addr: record.addr.clone(),
        registry,
        authorizations,
        storage: record.storage,
    })
}

pub(crate) fn record_of(contact: &Contact) -> ContactRecord {
    ContactRecord {
        offer: contact.offer.to_compact_string(),
        node: hex::encode(contact.node.as_bytes()),
        addr: contact.addr.clone(),
        storage: contact.storage,
        auth: contact
            .authorizations
            .iter()
            .filter_map(|record| record.to_bytes().ok())
            .map(|bytes: Vec<u8>| hex::encode(&bytes))
            .collect(),
    }
}
