// SPDX-License-Identifier: GPL-3.0-or-later
//! `meshline genesis` 的参数：两份输出路径与至少三个 bootstrap 条目。
//!
//! 参数解析放在库里而不是二进制里，理由和配置解析一样：二进制只该负责把参数接上，能被直接调用的
//! 函数才能被测试。这里只做语法与一致性检查，不碰密码学。

use std::path::PathBuf;

use libp2p::Multiaddr;
use libp2p::multiaddr::Protocol;
use meshline_core::NodeId;
use meshline_internet::identity::peer_id_of;

use super::{Entry, MIN_ENTRIES, Request};

/// `genesis` 子命令自己的用法说明。
pub const USAGE: &str = "usage: meshline genesis --public <path> --secret <path> --entry <node-id>@<multiaddr> [--entry ...] [--force]";

/// 解析 `genesis` 之后的参数。
///
/// `--entry <node-id>@<multiaddr>` 可重复，至少三条：条目太少时锚点的 1/3 预算为零，列表再也改不动
/// （见 [`super::create`]）。同一个节点出现多次就合并成一条带多个地址的条目；每条地址都必须以它自己
/// 那个身份结尾——bootstrap 条目把「这是谁」与「它的地址」分开存，在这里对不上，写出去的构件就只有
/// 永远拨不通的条目，而这份构件恰恰是整个网络的冷启动入口。
///
/// # Errors
///
/// 参数缺失、`--peer` 不是合法的 ed25519 节点标识、地址与身份对不上、或公开构件与私钥文件是同一个
/// 路径时，返回给人看的错误文本。
pub fn request(args: &[String]) -> Result<Request, String> {
    let mut public: Option<PathBuf> = None;
    let mut secret: Option<PathBuf> = None;
    let mut entries: Vec<Entry> = Vec::new();
    let mut force = false;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].clone();
        index += 1;
        match flag.as_str() {
            "--public" => public = Some(PathBuf::from(value(args, &mut index, &flag)?)),
            "--secret" => secret = Some(PathBuf::from(value(args, &mut index, &flag)?)),
            "--entry" => push(&mut entries, &value(args, &mut index, &flag)?)?,
            "--force" => force = true,
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    if entries.len() < MIN_ENTRIES {
        return Err(format!(
            "a genesis needs at least {MIN_ENTRIES} --entry values (one per bootstrap node): a shorter anchor leaves no room under the one-third drift budget\n{USAGE}"
        ));
    }
    let public = public.ok_or_else(|| format!("--public <path> is required\n{USAGE}"))?;
    let secret = secret.ok_or_else(|| format!("--secret <path> is required\n{USAGE}"))?;
    if super::same_destination(&public, &secret) {
        return Err(
            "--public and --secret point at the same file: the secret would overwrite the artifact"
                .to_owned(),
        );
    }
    Ok(Request {
        public,
        secret,
        entries,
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

/// 把一条 `--entry <node-id>@<multiaddr>` 放进条目表，同一个节点合并成一条。
fn push(entries: &mut Vec<Entry>, text: &str) -> Result<(), String> {
    let (id, address) = text
        .split_once('@')
        .ok_or_else(|| format!("--entry {text} must be <node-id>@<multiaddr>"))?;
    let peer = node_id(id)?;
    dialable(address, peer)?;
    match entries.iter_mut().find(|entry| entry.peer == peer) {
        Some(entry) => entry.addresses.push(address.to_owned()),
        None => entries.push(Entry {
            peer,
            addresses: vec![address.to_owned()],
        }),
    }
    Ok(())
}

/// 把节点标识的十六进制解成 32 字节，并确认它是合法的 ed25519 公钥。
fn node_id(text: &str) -> Result<[u8; 32], String> {
    let bytes: [u8; 32] = crate::hex::decode(text)
        .map_err(|_| format!("--entry node id {text} is not hexadecimal"))?
        .try_into()
        .map_err(|_| format!("--entry node id {text} is not 32 bytes"))?;
    // 条目里的身份要能换回 libp2p 的 PeerId，否则拨号阶段永远对不上。
    peer_id_of(NodeId::from_bytes(bytes))
        .map_err(|_| format!("--entry node id {text} is not an ed25519 public key"))?;
    Ok(bytes)
}

/// 地址必须以该节点身份的 `/p2p/` 结尾：条目的身份与地址里的身份必须是同一个节点。
fn dialable(address: &str, peer: [u8; 32]) -> Result<(), String> {
    let parsed: Multiaddr = address
        .parse()
        .map_err(|_| format!("--entry address {address} is not a multiaddr"))?;
    let expected = peer_id_of(NodeId::from_bytes(peer))
        .map_err(|_| "--entry node id is not an ed25519 public key".to_owned())?;
    let named = parsed.iter().filter_map(|protocol| match protocol {
        Protocol::P2p(found) => Some(found),
        _ => None,
    });
    match named.last() {
        Some(found) if found == expected => Ok(()),
        _ => Err(format!(
            "--entry address {address} must end in /p2p/{expected}: a bootstrap entry whose address names another node is never dialled"
        )),
    }
}
