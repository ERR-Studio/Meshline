// SPDX-License-Identifier: GPL-3.0-or-later
//! bootstrap 模块内部的编码器：与记录共用同一套定长大端约定。
//!
//! 单独放一份是为了让 `bootstrap` 子树不依赖 `record` 子树的私有模块。

pub use crate::record::wire::{Reader, Writer};
