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
//! 有界：每个会话最多保留 [`MAX_RECORDS_PER_CONVERSATION`] 条消息。超出之后重写文件，丢掉最旧
//! 的那几条（连同它们的状态与隐藏记录），新记录照常追加。这是**淘汰策略**，不是加密，也不是
//! 跨设备同步——见 `docs/PROJECT-CONSTRAINTS.md` 与线程报告里写明的未做项。

mod log;
mod record;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use meshline_core::{IdentityId, MessageId};
use meshline_message::MessageState;

use crate::conversation::ConversationRef;
use crate::error::NodeError;

pub use record::{Direction, Record};

/// 每个会话保留多少条消息。超出之后最旧的那几条被淘汰；这是本期的保留策略。
pub const MAX_RECORDS_PER_CONVERSATION: usize = 2_000;

/// 一次分页默认返回多少条。
pub const DEFAULT_PAGE: usize = 50;

/// 一次分页最多返回多少条：调用方给的数字再大也按它截断。
pub const MAX_PAGE: usize = 200;

/// 要写进历史的一条消息。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Draft {
    /// 消息编号。
    pub id: MessageId,
    /// 本端发出的还是收到的。
    pub direction: Direction,
    /// 发送方身份。
    pub sender: IdentityId,
    /// 创建时间（毫秒）。
    pub sent_at_ms: u64,
    /// 写入时的状态。
    pub state: MessageState,
    /// 正文。
    pub body: Vec<u8>,
}

/// 历史里的一条可见消息。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    /// 游标：本文件内的单调序号，分页用它。
    pub seq: u64,
    /// 消息编号。
    pub id: MessageId,
    /// 本端发出的还是收到的。
    pub direction: Direction,
    /// 发送方身份。
    pub sender: IdentityId,
    /// 创建时间（毫秒）。
    pub sent_at_ms: u64,
    /// 当前状态（以最后一条状态记录为准）。
    pub state: MessageState,
    /// 正文。
    pub body: Vec<u8>,
}

/// 一页历史。`next` 非空说明还有更晚的记录，把它当 `after` 传回来就是下一页。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Page {
    /// 这一页的消息，按写入顺序由旧到新。
    pub entries: Vec<Entry>,
    /// 下一页的游标。
    pub next: Option<u64>,
}

/// 一个会话的日志在内存里的样子。
#[derive(Default)]
struct Log {
    records: Vec<Record>,
    next_seq: u64,
}

/// 落盘的历史。
pub struct History {
    root: PathBuf,
    logs: Mutex<BTreeMap<String, Log>>,
}

