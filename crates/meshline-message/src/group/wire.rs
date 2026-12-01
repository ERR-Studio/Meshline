// SPDX-License-Identifier: GPL-3.0-or-later
//! 群管理记录的线格式：待签名的那一段加上签名。
//!
//! 接收方先 [`GroupRecord::verify`] 再应用。读取越界一律 `Malformed`，不猜。

use meshline_core::IdentityId;
use meshline_crypto::GroupId;

use crate::error::MessageError;

use super::record::{GroupRecord, ManagementOp, malformed};

impl GroupRecord {
    /// 全量线格式：待签名的那一段加上签名。管理记录要送到成员手上，所以它必须有线格式；
    /// 接收方先 [`Self::verify`] 再 [`Group::apply`](crate::group::Group::apply)。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let payload = self.payload();
        let mut out = Vec::with_capacity(4 + payload.len() + 64);
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&payload);
        out.extend_from_slice(&self.signature);
        out
    }

    /// 由线格式还原一条记录。
    ///
    /// 还原不等于可信：签名要用群主公钥校验过才算数。
    ///
    /// # Errors
    ///
    /// 字节被截断、版本或动作标签不认识时返回 [`MessageError::Crypto`]。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, MessageError> {
        let mut reader = Reader::new(bytes);
        let len = reader.u32()? as usize;
        let payload = reader.take(len)?;
        let signature = reader.fixed::<64>()?;
        let mut fields = Reader::new(payload);
        let version = fields.u8()?;
        if version != 1 {
            return Err(malformed("an unknown group record version"));
        }
        let group = GroupId::from_bytes(fields.fixed::<32>()?);
        let revision = fields.u64()?;
        let op = match fields.u8()? {
            1 => ManagementOp::Add(IdentityId::from_bytes(fields.fixed::<32>()?)),
            2 => ManagementOp::Remove(IdentityId::from_bytes(fields.fixed::<32>()?)),
            3 => {
                let len = fields.u32()? as usize;
                let name = std::str::from_utf8(fields.take(len)?)
                    .map_err(|_| malformed("a group name is not UTF-8"))?
                    .to_owned();
                ManagementOp::Rename(name)
            }
            _ => return Err(malformed("an unknown group management action")),
        };
        let issued_at_ms = fields.u64()?;
        if !fields.is_empty() || !reader.is_empty() {
            return Err(malformed("a group record carries trailing bytes"));
        }
        let record = Self {
            group,
            revision,
            op,
            issued_at_ms,
            signature,
        };
        Ok(record)
    }
}

/// 线格式的游标读取器：越界一律报 `Malformed`，不猜。
struct Reader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> Reader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], MessageError> {
        let end = self.cursor.checked_add(len).ok_or_else(|| {
            malformed("a group record declares a length past the end of its bytes")
        })?;
        let slice = self
            .bytes
            .get(self.cursor..end)
            .ok_or_else(|| malformed("a group record is shorter than its own length fields"))?;
        self.cursor = end;
        Ok(slice)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], MessageError> {
        self.take(N)?
            .try_into()
            .map_err(|_| malformed("a group record field is not the width it claims"))
    }

    fn u8(&mut self) -> Result<u8, MessageError> {
        Ok(self.fixed::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, MessageError> {
        Ok(u32::from_be_bytes(self.fixed::<4>()?))
    }

    fn u64(&mut self) -> Result<u64, MessageError> {
        Ok(u64::from_be_bytes(self.fixed::<8>()?))
    }

    fn is_empty(&self) -> bool {
        self.cursor == self.bytes.len()
    }
}
