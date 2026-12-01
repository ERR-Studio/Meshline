// SPDX-License-Identifier: GPL-3.0-or-later
//! 按编号查一条消息，在超过一页的会话里也要查得到。
//!
//! 这条是「安静回退」的守门测试：`history_entry` 曾经写成只翻第一页（`MAX_PAGE` 条），于是会话超过
//! 200 条之后，每次发送都在「刚发出去的那条」上找不到自己，报内部错误——而当时没有任何测试覆盖这个
//! 边界，一次合并就把修好的调用点换回了旧写法。顺便钉住分页本身的边界：一页 200 条，`next` 非空。

mod support;

use std::time::Duration;

use meshline_node::conversation::ConversationRef;
use meshline_node::history::MAX_PAGE;
use support::{Pair, session};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(120);

/// 比一页多几条：让最后一条落在第二页上。
const BEYOND_A_PAGE: usize = MAX_PAGE + 5;

#[tokio::test]
async fn a_message_past_the_first_page_is_still_found_by_id() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;
        let peer = ConversationRef::Direct(pair.b.identity());

        let mut sent = Vec::with_capacity(BEYOND_A_PAGE);
        for index in 0..BEYOND_A_PAGE {
            let body = format!("message {index}");
            let id = pair
                .a
                .send_direct(pair.b.identity(), body.as_bytes(), None)
                .await
                .expect("send");
            sent.push(id);
        }

        // 一页 200 条，`next` 非空——界面的「取更多」就靠这个边界。
        let first = pair
            .a
            .history_page(peer, None, MAX_PAGE)
            .await
            .expect("page");
        assert_eq!(first.entries.len(), MAX_PAGE, "一页是 MAX_PAGE 条");
        assert!(first.next.is_some(), "还有下一页");

        // 每一条都查得到，尤其是落在第二页上的最后一条。
        for id in &sent {
            assert!(
                pair.a
                    .history_entry(peer, *id)
                    .await
                    .expect("lookup")
                    .is_some(),
                "a message in this conversation is always findable by id"
            );
        }
        let last = sent.last().copied().expect("sent at least one");
        let entry = pair
            .a
            .history_entry(peer, last)
            .await
            .expect("lookup")
            .expect("the message just sent is found");
        assert_eq!(entry.id, last);

        // 从第一页的游标往后取，剩下的正好补齐。
        let rest = pair
            .a
            .history_page(peer, first.next, MAX_PAGE)
            .await
            .expect("page after the cursor");
        assert_eq!(rest.entries.len(), BEYOND_A_PAGE - MAX_PAGE);
        assert_eq!(rest.entries.last().map(|entry| entry.id), Some(last));
    })
    .await
    .expect("bounded");
}
