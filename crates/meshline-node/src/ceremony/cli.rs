//! `meshline genesis` 的参数：一份公开构件路径、一份私钥文件路径、第一个 bootstrap 节点。
//!
//! 参数解析放在库里而不是二进制里，理由和配置解析一样：二进制只该负责把参数接上，能被直接调用的
//! 函数才能被测试。这里只做语法与一致性检查，不碰密码学。

use std::path::PathBuf;

use libp2p::Multiaddr;
use libp2p::multiaddr::Protocol;
use meshline_core::NodeId;
use meshline_internet::identity::peer_id_of;

use super::Request;

/// `genesis` 子命令自己的用法说明。
pub const USAGE: &str = "usage: meshline genesis --public <path> --secret <path> --peer <node-id> --address <multiaddr> [--address ...] [--force]";

/// 解析 `genesis` 之后的参数。
///
/// `--address` 可重复，至少一条；每条地址都必须以 `--peer` 那个身份结尾。bootstrap 条目把「这是
/// 谁」与「它的地址」分开存，不在仪式现场对上，写出去的构件就只有永远拨不通的条目——而这份构件
/// 恰恰是整个网络的冷启动入口。
///
/// # Errors
///
/// 参数缺失、`--peer` 不是合法的 ed25519 节点标识、或地址与身份对不上时，返回给人看的错误文本。
pub fn request(args: &[String]) -> Result<Request, String> {
    let mut public: Option<PathBuf> = None;
    let mut secret: Option<PathBuf> = None;
    let mut peer: Option<[u8; 32]> = None;
    let mut addresses: Vec<String> = Vec::new();
    let mut force = false;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].clone();
        index += 1;
        match flag.as_str() {
            "--public" => public = Some(PathBuf::from(value(args, &mut index, &flag)?)),
            "--secret" => secret = Some(PathBuf::from(value(args, &mut index, &flag)?)),
            "--peer" => peer = Some(node_id(&value(args, &mut index, &flag)?)?),
            "--address" => addresses.push(value(args, &mut index, &flag)?),
            "--force" => force = true,
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    let peer = peer.ok_or_else(|| format!("--peer <node-id> is required\n{USAGE}"))?;
    for address in &addresses {
        dialable(address, peer)?;
    }
    Ok(Request {
        public: public.ok_or_else(|| format!("--public <path> is required\n{USAGE}"))?,
        secret: secret.ok_or_else(|| format!("--secret <path> is required\n{USAGE}"))?,
        peer,
        addresses,
        issued_at: crate::node::now_ms() / 1000,
        force,
    })
}

fn value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let value = args
        .get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
    *index += 1;
    Ok(value)
}

/// 把 `--peer` 的十六进制解成 32 字节节点标识，并确认它是合法的 ed25519 公钥。
fn node_id(text: &str) -> Result<[u8; 32], String> {
    let bytes: [u8; 32] = crate::hex::decode(text)
        .map_err(|_| format!("--peer {text} is not hexadecimal"))?
        .try_into()
        .map_err(|_| format!("--peer {text} is not a 32-byte node id"))?;
    // 条目里的身份要能换回 libp2p 的 PeerId，否则拨号阶段永远对不上。
    peer_id_of(NodeId::from_bytes(bytes))
        .map_err(|_| format!("--peer {text} is not an ed25519 public key"))?;
    Ok(bytes)
}

/// 地址必须以该节点身份的 `/p2p/` 结尾：条目的身份与地址里的身份必须是同一个节点。
fn dialable(address: &str, peer: [u8; 32]) -> Result<(), String> {
    let parsed: Multiaddr = address
        .parse()
        .map_err(|_| format!("--address {address} is not a multiaddr"))?;
    let expected = peer_id_of(NodeId::from_bytes(peer))
        .map_err(|_| "--peer is not an ed25519 public key".to_owned())?;
    let named = parsed.iter().filter_map(|protocol| match protocol {
        Protocol::P2p(found) => Some(found),
        _ => None,
    });
    match named.last() {
        Some(found) if found == expected => Ok(()),
        _ => Err(format!(
            "--address {address} must end in /p2p/{expected}: a bootstrap entry whose address names another node is never dialled"
        )),
    }
}
