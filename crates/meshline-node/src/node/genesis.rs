//! 网络创世材料：整个网络共用同一份，不是每台节点各自填的东西。
//!
//! 同一网络的所有节点必须用同一份创世版本、同一组七把创世公钥校验同一条 bootstrap 版本链。把这份
//! 材料交给每个运营者往自己的配置里抄，就是把「网络事实」变成「每台机器的一次选择」：抄错一个字，
//! 那台节点就在悄悄信任另一个网络。所以默认值是**随二进制一起发布**的构件，`[network].genesis`
//! 只用来指向别的网络（测试网、私有部署）。
//!
//! 仓库里现在这份是**测试网**材料：七把密钥由 `tests` 里写明的测试种子确定性派生，公开、可复算，
//! 任何拿到仓库的人都能重算并用它伪造整个测试网——这正是它只能用于测试网的原因。生产创世密钥是
//! 托管决策（七把分持在不同运营者手上），还没拍板，所以这里不假装存在「那七把」。
//!
//! 构件格式见 [`Artifact`]：一份已签名的创世版本，加七把创世公钥。

use std::path::Path;

use meshline_discovery::bootstrap::{Chain, GenesisKeyring, Publication};
use serde::Deserialize;

use crate::error::NodeError;
use crate::hex;

/// 随二进制发布的构件。
const BUNDLED: &str = include_str!("../../assets/testnet-genesis.toml");

/// 一份创世构件：签好的创世版本，加七把创世公钥。
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    /// 构件标识，只用于人读。
    pub artifact: String,
    /// 这份材料是什么、能用来干什么。装配层把它原样打进日志。
    pub note: String,
    /// 创世版本（`Publication` 的线格式，十六进制）。
    pub publication: String,
    /// 七把创世公钥（十六进制）。
    pub genesis_keys: Vec<String>,
}

impl Artifact {
    /// 解成一条可用于校验的版本链。
    ///
    /// # Errors
    ///
    /// 十六进制不合法、版本解不开、密钥不是七把，或创世版本没有达到 4-of-7 门槛时返回错误。
    pub fn chain(&self) -> Result<Chain, NodeError> {
        let publication = Publication::decode(&hex::decode(&self.publication)?).map_err(|_| {
            NodeError::Malformed {
                what: "the genesis version does not decode",
            }
        })?;
        let keys = self
            .genesis_keys
            .iter()
            .map(|key| {
                let bytes = hex::decode(key)?;
                <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| NodeError::Malformed {
                    what: "a genesis key is not 32 bytes",
                })
            })
            .collect::<Result<Vec<[u8; 32]>, NodeError>>()?;
        let keyring = GenesisKeyring::new(keys).map_err(|_| NodeError::Malformed {
            what: "the genesis keyring is not seven distinct keys",
        })?;
        Chain::genesis(publication, keyring).map_err(|_| NodeError::Malformed {
            what: "the genesis version is not signed by enough of the genesis keys",
        })
    }
}

fn parse(text: &str) -> Result<Artifact, NodeError> {
    toml::from_str(text).map_err(|_| NodeError::Malformed {
        what: "the genesis artifact is not valid TOML for its schema",
    })
}

/// 读出这份网络用的创世构件：`path` 给了就读那个文件，否则用随二进制发布的那份。
///
/// # Errors
///
/// 文件读不出来、TOML 解析失败，或构件本身校验不过时返回错误。
pub fn artifact(path: Option<&Path>) -> Result<Artifact, NodeError> {
    match path {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|_| NodeError::Malformed {
                what: "network.genesis cannot be read",
            })?;
            Ok(parse(&text)?)
        }
        None => Ok(parse(BUNDLED)?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshline_discovery::Key;
    use meshline_discovery::bootstrap::{BootstrapEntry, GENESIS_KEY_COUNT};

    /// 测试网创世版本的固定签发时间（2100-01-01 UTC）。
    ///
    /// 固定值让构件可复算：条目超过 180 天没有重签就会被剔除，所以取一个远在未来的时间，测试网构件
    /// 不因为日子过去而失效。
    const TESTNET_ISSUED_AT: u64 = 4_102_444_800;

    /// 测试网七把种子：ASCII `A` 到 `G` 各重复到 32 字节。
    ///
    /// 公开且刻意平凡：任何人读源码都能复算出这七把私钥。生产创世密钥不是这样得来的。
    fn testnet_seeds() -> [[u8; 32]; GENESIS_KEY_COUNT] {
        let letters = *b"ABCDEFG";
        std::array::from_fn(|index| [letters[index]; 32])
    }

    fn rebuild() -> String {
        let keys: Vec<Key> = testnet_seeds().iter().map(Key::from_seed).collect();
        let entry = BootstrapEntry::new(
            [0x42; 32],
            vec!["/dns4/bootstrap.testnet.meshline.invalid/tcp/4001".to_string()],
            TESTNET_ISSUED_AT,
            keys[0].public(),
        )
        .expect("a testnet entry");
        let publication = Publication::new(1, [0; 32], vec![entry], TESTNET_ISSUED_AT)
            .expect("a genesis version")
            .seal(&keys.iter().collect::<Vec<_>>())
            .expect("signed by the seven test keys");
        let keys_hex: Vec<String> = keys.iter().map(|key| hex::encode(&key.public())).collect();
        format!(
            "artifact = \"meshline-testnet-genesis\"\n\
note = \"{}\"\n\
publication = \"{}\"\n\
genesis_keys = [{}]\n",
            NOTE,
            hex::encode(&publication.encode().expect("encode")),
            keys_hex
                .iter()
                .map(|key| format!("\"{key}\""))
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    const NOTE: &str = "testnet only: the seven genesis keys come from the documented test seeds in crates/meshline-node/src/node/genesis.rs, so anyone with this repository can forge them. Production genesis keys await the custody decision; never treat this file as production material.";

    /// 重新生成构件：`MESHLINE_WRITE_GENESIS=1 cargo test -p meshline-node regenerate -- --ignored`。
    #[test]
    #[ignore = "regenerates the bundled artifact; run it by hand after changing the test seeds"]
    fn regenerate_the_bundled_artifact() {
        if std::env::var("MESHLINE_WRITE_GENESIS").is_ok() {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets/testnet-genesis.toml");
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("the assets dir");
            std::fs::write(&path, rebuild()).expect("write the artifact");
        }
    }

    #[test]
    fn the_bundled_artifact_matches_its_documented_seeds() {
        assert_eq!(
            rebuild(),
            BUNDLED,
            "regenerate assets/testnet-genesis.toml from the documented test seeds"
        );
    }

    #[test]
    fn the_bundled_artifact_validates_into_a_chain() {
        let artifact = artifact(None).expect("the bundled artifact loads");
        let chain = artifact.chain().expect("it validates");
        assert_eq!(chain.anchor().version(), 1);
        assert!(!chain.latest().entries().is_empty());
    }

    #[test]
    fn a_tampered_artifact_is_refused() {
        let mut artifact: Artifact = parse(BUNDLED).expect("parse");
        let mut bytes = hex::decode(&artifact.publication).expect("hex");
        bytes[10] ^= 0xff;
        artifact.publication = hex::encode(&bytes);
        assert!(artifact.chain().is_err(), "a corrupted version is refused");
    }
}
