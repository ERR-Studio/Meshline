// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话建立：一次带签名的 hello 换出一个双方共享的会话。
//!
//! 发起方先拿着对方的预共享包做一次混合封装，再用自己的设备钥匙对 hello 签名。签名覆盖
//! 预共享包与封装密文，因此「把真包配上攻击者自己造的密文」这种替换会被拒：接收方验签时
//! 密文已经是签名内容的一部分。
//!
//! 转录绑定值是两侧各自独立算出的「谁能和谁说话」：发起方身份、发起方设备、接收方身份、
//! 接收方设备。它同时进了共享密钥的派生，所以任何一方对身份的误解都会导致两侧密钥不同，
//! 会话直接建立不起来，而不是带着错误绑定继续跑。

use alloc::vec::Vec;

use crate::{
    agreement::{AgreementCiphertext, KeyAgreement},
    error::{CryptoError, Result},
    hash,
    identity::IdentityPublic,
    session::link::{Role, Session},
    session::prekey::PrekeyBundle,
    session::trust::PeerTrust,
    wire::{Reader, Writer},
};

/// hello 的线格式版本。
pub const HELLO_VERSION: u8 = 1;

/// 转录绑定的域分隔标签。
const BIND_LABEL: &str = "meshline.session.bind.v1";

/// hello 签名的域分隔标签。
const HELLO_LABEL: &str = "meshline.session.hello.v1";

/// 发起方递给接收方的第一段报文。
#[derive(Clone, PartialEq, Eq)]
pub struct SessionHello {
    bundle: PrekeyBundle,
    ciphertext: AgreementCiphertext,
    signature: [u8; 64],
}

impl SessionHello {
    /// 发起会话：封装、签名，并返回本端会话与要发出去的 hello。
    ///
    /// `trust` 是发起方对收件人的信任视图（联系人邀请 + 设备登记簿 + 当前时间）；对方的设备
    /// 未授权、已吊销或已过期时直接失败。
    ///
    /// # Errors
    ///
    /// 对方的预共享包验签失败、设备不可用、协商失败或随机源不可用时返回错误。
    pub fn initiate(
        identity: &IdentityPublic,
        device: &crate::device::DeviceKeys,
        peer: &PrekeyBundle,
        trust: &PeerTrust<'_>,
        issued_at_ms: u64,
    ) -> Result<(Session, Self)> {
        trust.check(peer)?;
        let transcript = binding(
            identity.id(),
            device.id(),
            peer.identity().id(),
            peer.device().id(),
        );
        let (ciphertext, shared) =
            device.encapsulate(&peer.device().agreement_public(), &transcript)?;
        let bundle = PrekeyBundle::issue(identity, device, issued_at_ms)?;
        let signature = device.sign_challenge(&hello_payload(&bundle, &ciphertext)?);
        let session = Session::derive(&shared, &transcript, Role::Initiator);
        Ok((
            session,
            Self {
                bundle,
                ciphertext,
                signature,
            },
        ))
    }

    /// 接收会话：按信任视图核对发起方设备、验签、解封装，并返回本端会话。
    ///
    /// 这是「未授权设备没有收发入口」（C-DEV-1）的落点：hello 自带的签名只能证明某个设备签过
    /// 这些字节，是否「那个身份授权了它、且此刻仍有效」由 `trust` 判断。
    ///
    /// # Errors
    ///
    /// 发起方身份或设备不在联系人清单里、设备未登记 / 已吊销 / 已过期、hello 签名不符或协商
    /// 失败时返回错误。
    pub fn accept(
        &self,
        identity: &IdentityPublic,
        device: &crate::device::DeviceKeys,
        trust: &PeerTrust<'_>,
    ) -> Result<Session> {
        self.verify()?;
        trust.check(&self.bundle)?;
        let transcript = binding(
            self.bundle.identity().id(),
            self.bundle.device().id(),
            identity.id(),
            device.id(),
        );
        let shared = device.decapsulate(&self.ciphertext, &transcript)?;
        Ok(Session::derive(&shared, &transcript, Role::Responder))
    }

    /// 校验预共享包签名与 hello 签名。
    ///
    /// # Errors
    ///
    /// 签名不符返回 [`CryptoError::InvalidSignature`]。
    pub fn verify(&self) -> Result<()> {
        self.bundle.verify()?;
        self.bundle.device().descriptor().verify(
            &hello_payload(&self.bundle, &self.ciphertext)?,
            &self.signature,
        )
    }

    /// 发起方在这个 hello 里声明的身份。
    #[must_use]
    pub const fn identity(&self) -> &IdentityPublic {
        self.bundle.identity()
    }

    /// 发起方在这个 hello 里声明的设备。
    #[must_use]
    pub const fn device(&self) -> &crate::device::DevicePublicKeys {
        self.bundle.device()
    }

    /// 封装密文。
    #[must_use]
    pub const fn ciphertext(&self) -> &AgreementCiphertext {
        &self.ciphertext
    }

    /// 线格式。
    ///
    /// # Errors
    ///
    /// 内层结构超过 `u16` 长度上限时返回错误（当前字段远小于该上限）。
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut writer = Writer::new();
        writer.u8(HELLO_VERSION);
        writer.field(&self.bundle.to_bytes())?;
        writer.field(&self.ciphertext.to_bytes())?;
        writer.raw(&self.signature);
        Ok(writer.finish())
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 版本未知、长度不足、内层结构非法或尾部多余字节时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("hello version")?;
        if version != HELLO_VERSION {
            return Err(CryptoError::UnknownVersion { version });
        }
        let bundle = PrekeyBundle::from_bytes(reader.field("prekey bundle")?)?;
        let ciphertext = AgreementCiphertext::from_bytes(reader.field("agreement ciphertext")?)?;
        let signature = reader.array("hello signature")?;
        reader.finish()?;
        Ok(Self {
            bundle,
            ciphertext,
            signature,
        })
    }
}

impl core::fmt::Debug for SessionHello {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SessionHello")
            .field("identity", &self.bundle.identity().id())
            .field("device", &self.bundle.device().id())
            .finish_non_exhaustive()
    }
}

fn hello_payload(bundle: &PrekeyBundle, ciphertext: &AgreementCiphertext) -> Result<Vec<u8>> {
    Ok(hash::joined(&[
        HELLO_LABEL.as_bytes(),
        &bundle.to_bytes(),
        &ciphertext.to_bytes(),
    ]))
}

fn binding(
    initiator: meshline_core::IdentityId,
    initiator_device: meshline_core::DeviceId,
    responder: meshline_core::IdentityId,
    responder_device: meshline_core::DeviceId,
) -> Vec<u8> {
    hash::digest(
        BIND_LABEL,
        &[
            initiator.as_bytes(),
            initiator_device.as_bytes(),
            responder.as_bytes(),
            responder_device.as_bytes(),
        ],
    )
    .as_bytes()
    .to_vec()
}
