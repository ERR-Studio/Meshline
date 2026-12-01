// SPDX-License-Identifier: GPL-3.0-or-later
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

/// 校验一份构件，并把「现在还有没有活条目」算进结论。
///
/// 启动可以接受空列表：条目过了 180 天就不再参与入网，但节点照样启动（`C-DISC-3`）。`check-config`
/// 的语义不同——它回答的是「这份材料今天还能用吗」，一份所有条目都过期的构件对它来说是失败的，因为
/// 从它启动的节点将拿不到任何 bootstrap 条目。
///
/// # Errors
///
/// 文件读不出来、解析失败、门限不足，或 `now` 这一刻已经没有活条目时返回错误。
pub fn checked(path: Option<&Path>, now: u64) -> Result<Chain, NodeError> {
    let chain = artifact(path)?.chain()?;
    if chain.entries(now).is_empty() {
        let newest = chain
            .latest()
            .entries()
            .iter()
            .map(|entry| entry.added_at())
            .max()
            .unwrap_or_else(|| chain.latest().issued_at());
        return Err(NodeError::StaleGenesis {
            issued_at: newest,
            age_days: now.saturating_sub(newest) / 86_400,
        });
    }
    Ok(chain)
}

#[cfg(test)]
mod tests;
