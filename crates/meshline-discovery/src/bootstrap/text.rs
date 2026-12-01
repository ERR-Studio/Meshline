// SPDX-License-Identifier: GPL-3.0-or-later
//! bootstrap 节点列表的解析（规格「节点发现」）。
//!
//! 列表的内容是端点字符串，一行一个；本模块只负责把文本变成可遍历的条目并拒绝明显非法的
//! 行。列表如何分发、更新与轮换尚未确定（规格 §9 第 11 项），因此这里不做任何联网或签名
//! 校验。

/// bootstrap 列表的解析错误。
#[derive(Debug, thiserror::Error)]
pub enum BootstrapError {
    /// 某一行不是合法条目。
    #[error("bootstrap entry on line {line} is invalid: {reason}")]
    InvalidEntry {
        /// 一基行号，便于运营对照原始文件。
        line: usize,
        /// 具体的非法之处。
        reason: &'static str,
    },
}

/// 一份 bootstrap 节点列表。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootstrapList {
    entries: Vec<String>,
}

impl BootstrapList {
    /// 解析文本形式。
    ///
    /// 空行与以 `#` 开头的注释行被忽略；条目本身不得含空白，长度不超过 255 字节。
    ///
    /// # Errors
    ///
    /// 任一条目含空白或过长时返回 [`BootstrapError::InvalidEntry`]，不会部分接受。
    pub fn parse(text: &str) -> Result<Self, BootstrapError> {
        let mut entries = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.len() > 255 {
                return Err(BootstrapError::InvalidEntry {
                    line: index + 1,
                    reason: "entry is longer than 255 bytes",
                });
            }
            if line.chars().any(char::is_whitespace) {
                return Err(BootstrapError::InvalidEntry {
                    line: index + 1,
                    reason: "entry contains whitespace",
                });
            }
            entries.push(line.to_owned());
        }
        Ok(Self { entries })
    }

    /// 条目列表。
    #[must_use]
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// 条目数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 列表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_blank_lines_and_comments() {
        let text = "# seed\n\n/dnsaddr/boot-a.example/1\n  # trailing comment\n/dnsaddr/boot-b.example/2\n";
        let list = BootstrapList::parse(text).expect("valid bootstrap list");
        assert_eq!(list.len(), 2);
        assert_eq!(list.entries()[0], "/dnsaddr/boot-a.example/1");
        assert!(!list.is_empty());
    }

    #[test]
    fn rejects_malformed_entries_without_partial_accept() {
        let text = "/dnsaddr/ok.example/1\n/dnsaddr two tokens/2\n";
        let error = BootstrapList::parse(text).err();
        match error {
            Some(BootstrapError::InvalidEntry { line, reason }) => {
                assert_eq!(line, 2);
                assert!(reason.contains("whitespace"));
            }
            other => panic!("expected InvalidEntry, got {other:?}"),
        }
    }

    #[test]
    fn empty_text_yields_empty_list() {
        let list = BootstrapList::parse("").expect("empty list is valid");
        assert!(list.is_empty());
    }
}
