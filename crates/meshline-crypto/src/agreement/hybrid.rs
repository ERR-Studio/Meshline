// SPDX-License-Identifier: GPL-3.0-or-later
//! 生产实现：设备密钥对同时承担混合协商的两把钥匙。
//!
//! 只有 `std` 构建带这个实现：封装需要一次性随机（临时 X25519 私钥与 ML-KEM 消息），
//! 而 `no_std` 构建（Substrate runtime）只需要哈希与 Merkle 层。

use ml_kem::kem::Decapsulate;
use ml_kem::{B32, Ciphertext, MlKem768};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::{
    agreement::{AgreementCiphertext, AgreementPublicKey, KeyAgreement, SharedSecret, X25519_LEN},
    device::keys::DeviceKeys,
    error::{CryptoError, Result},
    hash,
    seed::random,
};

/// 组合两段共享秘密时的域分隔标签。
const COMBINE_LABEL: &str = "meshline.agreement.hybrid.v1";

impl KeyAgreement for DeviceKeys {
    fn public(&self) -> &AgreementPublicKey {
        DeviceKeys::agreement_public(self)
    }

    fn encapsulate(
        &self,
        peer: &AgreementPublicKey,
        transcript: &[u8],
    ) -> Result<(AgreementCiphertext, SharedSecret)> {
        let ephemeral = StaticSecret::from(random::<X25519_LEN>()?);
        let ephemeral_public = PublicKey::from(&ephemeral).to_bytes();
        let dh = ephemeral.diffie_hellman(&peer.x25519_key());
        if !dh.was_contributory() {
            return Err(CryptoError::AgreementFailed);
        }
        let encapsulation_key = peer.kem_key()?;
        let message = B32::from(random::<32>()?);
        let (ciphertext, kem_secret) = encapsulation_key.encapsulate_deterministic(&message);
        let encapsulated = ciphertext.as_slice().to_vec();
        let shared = combine(
            &dh.to_bytes(),
            kem_secret.as_slice(),
            &ephemeral_public,
            &peer.x25519,
            &encapsulated,
            transcript,
        );
        Ok((
            AgreementCiphertext {
                ephemeral: ephemeral_public,
                encapsulated,
            },
            shared,
        ))
    }

    fn decapsulate(&self, sent: &AgreementCiphertext, transcript: &[u8]) -> Result<SharedSecret> {
        let dh = self
            .agreement_secret()
            .diffie_hellman(&PublicKey::from(sent.ephemeral));
        if !dh.was_contributory() {
            return Err(CryptoError::AgreementFailed);
        }
        let ciphertext = Ciphertext::<MlKem768>::try_from(sent.encapsulated.as_slice())
            .map_err(|_| CryptoError::AgreementFailed)?;
        let kem_secret = self.kem_key().decapsulate(&ciphertext);
        Ok(combine(
            &dh.to_bytes(),
            kem_secret.as_slice(),
            &sent.ephemeral,
            &PublicKey::from(self.agreement_secret()).to_bytes(),
            &sent.encapsulated,
            transcript,
        ))
    }
}

fn combine(
    dh: &[u8; X25519_LEN],
    kem: &[u8],
    ephemeral: &[u8; X25519_LEN],
    static_public: &[u8; X25519_LEN],
    encapsulated: &[u8],
    transcript: &[u8],
) -> SharedSecret {
    let digest = hash::digest(
        COMBINE_LABEL,
        &[dh, kem, ephemeral, static_public, encapsulated, transcript],
    );
    SharedSecret(*digest.as_bytes())
}
