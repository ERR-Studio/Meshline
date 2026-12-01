//! # meshline-crypto
//!
//! 身份密钥、设备子密钥、会话密钥与元数据封装。对应规格「好友与身份确认」「多设备」
//! 与「6. 安全与隐私」。
//!
//! 本 crate 目前只有**控制面**：设备授权的登记与吊销是真实逻辑，可以独立测试。任何密码学
//! 运算都还没有实现——算法由 ADR 定稿（规格 §9 第 5 项、第 8 项）后再接线。本 crate 不得
//! 出现自制的哈希、签名、KEM 或密钥交换，只允许把不透明密钥字节交给未来的原语实现。

pub mod device;
pub mod error;
pub mod key;
pub mod seal;

pub use device::{DeviceRegistry, DeviceStatus};
pub use error::CryptoError;
pub use key::KeyMaterial;
pub use seal::{EnvelopeFields, MetadataSealer};
