// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录的发布与解析。
//!
//! 发布前一律在本地验一遍签名与键归属：自己都不信自己的记录，别人更不会。解析时先看本地记录池，
//! 再按 [`LookupPolicy`] 走一跳代理，代理不可用才退到直接查询，并把实际路径写进结果——调用方永远
//! 知道这次查询有没有暴露自己的地址。

use std::time::Duration;

use meshline_internet::Publish;

use crate::DiscoveryError;
use crate::key::RecordKey;
use crate::node::Discovery;
use crate::privacy::{LookupPolicy, LookupRoute};
use crate::record::Record;

/// 一次解析的结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Resolution {
    /// 记录；`None` 表示确实没有（或者代理回答没有）。
    pub record: Option<Record>,
    /// 这次查询实际走的路径。
    pub route: LookupRoute,
}

impl Resolution {
    /// 是否解析到了记录。
    #[must_use]
    pub fn is_found(&self) -> bool {
        self.record.is_some()
    }
}

impl Discovery {
    /// 发布一条记录。
    ///
    /// # Errors
    ///
    /// 记录本身验不过、本地写入配额已用完，或 DHT 不可用时返回错误。
    pub async fn publish(&mut self, record: &Record, now: u64) -> Result<Publish, DiscoveryError> {
        record.verify(now)?;
        let signer = *record.signer();
        let kind = record.kind();
        if !self.quota().admit(&signer, kind, now) {
            return Err(DiscoveryError::QuotaExceeded { kind });
        }
        let body = record.encode()?;
        let ttl = Duration::from_secs(record.expires_at().saturating_sub(now).max(1));
        let budget = self.policy().budget;
        Ok(self
            .dht()
            .put(*record.key().as_bytes(), body, ttl, budget)
            .await?)
    }

    /// 按策略解析一条记录。
    ///
    /// # Errors
    ///
    /// 取回的字节不是合法记录、签名无效，或挂在别的键上时返回错误；DHT 不可用同样返回错误。
    pub async fn resolve(&self, key: RecordKey, now: u64) -> Result<Resolution, DiscoveryError> {
        self.resolve_with(key, now, self.policy()).await
    }

    /// 用一条显式策略解析（默认策略之外只应有两种情况：调试，以及本端还没有对端可代理）。
    ///
    /// # Errors
    ///
    /// 同 [`Discovery::resolve`]。
    pub async fn resolve_with(
        &self,
        key: RecordKey,
        now: u64,
        policy: LookupPolicy,
    ) -> Result<Resolution, DiscoveryError> {
        if let Some(record) = self.local_hit(key, now).await? {
            return Ok(Resolution {
                record: Some(record),
                route: LookupRoute::Local,
            });
        }
        if policy.proxy {
            for peer in self.dht().connected_peers() {
                match self
                    .dht()
                    .get_via(peer, *key.as_bytes(), policy.value_limit, policy.budget)
                    .await
                {
                    // 代理明确回答「没有」：这是一个可信的否定，不必再问别人。
                    Ok(None) => {
                        return Ok(Resolution {
                            record: None,
                            route: LookupRoute::Proxy { peer },
                        });
                    }
                    Ok(Some(found)) => {
                        return Ok(Resolution {
                            record: Some(accept(&found.value, key, now)?),
                            route: LookupRoute::Proxy { peer },
                        });
                    }
                    // 代理没能查成（超时、协议不通、它自己的查询失败）：换下一个代理，全部失败
                    // 之后才退回直接查询。一次失败的代理不能变成「这条记录不存在」。
                    Err(_) => continue,
                }
            }
        }
        if !policy.direct_fallback {
            return Ok(Resolution {
                record: None,
                route: LookupRoute::Direct,
            });
        }
        let found = self.dht().get(*key.as_bytes(), policy.budget).await?;
        let record = match found {
            Some(found) => Some(accept(&found.value, key, now)?),
            None => None,
        };
        Ok(Resolution {
            record,
            route: LookupRoute::Direct,
        })
    }

    /// 只查本地记录池。
    ///
    /// # Errors
    ///
    /// 本地记录池里的字节验不过时返回错误。
    pub async fn local_hit(
        &self,
        key: RecordKey,
        now: u64,
    ) -> Result<Option<Record>, DiscoveryError> {
        let Some(found) = self
            .dht()
            .local(*key.as_bytes(), self.policy().budget)
            .await?
        else {
            return Ok(None);
        };
        match accept(&found.value, key, now) {
            Ok(record) => Ok(Some(record)),
            Err(_) => Ok(None),
        }
    }
}

/// 校验取回的一条记录：结构、签名、有效期，以及它确实挂在这个键上。
fn accept(bytes: &[u8], key: RecordKey, now: u64) -> Result<Record, DiscoveryError> {
    let record = Record::decode(bytes)?;
    if record.key() != key {
        return Err(DiscoveryError::KeyMismatch {
            kind: record.kind(),
        });
    }
    record.verify(now)?;
    Ok(record)
}
