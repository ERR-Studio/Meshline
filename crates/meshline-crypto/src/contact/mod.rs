// SPDX-License-Identifier: GPL-3.0-or-later
//! 好友与身份确认：线下交换的两种形式（二维码串、8 字符短码）与人工比对。
//!
//! 规格 C-ID-1/C-ID-2 划定的边界在这里体现为类型：没有「上传联系人」「在线查身份」「推荐
//! 好友」的入口，只有把一条邀请变成字符串、再从字符串读回来，以及双方各自算出的确认摘要。

pub mod confirm;
pub mod offer;
pub mod shortcode;

pub use confirm::{ConfirmationDigest, verify as verify_confirmation};
pub use offer::ContactOffer;
pub use shortcode::{SHORT_CODE_LEN, ShortCode, ShortCodeBook};