impl History {
    /// 打开（必要时新建）历史目录。
    ///
    /// # Errors
    ///
    /// 目录建不起来或它的目录项落不下去时返回错误：节点不在「历史看起来在存」的状态下运行。
    pub fn open(root: PathBuf) -> Result<Self, NodeError> {
        if !root.is_dir() {
            std::fs::create_dir_all(&root).map_err(|source| NodeError::Io {
                what: "creating the history directory",
                source,
            })?;
        }
        Ok(Self {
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

    /// 追加一条消息，返回它的游标。
    ///
    /// # Errors
    ///
    /// 日志读不出来、写不进去或淘汰重写失败时返回错误。
    pub fn append(&self, conversation: ConversationRef, draft: Draft) -> Result<u64, NodeError> {
        self.with_log(conversation, |history, key, log| {
            let seq = log.next_seq;
            let record = Record::Message {
                seq,
                id: draft.id,
                direction: draft.direction,
                sender: draft.sender,
                sent_at_ms: draft.sent_at_ms,
                state: draft.state,
                body: draft.body,
            };
            log::append(&history.path_of(conversation), &record)?;
            log.records.push(record);
            log.next_seq = seq + 1;
            history.enforce_cap(key, log)?;
            Ok(seq)
        })
    }

    /// 记一次状态推进。状态推进也追加记录，旧记录不改。
    ///
    /// # Errors
    ///
    /// 日志写不进去时返回错误。
    pub fn record_state(
        &self,
        conversation: ConversationRef,
        id: MessageId,
        state: MessageState,
    ) -> Result<(), NodeError> {
        self.with_log(conversation, |history, _, log| {
            let known = log.records.iter().any(|record| match record {
                Record::Message { id: known, .. } => *known == id,
                Record::Hide { .. } | Record::State { .. } => false,
            });
            if !known {
                return Ok(());
            }
            let record = Record::State {
                seq: log.next_seq,
                id,
                state,
            };
            log::append(&history.path_of(conversation), &record)?;
            log.records.push(record);
            log.next_seq += 1;
            Ok(())
        })
    }

    /// 软删除：本端不再展示这条消息，记录留在盘上。
    ///
    /// 返回是否真的隐藏了（已经隐藏过或本端没有这条消息时为 `false`）。
    ///
    /// # Errors
    ///
    /// 日志写不进去时返回错误。
    pub fn hide(&self, conversation: ConversationRef, id: MessageId) -> Result<bool, NodeError> {
        self.with_log(conversation, |history, _, log| {
            let hidden = log.records.iter().any(|record| match record {
                Record::Hide { id: hidden, .. } => *hidden == id,
                Record::Message { .. } | Record::State { .. } => false,
            });
            let known = log.records.iter().any(|record| match record {
                Record::Message { id: known, .. } => *known == id,
                Record::Hide { .. } | Record::State { .. } => false,
            });
            if hidden || !known {
                return Ok(false);
            }
            let record = Record::Hide {
                seq: log.next_seq,
                id,
            };
            log::append(&history.path_of(conversation), &record)?;
            log.records.push(record);
            log.next_seq += 1;
            Ok(true)
        })
    }

    /// 一页历史：只返回游标之后的、未被软删除的消息，由旧到新。
    ///
    /// # Errors
    ///
    /// 日志读不出来或盘上的记录损坏时返回错误；损坏的日志不静默截断。
    pub fn page(
        &self,
        conversation: ConversationRef,
        after: Option<u64>,
        limit: usize,
    ) -> Result<Page, NodeError> {
        let limit = limit.clamp(1, MAX_PAGE);
        self.with_log(conversation, |_, _, log| {
            let visible = visible(log);
            let start = visible.partition_point(|entry| entry.seq <= after.unwrap_or(0));
            let end = start.saturating_add(limit).min(visible.len());
            let slice = visible.get(start..end).unwrap_or_default().to_vec();
            let next = (end < visible.len())
                .then(|| slice.last().map(|entry| entry.seq))
                .flatten();
            Ok(Page {
                entries: slice,
                next,
            })
        })
    }

    /// 一个会话里可见消息的条数。
    ///
    /// # Errors
    ///
    /// 日志读不出来时返回错误。
    pub fn len(&self, conversation: ConversationRef) -> Result<usize, NodeError> {
        self.with_log(conversation, |_, _, log| Ok(visible(log).len()))
    }

    /// 一次会话里最后一条可见消息的时间。
    ///
    /// # Errors
    ///
    /// 日志读不出来时返回错误。
    pub fn last_at(&self, conversation: ConversationRef) -> Result<Option<u64>, NodeError> {
        self.with_log(conversation, |_, _, log| {
            Ok(visible(log).last().map(|entry| entry.sent_at_ms))
        })
    }

    /// 盘上这个会话的记录条数（含被隐藏的与被淘汰前的状态记录）。测试用它核对「记录还在」。
    ///
    /// # Errors
    ///
    /// 日志读不出来时返回错误。
    pub fn raw_records(&self, conversation: ConversationRef) -> Result<usize, NodeError> {
        self.with_log(conversation, |_, _, log| Ok(log.records.len()))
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
            let (records, torn) = log::load(&self.path_of(conversation))?;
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
            logs.insert(key.clone(), Log { records, next_seq });
        }
        let log = logs.get_mut(&key).ok_or(NodeError::Malformed {
            what: "the history log disappeared from under its own lock",
        })?;
        work(self, &key, log)
    }

    /// 淘汰最旧的消息，把文件重写成保留下来的那一段。
    fn enforce_cap(&self, key: &str, log: &mut Log) -> Result<(), NodeError> {
        let total = log
            .records
            .iter()
            .filter(|record| matches!(record, Record::Message { .. }))
            .count();
        let excess = total.saturating_sub(MAX_RECORDS_PER_CONVERSATION);
        if excess == 0 {
            return Ok(());
        }
        let mut seen = 0_usize;
        let mut survivors = BTreeSet::new();
        for record in &log.records {
            if let Record::Message { id, .. } = record {
                if seen >= excess {
                    survivors.insert(*id);
                }
                seen += 1;
            }
        }
        let kept: Vec<Record> = log
            .records
            .iter()
            .filter(|record| match record {
                Record::Message { id, .. } | Record::Hide { id, .. } | Record::State { id, .. } => {
                    survivors.contains(id)
                }
            })
            .cloned()
            .collect();
        log::rewrite(&self.root.join(format!("{key}.log")), &kept)?;
        log.records = kept;
        Ok(())
    }
}

/// 按记录顺序还原出可见消息：软删除的不出现，状态取最后一次推进。
fn visible(log: &Log) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut index: BTreeMap<MessageId, usize> = BTreeMap::new();
    let mut hidden: BTreeSet<MessageId> = BTreeSet::new();
    for record in &log.records {
        match record {
            Record::Message {
                seq,
                id,
                direction,
                sender,
                sent_at_ms,
                state,
                body,
            } => {
                index.insert(*id, entries.len());
                entries.push(Entry {
                    seq: *seq,
                    id: *id,
                    direction: *direction,
                    sender: *sender,
                    sent_at_ms: *sent_at_ms,
                    state: *state,
                    body: body.clone(),
                });
            }
            Record::State { id, state, .. } => {
                if let Some(position) = index.get(id) {
                    if let Some(entry) = entries.get_mut(*position) {
                        entry.state = *state;
                    }
                }
            }
            Record::Hide { id, .. } => {
                hidden.insert(*id);
            }
        }
    }
    entries
        .into_iter()
        .filter(|entry| !hidden.contains(&entry.id))
        .collect()
}
