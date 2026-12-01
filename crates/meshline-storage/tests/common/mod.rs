// SPDX-License-Identifier: GPL-3.0-or-later
//! 集成测试共用的测试双。
//!
//! 这里的密封器**不是加密**：它逐字节异或，只为验证接线与顺序。真实加密由 `meshline-crypto`
//! 在规格 §9#5 的 ADR 落地后提供。
#![allow(dead_code)]
#![allow(unused_imports)]

pub mod chunks;
pub mod cluster;
pub mod flaky;
pub mod harness;
pub mod identity;
pub mod scratch;
pub mod serving;
pub mod wire;

pub use scratch::Scratch;

use std::sync::{Arc, Mutex};

use meshline_core::NodeId;
use meshline_storage::{
    Ciphertext, ContentSealer, EncodedObject, ErasureCoder, ErasurePolicy, NodeCapacity,
    ReedSolomon, Sealed, Shard, StorageError, Stripe, StripeShape,
};

/// 逐字节异或的密封器：可逆、确定性，且输出与输入不共享任何连续片段。
#[derive(Clone, Copy)]
pub struct XorSealer(pub u8);

impl XorSealer {
    fn mix(&self, bytes: &[u8]) -> Vec<u8> {
        bytes.iter().map(|byte| byte ^ self.0).collect()
    }
}

impl ContentSealer for XorSealer {
    fn seal(&self, plaintext: &[u8]) -> Result<Sealed, StorageError> {
        Ok(Sealed::from_ciphertext(Ciphertext::from_sealed_bytes(
            self.mix(plaintext),
        )))
    }

    fn open(&self, sealed: &Ciphertext) -> Result<Vec<u8>, StorageError> {
        Ok(self.mix(sealed.as_bytes()))
    }
}

/// 一次被记录下来的调用。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Call {
    /// 密封器收到了这些字节。
    Seal(Vec<u8>),
    /// 编码器收到了这些字节。
    Encode(Vec<u8>),
    /// 编码器重建出了这些字节。
    Reconstruct(Vec<u8>),
    /// 密封器被要求解密这些字节。
    Open(Vec<u8>),
}

/// 调用记录。
#[derive(Clone, Default)]
pub struct Recorder(Arc<Mutex<Vec<Call>>>);

impl Recorder {
    /// 追加一条记录。
    pub fn push(&self, call: Call) {
        self.0.lock().expect("recorder").push(call);
    }

    /// 全部记录，按发生顺序。
    pub fn calls(&self) -> Vec<Call> {
        self.0.lock().expect("recorder").clone()
    }

    /// 编码器收到的每一次入参。
    pub fn encoded_inputs(&self) -> Vec<Vec<u8>> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Encode(bytes) => Some(bytes),
                _ => None,
            })
            .collect()
    }
}

/// 记录入参的密封器。
pub struct RecordingSealer {
    /// 调用记录。
    pub recorder: Recorder,
    /// 被记录的实现。
    pub inner: XorSealer,
}

impl ContentSealer for RecordingSealer {
    fn seal(&self, plaintext: &[u8]) -> Result<Sealed, StorageError> {
        self.recorder.push(Call::Seal(plaintext.to_vec()));
        self.inner.seal(plaintext)
    }

    fn open(&self, sealed: &Ciphertext) -> Result<Vec<u8>, StorageError> {
        self.recorder.push(Call::Open(sealed.as_bytes().to_vec()));
        self.inner.open(sealed)
    }
}

/// 记录入参的编码器。
pub struct RecordingCoder {
    /// 调用记录。
    pub recorder: Recorder,
    /// 被记录的实现。
    pub inner: ReedSolomon,
}

impl ErasureCoder for RecordingCoder {
    fn encode(
        &self,
        ciphertext: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<EncodedObject, StorageError> {
        self.recorder
            .push(Call::Encode(ciphertext.as_bytes().to_vec()));
        self.inner.encode(ciphertext, policy)
    }

    fn encode_stripe(
        &self,
        shape: StripeShape,
        bytes: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<Stripe, StorageError> {
        self.recorder.push(Call::Encode(bytes.as_bytes().to_vec()));
        self.inner.encode_stripe(shape, bytes, policy)
    }

    fn reconstruct(
        &self,
        policy: ErasurePolicy,
        shape: StripeShape,
        shards: &[Shard],
    ) -> Result<Vec<u8>, StorageError> {
        let bytes = self.inner.reconstruct(policy, shape, shards)?;
        self.recorder.push(Call::Reconstruct(bytes.clone()));
        Ok(bytes)
    }
}

/// 在一条一次性运行时上跑一段 async 调用。
///
/// 分片搬运是真的 async（要等链路），测试保持同步写法：每个调用自己起一个单线程运行时。
/// 这里没有并发需求，也不共享任何运行时状态。
pub fn done<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the test runtime builds")
        .block_on(future)
}

/// 第 `index` 个测试节点。
pub fn node(index: u8) -> NodeId {
    let mut bytes = [0_u8; NodeId::LEN];
    bytes[0] = index;
    bytes[NodeId::LEN - 1] = index.wrapping_mul(7);
    NodeId::from_bytes(bytes)
}

/// `count` 个不设容量上限的节点。
pub fn nodes(count: u8) -> Vec<NodeCapacity> {
    (0..count)
        .map(|index| NodeCapacity::unlimited(node(index)))
        .collect()
}

/// 构造一组测试参数。
pub fn policy(data_shards: u16, parity_shards: u16) -> ErasurePolicy {
    ErasurePolicy::new(data_shards, parity_shards).expect("valid test policy")
}

/// 一段确定性的非退化内容，避免异或替身把字节映射成自身。
pub fn payload(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| ((index.wrapping_mul(31) ^ 0x5a) as u8) | 0x01)
        .collect()
}
