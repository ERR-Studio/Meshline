// SPDX-License-Identifier: GPL-3.0-or-later
//! 密文边界（规格 §4、C-STO-2、C-SEC-5）。
//!
//! 规格把写入顺序写死：完整文件先本地加密，再对密文分片与纠删编码。只靠约定守不住这条，
//! 所以这里用类型守住：[`crate::ErasureCoder::encode`] 只接受 [`Ciphertext`]，而 `Ciphertext`
//! 没有从 `&[u8]` 明文构造的公开途径。明文想进编码器，必须先经过一次可评审的显式转换。

/// 端侧已经封好的内容。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ciphertext(Vec<u8>);

impl Ciphertext {
    /// 由调用方声明「这些字节已经是密文」后构造。
    ///
    /// 只有两种情况可以调用：密封器的输出（经由 [`Sealed`]），或跨节点接口上对方已封好的字节
    /// ——[`meshline_core::ContentStore`] 的入参由 trait 契约保证是密文。
    #[must_use]
    pub fn from_sealed_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// 密文字节。
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// 密文长度，档位选择与分片形状都以它为准。
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// 是否为空。空明文经真实密封器加密后一般仍有长度，这里只反映字节事实。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 一次本地加密的结果。
///
/// 这是唯一允许离开发送端的类型：写入路径只会把它变成密文分片，不会把它还原成明文。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sealed(Ciphertext);

impl Sealed {
    /// 用加密原语产出的密文构造。实现方只应在 [`crate::ContentSealer::seal`] 里调用。
    #[must_use]
    pub fn from_ciphertext(ciphertext: Ciphertext) -> Self {
        Self(ciphertext)
    }

    /// 其中的密文。
    #[must_use]
    pub fn ciphertext(&self) -> &Ciphertext {
        &self.0
    }

    /// 取出其中的密文。
    #[must_use]
    pub fn into_ciphertext(self) -> Ciphertext {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_round_trips_its_ciphertext() {
        let sealed = Sealed::from_ciphertext(Ciphertext::from_sealed_bytes(vec![1, 2, 3]));
        assert_eq!(sealed.ciphertext().len(), 3);
        assert_eq!(sealed.into_ciphertext().as_bytes(), &[1, 2, 3]);
        assert!(Ciphertext::from_sealed_bytes(Vec::new()).is_empty());
    }
}
