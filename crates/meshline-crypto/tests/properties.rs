// SPDX-License-Identifier: GPL-3.0-or-later
//! 属性测试：每个解码器对任意输入都不 panic，且「编码—解码—再编码」稳定。
//!
//! 解码器是唯一直接面对不可信字节的入口，所以逐一用随机字节喂它们；一个 `unwrap` 或
//! 越界索引都会在这里变成失败用例，而不是线上的崩溃。

use meshline_crypto::agreement::{AgreementCiphertext, AgreementPublicKey};
use meshline_crypto::contact::ContactOffer;
use meshline_crypto::device::revocation::Revocation;
use meshline_crypto::{
    ChannelGrant, ChannelPost, DeviceAuthorization, Hash, PrekeyBundle, SenderKeyDistribution,
    SenderKeyMessage, SessionHello, SessionMessage,
};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn device_authorization_decoder_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = DeviceAuthorization::from_bytes(&bytes);
    }

    #[test]
    fn revocation_decoder_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = Revocation::from_bytes(&bytes);
    }

    #[test]
    fn contact_offer_decoder_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..1024)) {
        let _ = ContactOffer::from_bytes(&bytes);
    }

    #[test]
    fn contact_offer_text_decoder_never_panics(text in "\\PC{0,600}") {
        let _ = ContactOffer::from_compact_string(&text);
    }

    #[test]
    fn prekey_bundle_decoder_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let _ = PrekeyBundle::from_bytes(&bytes);
    }

    #[test]
    fn session_hello_decoder_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let _ = SessionHello::from_bytes(&bytes);
    }

    #[test]
    fn session_message_decoder_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = SessionMessage::from_bytes(&bytes);
    }

    #[test]
    fn sender_key_decoders_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = SenderKeyDistribution::from_bytes(&bytes);
        let _ = SenderKeyMessage::from_bytes(&bytes);
    }

    #[test]
    fn channel_decoders_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let _ = ChannelGrant::from_bytes(&bytes);
        let _ = ChannelPost::from_bytes(&bytes);
    }

    #[test]
    fn agreement_decoders_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..1300)) {
        let _ = AgreementCiphertext::from_bytes(&bytes);
        let _ = AgreementPublicKey::from_bytes(&bytes);
    }

    #[test]
    fn hash_and_short_code_decoders_never_panic(text in "\\PC{0,128}") {
        let _ = Hash::from_hex(&text);
        let _ = meshline_crypto::ShortCode::parse(&text);
        let _ = text.parse::<meshline_crypto::Fingerprint>();
    }

    #[test]
    fn base32_roundtrip_is_stable(bytes in prop::collection::vec(any::<u8>(), 0..96)) {
        use meshline_crypto::contact::{ContactOffer as Offer, ShortCode};
        // 用真实邀请做往返：编码后解码必须回到同一份字节。
        let identity = meshline_crypto::Identity::from_seed(&meshline_crypto::Seed::from_bytes([7u8; 32]));
        let device = meshline_crypto::DeviceKeys::from_seed(&meshline_crypto::Seed::from_bytes([8u8; 32]));
        let name = String::from_utf8_lossy(&bytes[..bytes.len().min(16)]);
        let offer = Offer::new(
            *identity.public(),
            &name,
            vec![*device.public().descriptor()],
            [0u8; 16],
        );
        if let Ok(offer) = offer {
            let text = offer.to_compact_string();
            prop_assert_eq!(Offer::from_compact_string(&text).expect("roundtrip"), offer.clone());
            let code = ShortCode::of(&offer);
            prop_assert!(code.matches(&offer));
        }
    }
}
