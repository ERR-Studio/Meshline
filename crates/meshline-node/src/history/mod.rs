// SPDX-License-Identifier: GPL-3.0-or-later
//! 消息历史落盘：每个会话一份只追加的日志，读的时候用游标分页。
//!
//! 落盘位置在 `node.data_dir` 的 `history/` 下（没有 `data_dir` 时与密钥文件同目录），一个会话一个
//! 文件，文件名是 [`ConversationRef::key`]。机内结构：
//!
//! ```text
//! <root>/direct-<hex32>.log     私聊：对端身份
//! <root>/group-<hex32>.log      群组：群标识
//! <root>/channel-<hex32>.log    Channel：频道标识
//! ```
//!
//! 每条记录是一段 `[u32 长度][记录]` 的帧，追加写并 fsync；顺序读回就是写入顺序。**软删除不改旧
//! 记录**：它追加一条 [`Record::Hide`]，列表里不再出现，而消息本体留在文件里。
//!
//! 边界：这里存的是**本端可见的历史**（端侧明文），不是存储服务的密文分片——需要跨设备存放或取回的
//! 大对象仍然走 `crate::storage`。规格「消息状态机」把状态交给客户端在本地维护，这条日志就是那份本地
//! 记录：它不参与端到端加密的分片与分布。
//!
//! 有界：每个会话最多保留 [`MAX_RECORDS_PER_CONVERSATION`] 条消息。超出之后重写文件，丢掉最旧
//! 的那几条（连同它们的状态与隐藏记录），新记录照常追加。这是**淘汰策略**，不是加密，也不是
//! 跨设备同步——见 `docs/PROJECT-CONSTRAINTS.md` 与线程报告里写明的未做项。

mod compact;
mod log;
mod read;
mod record;
mod types;
mod view;
mod write;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::conversation::ConversationRef;
use crate::error::NodeError;
use crate::vault::Vault;

pub use record::{Direction, Record};
pub use types::{Draft, Entry, Page};

/// 每个会话保留多少条消息。超出之后最旧的那几条被淘汰；这是本期的保留策略。
pub const MAX_RECORDS_PER_CONVERSATION: usize = 2_000;

/// 一次分页默认返回多少条。
pub const DEFAULT_PAGE: usize = 50;

/// 一次分页最多返回多少条：调用方给的数字再大也按它截断。
pub const MAX_PAGE: usize = 200;

/// 一个会话的日志在内存里的样子。
#[derive(Default)]
pub(super) struct Log {
    pub(super) records: Vec<Record>,
    pub(super) next_seq: u64,
    /// 最后一条记录写进了文件，但那次 fsync（或目录 fsync）失败了。
    ///
    /// 这条记录留在 `records` 里是为了「同一句话不记成两条」，但它**不能**满足按编号幂等的检查：
    /// 那样重试会直接从内存里回一个成功，而盘上那条还在页缓存里——回出去的确认就是假的。带这个
    /// 标记时，下一次追加走一次整份重写（原子发布），把它连同目录项真正落盘。
    pub(super) unsynced: bool,
}

/// 落盘的历史。
///
/// 每一份日志都以 [`Vault`] 的设备密钥封盘：文件头之后一条记录一份密文。
pub struct History {
    vault: Vault,
    root: PathBuf,
    logs: Mutex<BTreeMap<String, Log>>,
}

impl History {
    /// 打开（必要时新建）历史目录。
    ///
    /// # Errors
    ///
    /// 目录建不起来或它的目录项落不下去时返回错误：节点不在「历史看起来在存」的状态下运行。
    pub fn open(vault: Vault, root: PathBuf) -> Result<Self, NodeError> {
        if !root.is_dir() {
            std::fs::create_dir_all(&root).map_err(|source| NodeError::Io {
                what: "creating the history directory",
                source,
            })?;
        }
        // 升级之后第一次启动：目录里还是明文的日志先就地封盘。失败即停——不带着半份明文历史起节点。
        for entry in std::fs::read_dir(&root)
            .map_err(|source| NodeError::Io {
                what: "listing the history directory",
                source,
            })?
            .flatten()
        {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == "log") {
                log::migrate(vault.key(), &path)?;
            }
        }
        Ok(Self {
            vault,
            root,
            logs: Mutex::new(BTreeMap::new()),
        })
    }

    /// 历史目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 一个会话的日志文件路径。测试与诊断用它核对盘上的布局。
    #[must_use]
    pub fn path_of(&self, conversation: ConversationRef) -> PathBuf {
        self.root.join(format!("{}.log", conversation.key()))
    }

    fn with_log<T>(
        &self,
        conversation: ConversationRef,
        work: impl FnOnce(&Self, &str, &mut Log) -> Result<T, NodeError>,
    ) -> Result<T, NodeError> {
        let key = conversation.key();
        let mut logs = self.logs.lock().map_err(|_| NodeError::Malformed {
            what: "the history lock was poisoned by a panic",
        })?;
        if !logs.contains_key(&key) {
            let (records, torn) = log::load(self.vault.key(), &self.path_of(conversation))?;
            if torn > 0 {
                eprintln!(
                    "meshline node: dropped {torn} bytes of a torn tail from {}",
                    self.path_of(conversation).display()
                );
            }
            // 序号从 1 开始：0 留给「从头取」（`after` 为空）。
            let next_seq = records
                .iter()
                .map(Record::seq)
                .max()
                .map_or(1, |seq| seq + 1);
            logs.insert(
                key.clone(),
                Log {
                    records,
                    next_seq,
                    unsynced: false,
                },
            );
        }
        let log = logs.get_mut(&key).ok_or(NodeError::Malformed {
            what: "the history log disappeared from under its own lock",
        })?;
        work(self, &key, log)
    }
}
