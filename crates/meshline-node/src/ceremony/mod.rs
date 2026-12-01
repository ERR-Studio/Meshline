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
mod public;
mod secret;

use std::path::PathBuf;

use meshline_discovery::Key;
use meshline_discovery::bootstrap::{BootstrapEntry, GENESIS_KEY_COUNT, Publication};

use crate::hex;
use crate::node::genesis::Artifact;

pub use cli::USAGE;
pub use secret::SECRET_WARNING;

use public::{ARTIFACT_LABEL, ARTIFACT_NOTE};

/// 一次仪式的输入。
pub struct Request {
    /// 公开网络参数构件的落点。
    pub public: PathBuf,
    /// 七把创世私钥的落点（0600，拒绝覆盖）。
    pub secret: PathBuf,
    /// 第一个 bootstrap 节点的身份（节点标识，32 字节）。
    pub peer: [u8; 32],
    /// 它的多地址；每条都必须以该身份结尾。
    pub addresses: Vec<String>,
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

impl Created {
    /// 公开构件里的 `note`，命令行把它打出来，让人知道这次写的是什么材料。
    #[must_use]
    pub const fn note(&self) -> &'static str {
        ARTIFACT_NOTE
    }
}

/// 跑一次仪式：生成七把密钥、签发创世版本、写公开构件与私钥文件。
///
/// 写盘顺序是有意的：先写公开构件，再写私钥文件。私钥文件的「拒绝覆盖」检查在**写任何东西之前**
/// 做，所以一次被拒绝的仪式不留半份材料；公开构件万一写坏可以重跑，私钥文件则只该写一次。
///
/// 创世版本带**一条** bootstrap 条目：`request.peer` 与它的地址，运营者取第一把创世公钥。这和
/// ADR-0012 的启动形态一致——列表 v1 只需要指向第一个可达节点，其余条目靠后续版本补充。
///
/// # Errors
///
/// 没有地址、私钥文件已存在且没有 `force`、随机源不可用、编码或写盘失败时返回错误。
/// 构件也会在写出前按节点的读法自检一遍，自检失败同样是错误。
pub fn create(request: &Request) -> Result<Created, CeremonyError> {
    if request.addresses.is_empty() {
        return Err(CeremonyError::NoAddress);
    }
    secret::guard(&request.secret, request.force)?;

    let mut seeds = Vec::with_capacity(GENESIS_KEY_COUNT);
    for _ in 0..GENESIS_KEY_COUNT {
        seeds.push(secret::random_seed()?);
    }
    let keys: Vec<Key> = seeds.iter().map(Key::from_seed).collect();
    let entry = BootstrapEntry::new(
        request.peer,
        request.addresses.clone(),
        request.issued_at,
        keys[0].public(),
    )?;
    let publication = Publication::new(1, [0_u8; 32], vec![entry], request.issued_at)?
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

    public::write(
        &request.public,
        "the public genesis artifact",
        public::render(&artifact),
    )?;
    secret::write(
        &request.secret,
        &seeds,
        &artifact.genesis_keys,
        request.issued_at,
    )?;
    Ok(Created {
        public: request.public.clone(),
        secret: request.secret.clone(),
        genesis_keys: artifact.genesis_keys,
    })
}

/// 仪式失败的原因。每一条都点名是哪一半材料出了问题。
#[derive(Debug, thiserror::Error)]
pub enum CeremonyError {
    /// 一份没有条目的版本不是列表，所以仪式至少要一个 bootstrap 地址。
    #[error(
        "a genesis needs at least one --address: a version with no entries is not a bootstrap list"
    )]
    NoAddress,
    /// 私钥文件已经存在：覆盖它就是销毁这个网络的根信任。
    #[error(
        "the secret file {path} already exists; refusing to overwrite the network's root of trust without --force"
    )]
    SecretExists {
        /// 已经存在的路径。
        path: String,
    },
    /// 操作系统随机源不可用。
    #[error("the operating system random source is unavailable")]
    Randomness,
    /// 创世版本拼不起来。
    #[error("cannot assemble the genesis version: {0}")]
    Malformed(#[from] meshline_discovery::DiscoveryError),
    /// 刚拼好的构件按节点的读法解不开（出现时说明编码与校验对不上）。
    #[error("the genesis artifact this ceremony just built does not verify: {0}")]
    Unverified(#[from] crate::NodeError),
    /// 写盘失败。
    #[error("cannot write {what} at {path}: {source}")]
    Io {
        /// 正在写的哪一半材料。
        what: &'static str,
        /// 目标路径。
        path: String,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
}
