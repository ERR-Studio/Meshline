// SPDX-License-Identifier: GPL-3.0-or-later
//! 负载的确定性编解码。

use super::Payload;
use super::info::{ChannelInfo, PeerInfo, RelayInfo, StorageInfo};
use crate::DiscoveryError;
use crate::key::RecordKind;
use crate::record::wire::{Reader, Writer};

impl Payload {
    /// 编码。
    ///
    /// # Errors
    ///
    /// 某个字段超过长度上限时返回错误。
    pub fn encode(&self) -> Result<Vec<u8>, DiscoveryError> {
        let mut writer = Writer::new();
        match self {
            Self::Peer(info) => {
                strings(&mut writer, &info.addresses)?;
                strings(&mut writer, &info.observed)?;
                writer.u64(info.next_punch_at);
            }
            Self::Relay(info) => {
                strings(&mut writer, &info.addresses)?;
                writer.u8(info.tier).u8(info.price_hint);
                writer.bytes(info.hop_protocol.as_bytes())?;
            }
            Self::Storage(info) => {
                strings(&mut writer, &info.addresses)?;
                writer.u8(info.free_tier).bytes(&info.stake)?;
            }
            Self::Mailbox {
                key,
                public_key,
                next_hop,
            } => {
                writer.bytes(key)?.bytes(public_key)?;
                match next_hop {
                    Some(hop) => {
                        writer.u8(1).bytes(hop.as_bytes())?;
                    }
                    None => {
                        writer.u8(0);
                    }
                }
            }
            Self::Inbox(info) | Self::Channel(info) => {
                writer
                    .bytes(&info.channel_id)?
                    .u32(info.day)
                    .blob(&info.body)?;
            }
            Self::Manifest {
                content_root,
                manifest,
            } => {
                writer.bytes(content_root)?.blob(manifest)?;
            }
            Self::Bootstrap(publication) => {
                writer.blob(publication)?;
            }
            Self::Revocation {
                identity,
                chain_ref,
            } => {
                writer.bytes(identity)?.bytes(chain_ref)?;
            }
        }
        Ok(writer.finish())
    }

    /// 解码。
    ///
    /// # Errors
    ///
    /// 字节不足、长度越界或含尾巴时返回错误。
    pub fn decode(kind: RecordKind, body: &[u8]) -> Result<Self, DiscoveryError> {
        let mut reader = Reader::new(body);
        let payload = match kind {
            RecordKind::Peer => Self::Peer(PeerInfo {
                addresses: read_strings(&mut reader)?,
                observed: read_strings(&mut reader)?,
                next_punch_at: reader.u64()?,
            }),
            RecordKind::Relay => Self::Relay(RelayInfo {
                addresses: read_strings(&mut reader)?,
                tier: reader.u8()?,
                price_hint: reader.u8()?,
                hop_protocol: read_string(&mut reader)?,
            }),
            RecordKind::Storage => Self::Storage(StorageInfo {
                addresses: read_strings(&mut reader)?,
                free_tier: reader.u8()?,
                stake: fixed(&mut reader)?,
            }),
            RecordKind::Mailbox => {
                let key = fixed(&mut reader)?;
                let public_key = fixed(&mut reader)?;
                let next_hop = match reader.u8()? {
                    0 => None,
                    1 => Some(read_string(&mut reader)?),
                    _ => {
                        return Err(DiscoveryError::Malformed {
                            reason: "mailbox next-hop flag is not 0 or 1",
                        });
                    }
                };
                Self::Mailbox {
                    key,
                    public_key,
                    next_hop,
                }
            }
            RecordKind::Inbox | RecordKind::Channel => {
                let info = ChannelInfo {
                    channel_id: fixed(&mut reader)?,
                    day: reader.u32()?,
                    body: reader.blob()?.to_vec(),
                };
                if kind == RecordKind::Inbox {
                    Self::Inbox(info)
                } else {
                    Self::Channel(info)
                }
            }
            RecordKind::Manifest => Self::Manifest {
                content_root: fixed(&mut reader)?,
                manifest: reader.blob()?.to_vec(),
            },
            RecordKind::Bootstrap => Self::Bootstrap(reader.blob()?.to_vec()),
            RecordKind::Revocation => Self::Revocation {
                identity: fixed(&mut reader)?,
                chain_ref: fixed(&mut reader)?,
            },
        };
        reader.finish()?;
        Ok(payload)
    }
}

fn strings(writer: &mut Writer, values: &[String]) -> Result<(), DiscoveryError> {
    let count = u8::try_from(values.len()).map_err(|_| DiscoveryError::Malformed {
        reason: "more than 255 address strings",
    })?;
    writer.u8(count);
    for value in values {
        writer.bytes(value.as_bytes())?;
    }
    Ok(())
}

fn read_strings(reader: &mut Reader<'_>) -> Result<Vec<String>, DiscoveryError> {
    let count = usize::from(reader.u8()?);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(read_string(reader)?);
    }
    Ok(out)
}

fn read_string(reader: &mut Reader<'_>) -> Result<String, DiscoveryError> {
    let bytes = reader.bytes()?;
    String::from_utf8(bytes.to_vec()).map_err(|_| DiscoveryError::Malformed {
        reason: "string field is not valid UTF-8",
    })
}

fn fixed(reader: &mut Reader<'_>) -> Result<[u8; 32], DiscoveryError> {
    <[u8; 32]>::try_from(reader.bytes()?).map_err(|_| DiscoveryError::Malformed {
        reason: "fixed-width field is not 32 bytes",
    })
}
