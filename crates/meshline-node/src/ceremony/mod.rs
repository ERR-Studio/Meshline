// SPDX-License-Identifier: GPL-3.0-or-later
//! 创世仪式（ADR-0012 第 5 节）：生成七把创世密钥、签发创世版本、写两份文件。
//!
//! 入口是 `meshline genesis`，但实现留在库里：二进制只把参数与输出接上，仪式本身可以被测试直接
//! 调用。产物分两份，分工是硬的：
//!
//! - **公开构件**：七把公钥加一份已签名的创世版本，形状与随二进制发布的
//!   `assets/testnet-genesis.toml` 完全一致，节点靠它启动（`[network].genesis` 指向它）。它不含
//!   任何秘密，可以随便复制。
//! - **私钥文件**：七把私钥的种子，权限 0600，只在仪式现场写一次；**节点运行期永远不读它**。
//!   它是这个网络的根信任，所以仪式文档要求它离线、异地两份保存。
//!
//! 七把钥匙现在由同一个人保管（ADR-0012 §5，raiot 2026-12-01 拍板）。4-of-7 的签名门槛一个字都
//! 没改：单保管人只是「现在一个人能凑齐四把签名」，等钥匙分到不同持有者手上的那天，同一个门槛
//! 就地成为分布式门槛。

pub mod cli;
mod error;
mod paths;
mod public;
mod secret;

use std::fs;
use std::path::PathBuf;

use meshline_discovery::Key;
use meshline_discovery::bootstrap::{BootstrapEntry, GENESIS_KEY_COUNT, Publication};

use crate::hex;
use crate::node::genesis::Artifact;

pub use cli::USAGE;
pub use error::CeremonyError;
pub use secret::SECRET_WARNING;

use paths::{prepare_parents, refuse_directory, refuse_readonly, refuse_symlink, same_destination};

use public::{ARTIFACT_LABEL, ARTIFACT_NOTE};

/// 创世列表至少要有几条条目。
///
/// 这不是随便挑的数。`Chain::offer` 的预算按 `anchor` 的条目数算：`drift × 3 > anchor_len` 就要求
/// 升级门槛。锚点只有一条时预算为零，任何增删都越界，而升级门槛又要求当前列表里三个不同运营者的
/// 签名——一条条目的列表永远凑不出三个。于是列表会被钉死在 v1：`4-of-7` 明明够用，却一个条目都加
/// 不进去。
///
/// 三条给出**一条**增量：锚点不变时一次常规更新最多改动一条条目，第二次就要升级门槛（6-of-7 加三个
/// 运营者签名），而那一步把锚点前移、再给出一条余量。三个不同运营者也就在第一天可达。
pub const MIN_ENTRIES: usize = 3;

/// 一个 bootstrap 节点：身份加它的多地址。
#[derive(Clone, Debug)]
pub struct Entry {
    /// 节点标识（ed25519 公钥的 32 字节）。
    pub peer: [u8; 32],
    /// 它的多地址，每条都以同一个 `/p2p/` 结尾。
    pub addresses: Vec<String>,
}

/// 一次仪式的输入。
pub struct Request {
    /// 公开网络参数构件的落点。
    pub public: PathBuf,
    /// 七把创世私钥的落点（0600，拒绝覆盖）。
    pub secret: PathBuf,
    /// 创世列表的初始条目。
    pub entries: Vec<Entry>,
    /// 创世版本的签发时间（Unix 秒），同时是条目的入列时间。
    pub issued_at: u64,
    /// 私钥文件已存在时是否覆盖。
    pub force: bool,
}

/// 一次仪式的产物。
#[derive(Clone, Debug)]
pub struct Created {
    /// 公开网络参数构件。
    pub public: PathBuf,
    /// 七把创世私钥的种子。
    pub secret: PathBuf,
    /// 七把创世公钥（十六进制），与公开构件里的一致。
    pub genesis_keys: Vec<String>,
}

