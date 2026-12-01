// SPDX-License-Identifier: GPL-3.0-or-later
//! 一跳代理查询协议 `/meshline/discovery-lookup/1.0.0`（ADR-0012 第 4 节）。
//!
//! 请求方把 32 字节键交给一个**已建立连接**的对端，对端用自己的身份发起 DHT 查询，把记录字节
//! 原样送回。请求方本身不进入这次查询的路径，因此最终解析记录节点的对端看到的是代理者的地址。
//!
//! 线格式故意只有两段：
//!
//! ```text
//! request  := key: 32 bytes
//! response := status: u8 (0 = 没有, 1 = 有, 2 = 查询失败) | len: u32 BE | value: len bytes
//! ```
//!
//! **失败必须有自己的一格**：把「代理没查到」与「代理没能查」都回成空答复，会让请求方把一次失败的
//! 查询当成权威的「不存在」，从而放弃换代理或退回直查。这里只做帧读写，记录合法性由
//! `meshline-discovery` 验证。

use std::time::Duration;

use futures::io::{AsyncReadExt, AsyncWriteExt};
use libp2p::{PeerId, StreamProtocol, swarm::Stream};
use libp2p_stream::{Control, OpenStreamError};

use super::frame;
use super::types::DhtError;

/// 协议名。
pub(crate) const LOOKUP_PROTOCOL: &str = "/meshline/discovery-lookup/1.0.0";

/// 键宽度。
const KEY_LEN: usize = 32;

pub(crate) fn lookup_protocol() -> StreamProtocol {
    StreamProtocol::new(LOOKUP_PROTOCOL)
}

/// 经 `peer` 转发一次查询。
///
/// # Errors
///
/// 协议未打通、连接中断、预算用完、数据超限，或代理报告自己的查询失败时返回错误。**确定不存在**
/// 返回 `Ok(None)`。
pub(crate) async fn ask(
    control: &mut Control,
    peer: PeerId,
    key: &[u8; KEY_LEN],
    max_value_bytes: usize,
    budget: Duration,
) -> Result<Option<Vec<u8>>, DhtError> {
    let opened = tokio::time::timeout(budget, control.open_stream(peer, lookup_protocol())).await;
    let mut stream = match opened {
        Ok(Ok(stream)) => stream,
        Ok(Err(OpenStreamError::UnsupportedProtocol(_))) => {
            return Err(DhtError::Proxy {
                reason: "the peer does not speak the discovery lookup protocol",
            });
        }
        Ok(Err(_)) => {
            return Err(DhtError::Proxy {
                reason: "the lookup stream could not be opened",
            });
        }
        Err(_) => {
            return Err(DhtError::Proxy {
                reason: "opening the proxy stream timed out",
            });
        }
    };
    let exchanged = tokio::time::timeout(budget, exchange(&mut stream, key, max_value_bytes)).await;
    match exchanged {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(reason)) => Err(DhtError::Proxy { reason }),
        Err(_) => Err(DhtError::Proxy {
            reason: "the proxy did not answer within the budget",
        }),
    }
}

async fn exchange(
    stream: &mut Stream,
    key: &[u8; KEY_LEN],
    max_value_bytes: usize,
) -> Result<Option<Vec<u8>>, &'static str> {
    stream.write_all(key).await.map_err(|_| "write failed")?;
    stream.flush().await.map_err(|_| "flush failed")?;
    read_reply(stream, max_value_bytes).await
}

/// 读一条请求键。
pub(crate) async fn read_request(stream: &mut Stream) -> Option<[u8; KEY_LEN]> {
    let mut key = [0u8; KEY_LEN];
    stream.read_exact(&mut key).await.ok()?;
    Some(key)
}

/// 回写答复。
pub(crate) async fn write_reply(stream: &mut Stream, reply: Reply<'_>) {
    let frame = frame::encode(reply);
    if stream.write_all(&frame).await.is_err() {
        return;
    }
    let _ = stream.flush().await;
}

/// 一条答复。
pub(crate) enum Reply<'a> {
    /// 代理查过，确定没有。
    Miss,
    /// 找到了记录。
    Found(&'a [u8]),
    /// 代理自己没能完成查询。
    Failed,
}

async fn read_reply(
    stream: &mut Stream,
    max_value_bytes: usize,
) -> Result<Option<Vec<u8>>, &'static str> {
    let mut header = [0u8; frame::HEADER_LEN];
    stream
        .read_exact(&mut header)
        .await
        .map_err(|_| "the proxy closed before answering")?;
    let len = frame::body_len(&header);
    if len > max_value_bytes {
        return Err("the proxy answered with an oversized record");
    }
    let mut body = vec![0u8; len];
    if len > 0 {
        stream
            .read_exact(&mut body)
            .await
            .map_err(|_| "the proxy closed mid-record")?;
    }
    frame::decode(&header, &body)
}
