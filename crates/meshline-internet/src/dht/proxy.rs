//! 一跳代理查询协议 `/meshline/discovery-lookup/1.0.0`（ADR-0012 第 4 节）。
//!
//! 请求方把 32 字节键交给一个**已建立连接**的对端，对端用自己的身份发起 DHT 查询，把记录字节
//! 原样送回。请求方本身不进入这次查询的路径，因此最终解析记录节点的对端看到的是代理者的地址。
//!
//! 线格式故意只有两段：
//!
//! ```text
//! request  := key: 32 bytes
//! response := len: u32 BE | value: len bytes        (len = 0 表示不存在)
//! ```
//!
//! 本模块只做帧读写，不判断记录是否合法：签名与键归属由 `meshline-discovery` 验证。

use std::time::Duration;

use futures::io::{AsyncReadExt, AsyncWriteExt};
use libp2p::{PeerId, StreamProtocol, swarm::Stream};
use libp2p_stream::{Control, OpenStreamError};

use super::types::DhtError;

/// 协议名。
pub(crate) const LOOKUP_PROTOCOL: &str = "/meshline/discovery-lookup/1.0.0";

/// 键宽度。
const KEY_LEN: usize = 32;

/// 长度前缀宽度。
const LEN_PREFIX: usize = 4;

pub(crate) fn lookup_protocol() -> StreamProtocol {
    StreamProtocol::new(LOOKUP_PROTOCOL)
}

/// 经 `peer` 转发一次查询。
///
/// # Errors
///
/// 协议未打通、连接中断、预算用完或数据超限时返回错误。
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

/// 回写一条答复。`value` 为 `None` 或空表示不存在。
pub(crate) async fn write_reply(stream: &mut Stream, value: Option<&[u8]>) {
    let body = value.unwrap_or_default();
    let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    if stream.write_all(&len.to_be_bytes()).await.is_err() {
        return;
    }
    if !body.is_empty() {
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;
}

async fn read_reply(
    stream: &mut Stream,
    max_value_bytes: usize,
) -> Result<Option<Vec<u8>>, &'static str> {
    let mut header = [0u8; LEN_PREFIX];
    stream
        .read_exact(&mut header)
        .await
        .map_err(|_| "the proxy closed before answering")?;
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 {
        return Ok(None);
    }
    if len > max_value_bytes {
        return Err("the proxy answered with an oversized record");
    }
    let mut value = vec![0u8; len];
    stream
        .read_exact(&mut value)
        .await
        .map_err(|_| "the proxy closed mid-record")?;
    Ok(Some(value))
}