/// 跑一次仪式：生成七把密钥、签发创世版本、写公开构件与私钥文件。
///
/// 写盘顺序是有意的：**先把公开构件暂存到目标旁边，再写私钥文件，最后把构件原子落位**。
///
/// 两个落点的全部检查（拒绝覆盖、拒绝链接、拒绝目录、拒绝只读、拒绝同一路径或同一 inode）都在写任何
/// 东西之前做完，暂存让一个写不出去的 `--public`（目录、只读文件、不可写的目录）在私钥落盘之前就失败。
///
/// 唯一剩下的失败窗口是「私钥已落盘、构件还没落位」时目录消失或权限中途改变。那时不要从私钥文件
/// 「恢复」——**私钥文件重建不出公开构件**：构件签的是 bootstrap 条目（对端标识与地址），那些只在命令
/// 参数里，私钥文件里没有，也没有任何代码会拿它去重新签发。正确动作是带着 `--force` 重跑（旧钥匙环
/// 此时只存在于这次失败的文件里，重跑等于换一个新的），或者先确认没有构件发布出去、再手工删掉那份
/// 私钥文件后按原样重跑。
///
/// 条目按顺序各取一把创世公钥当运营者（第 i 条取第 i 把，超过七条循环），于是初始列表天然带着
/// [`MIN_ENTRIES`] 个不同运营者，`Chain::offer` 的两条路径从一开始就都是通的。
///
/// # Errors
///
/// 条目少于 [`MIN_ENTRIES`]、两份路径指向同一个文件、私钥文件已存在且没有 `force`、随机源不可用、
/// 编码或写盘失败时返回错误。构件也会在写出前按节点的读法自检一遍，自检失败同样是错误。
pub fn create(request: &Request) -> Result<Created, CeremonyError> {
    if request.entries.len() < MIN_ENTRIES {
        return Err(CeremonyError::TooFewEntries { min: MIN_ENTRIES });
    }
    prepare_parents(&request.public, &request.secret)?;
    refuse_symlink(&request.public, "the public artifact")?;
    refuse_symlink(&request.secret, "the secret file")?;
    refuse_directory(&request.public, "the public artifact")?;
    refuse_directory(&request.secret, "the secret file")?;
    refuse_readonly(&request.public, "the public artifact")?;
    if same_destination(&request.public, &request.secret) {
        return Err(CeremonyError::SameDestination {
            path: request.public.display().to_string(),
        });
    }
    secret::guard(&request.secret, request.force)?;

    let mut seeds = Vec::with_capacity(GENESIS_KEY_COUNT);
    for _ in 0..GENESIS_KEY_COUNT {
        seeds.push(secret::random_seed()?);
    }
    let keys: Vec<Key> = seeds.iter().map(Key::from_seed).collect();
    let mut entries = Vec::with_capacity(request.entries.len());
    for (index, entry) in request.entries.iter().enumerate() {
        entries.push(BootstrapEntry::new(
            entry.peer,
            entry.addresses.clone(),
            request.issued_at,
            keys[index % GENESIS_KEY_COUNT].public(),
        )?);
    }
    let publication = Publication::new(1, [0_u8; 32], entries, request.issued_at)?
        .seal(&keys.iter().collect::<Vec<_>>())?;
    let artifact = Artifact {
        artifact: ARTIFACT_LABEL.to_owned(),
        note: ARTIFACT_NOTE.to_owned(),
        publication: hex::encode(&publication.encode()?),
        genesis_keys: keys.iter().map(|key| hex::encode(&key.public())).collect(),
    };
    // 自检：把刚拼好的构件按节点的读法解一遍。一份节点用不了的构件不该被写出去，也不该等到第一次
    // 启动才发现。
    artifact.chain()?;

    let staged = public::stage(&request.public, public::render(&artifact))?;
    if let Err(error) = secret::write(
        &request.secret,
        &seeds,
        &artifact.genesis_keys,
        request.issued_at,
        request.force,
    ) {
        let _ = fs::remove_file(&staged);
        return Err(error);
    }
    public::publish(&staged, &request.public, &request.secret)?;
    Ok(Created {
        public: request.public.clone(),
        secret: request.secret.clone(),
        genesis_keys: artifact.genesis_keys,
    })
}
