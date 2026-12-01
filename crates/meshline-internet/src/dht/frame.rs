// SPDX-License-Identifier: GPL-3.0-or-later
//! 代理查询的答复帧：`status(1) | len(u32 BE) | value`。
//!
//! 单独成模块是为了让「失败不是缺失」这条不变量能被直接测试：帧的编解码不依赖任何流。

use super::proxy::Reply;

/// 状态字节与长度前缀的宽度。
pub(super) const HEADER_LEN: usize = 5;

/// 答复状态：没有这条记录。
const STATUS_MISS: u8 = 0;
/// 答复状态：找到记录。
const STATUS_FOUND: u8 = 1;
/// 答复状态：代理自己的查询失败了（超时、被拒等），不代表记录不存在。
const STATUS_FAILED: u8 = 2;

/// 编码一整帧。
pub(super) fn encode(reply: Reply<'_>) -> Vec<u8> {
    let (status, body) = match reply {
        Reply::Miss => (STATUS_MISS, &[][..]),
        Reply::Found(bytes) => (STATUS_FOUND, bytes),
        Reply::Failed => (STATUS_FAILED, &[][..]),
    };
    let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    let mut frame = Vec::with_capacity(HEADER_LEN + body.len());
    frame.push(status);
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(body);
    frame
}

/// 帧头里的正文长度。
pub(super) fn body_len(header: &[u8; HEADER_LEN]) -> usize {
    u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize
}

/// 解析一帧。
pub(super) fn decode(header: &[u8], body: &[u8]) -> Result<Option<Vec<u8>>, &'static str> {
    if header.len() != HEADER_LEN {
        return Err("the proxy closed mid-answer");
    }
    if body.len() != body_len(&[header[0], header[1], header[2], header[3], header[4]]) {
        return Err("the proxy closed mid-record");
    }
    match header[0] {
        STATUS_MISS => Ok(None),
        STATUS_FOUND => Ok(Some(body.to_vec())),
        STATUS_FAILED => Err("the proxy could not complete the lookup"),
        _ => Err("the proxy answered with an unknown status"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_miss_a_hit_and_a_failure_are_three_different_answers() {
        let miss = encode(Reply::Miss);
        assert_eq!(decode(&miss[..HEADER_LEN], &miss[HEADER_LEN..]), Ok(None));

        let hit = encode(Reply::Found(b"record"));
        assert_eq!(
            decode(&hit[..HEADER_LEN], &hit[HEADER_LEN..]),
            Ok(Some(b"record".to_vec()))
        );

        // 关键的一条：代理自己的查询失败不能伪装成「没有这条记录」。
        let failed = encode(Reply::Failed);
        assert!(decode(&failed[..HEADER_LEN], &failed[HEADER_LEN..]).is_err());
    }

    #[test]
    fn truncated_frames_and_unknown_statuses_are_refused() {
        let hit = encode(Reply::Found(&[0u8; 8]));
        assert!(decode(&hit[..3], &[]).is_err());
        assert!(decode(&hit[..HEADER_LEN], &hit[HEADER_LEN..HEADER_LEN + 4]).is_err());
        assert_eq!(
            decode(&[7, 0, 0, 0, 0], &[]),
            Err("the proxy answered with an unknown status")
        );
    }
}
