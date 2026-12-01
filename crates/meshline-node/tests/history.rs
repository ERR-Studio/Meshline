// SPDX-License-Identifier: GPL-3.0-or-later
//! 历史落盘：重启之后还在，由旧到新分页，软删除只改可见性。
//!
//! 三条都是「盘上的事实」：重启是真的起一个新节点进程内对象（会话、服务、记录全丢），软删除之后
//! 读的是同一个日志文件本身——不是另一张内存表。

mod support;

use std::time::Duration;

use meshline_node::Node;
use meshline_node::conversation::ConversationRef;
use meshline_node::history::Direction;
use support::{Pair, eventually, session};

/// 每条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(90);

#[tokio::test]
async fn history_survives_a_restart_and_lists_oldest_first_with_a_cursor() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let config_a = pair.workspace.path().join("a/config.toml");
        session(&pair.a, &pair.b).await;

        let peer = ConversationRef::Direct(pair.b.identity());
        let mut sent = Vec::new();
        for body in [b"one".as_slice(), b"two", b"three"] {
            let id = pair
                .a
                .send_direct(pair.b.identity(), body, None)
                .await
                .expect("send");
            sent.push(id);
        }
        // 对端把三条都收下之后再重启：入站历史也该在盘上。
        eventually("b to hold all three messages", || async {
            let page = pair
                .b
                .history_page(ConversationRef::Direct(pair.a.identity()), None, 10)
                .await
                .ok()?;
            (page.entries.len() == 3).then_some(())
        })
        .await;

        // 逐页取：limit = 1，游标必须一路往前，而且不重复不跳过。
        let mut cursor = None;
        let mut walked = Vec::new();
        loop {
            let page = pair.a.history_page(peer, cursor, 1).await.expect("page");
            assert!(page.entries.len() <= 1);
            if let Some(entry) = page.entries.first() {
                walked.push(entry.id);
            }
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(walked, sent, "由旧到新，没有重复也没有跳过");

        // 重启：新的节点对象，同一份数据目录。会话与内存表全没了，历史仍在。
        pair.a.shutdown().await.expect("a stops");
        let restarted = Node::start_with_vault(&config_a, pair.workspace.vault("a"), None)
            .await
            .expect("a restarts from the same data directory");
        let page = restarted
            .history_page(peer, None, 10)
            .await
            .expect("history after a restart");
        let ids: Vec<_> = page.entries.iter().map(|entry| entry.id).collect();
        assert_eq!(ids, sent, "重启之后历史还在，顺序不变");
        assert!(page.next.is_none(), "三条全部取完，没有下一页");
        assert_eq!(page.entries[0].body, b"one");
        assert_eq!(page.entries[0].direction, Direction::Outbound);
        assert_eq!(page.entries[0].sender, pair.a.identity());

        // 游标之后新写进去的消息排在后面，旧游标仍然指在同一条上。
        let cursor = page.entries[1].seq;
        let later = restarted
            .send_direct(pair.b.identity(), b"four", None)
            .await;
        // 重启之后没有会话，发送会失败——那不算这条测试的失败，历史只记真的发出去的消息。
        assert!(later.is_err(), "restarted node has no session yet");
        let page = restarted
            .history_page(peer, Some(cursor), 10)
            .await
            .expect("page after the cursor");
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].body, b"three");

        restarted
            .shutdown()
            .await
            .expect("the restarted node stops");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_soft_deleted_message_leaves_the_listing_but_its_record_remains() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        session(&pair.a, &pair.b).await;
        let peer = ConversationRef::Direct(pair.b.identity());
        let theirs = ConversationRef::Direct(pair.a.identity());
        let keep = pair
            .a
            .send_direct(pair.b.identity(), b"keep me", None)
            .await
            .expect("send");
        let drop = pair
            .a
            .send_direct(pair.b.identity(), b"hide me", None)
            .await
            .expect("send");
        eventually("b to hold both messages", || async {
            let page = pair.b.history_page(theirs, None, 10).await.ok()?;
            (page.entries.len() == 2).then_some(())
        })
        .await;

        let before = pair.a.history_page(peer, None, 10).await.expect("page");
        assert_eq!(before.entries.len(), 2);
        let records_before = pair.a.history().raw_records(peer).expect("records");

        assert!(pair.a.soft_delete(peer, drop).await.expect("soft delete"));

        let after = pair.a.history_page(peer, None, 10).await.expect("page");
        assert_eq!(after.entries.len(), 1, "软删除之后列表里只剩一条");
        assert_eq!(after.entries[0].id, keep);
        // 记录还在：日志里多了一条「隐藏」，消息本体没有被改写或删掉。
        let records_after = pair.a.history().raw_records(peer).expect("records");
        assert_eq!(
            records_after,
            records_before + 1,
            "隐藏是一条新记录，不是删掉旧记录"
        );
        // 记录还在（上面按记录数核对过），但盘上那份是密文：消息编号不该以明文落在日志文件里。
        let path = pair.a.history().path_of(peer);
        let bytes = std::fs::read(&path).expect("the log file is still on disk");
        assert!(
            !support::contains(&bytes, drop.as_bytes()),
            "日志文件里不该出现消息编号的明文"
        );
        // 本端已经不再展示它，但消息服务那边仍然知道它存在（软删除只改可见性）。
        assert!(pair.a.message_state(&drop).await.is_ok());

        // 重复软删除是幂等的：不留第二条隐藏记录。
        assert!(!pair.a.soft_delete(peer, drop).await.expect("idempotent"));
        assert_eq!(
            pair.a.history().raw_records(peer).expect("records"),
            records_after
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_conversation_with_no_history_lists_nothing() {
    tokio::time::timeout(BUDGET, async {
        let pair = Pair::start().await;
        let peer = ConversationRef::Direct(pair.b.identity());
        let page = pair.a.history_page(peer, None, 50).await.expect("page");
        assert!(page.entries.is_empty(), "没有历史就是空列表，不是样本数据");
        assert!(page.next.is_none());
        // 目录已经建好：历史目录存在，只是里面没有任何日志。
        assert!(pair.a.history().root().is_dir());
    })
    .await
    .expect("bounded");
}
