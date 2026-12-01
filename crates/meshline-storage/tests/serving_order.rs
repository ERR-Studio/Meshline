// SPDX-License-Identifier: GPL-3.0-or-later
//! 一轮慢写不许拖住分拣循环。
//!
//! 这里不测墙钟：先让一次存放**确实卡在仓库里**（仓库通过一条通道报告「我已经卡住了」），再看
//! 分拣循环有没有继续往下走。断言的是**事件顺序**——循环继续在前、回执在后——所以快机器与慢
//! 机器上结论一样。
//!
//! 顺带钉住并发额度：额度满了就不再排队，而是把这一条丢掉（而不是把它连同几十兆正文一起堆在
//! 堆上）。

mod common;

use std::time::Duration;

use common::serving::{bench, peer, request};
use meshline_storage::SHARD_SERVING_WORKERS;

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(20);

#[tokio::test]
async fn a_slow_shard_write_does_not_hold_up_the_dispatch_loop() {
    tokio::time::timeout(BUDGET, async {
        let mut bench = bench(&[peer(0)]);

        assert!(
            bench.server.dispatch(peer(0), request(peer(0), 0)),
            "the dispatch loop took the request and moved on"
        );
        bench
            .entered
            .recv()
            .await
            .expect("the write is now stuck in the store");
        assert!(
            bench.log.lock().expect("log").is_empty(),
            "no reply yet: the write really is still in progress"
        );

        // 分拣循环在这里照常继续处理下一条：这就是「慢写不拖住投递」。
        bench.log.lock().expect("log").push("loop_continued");
        bench.release.add_permits(1);
        bench
            .delivered
            .recv()
            .await
            .expect("the reply arrives after the write");

        assert_eq!(
            bench.log.lock().expect("log").clone(),
            vec!["loop_continued", "reply"],
            "the loop moved on before the slow shard was answered"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn the_pool_never_runs_more_writes_than_its_named_worker_count() {
    tokio::time::timeout(BUDGET, async {
        let peers = (0..SHARD_SERVING_WORKERS as u8)
            .map(peer)
            .collect::<Vec<_>>();
        let mut bench = bench(&peers);

        for (index, sender) in peers.iter().enumerate() {
            assert!(
                bench
                    .server
                    .dispatch(*sender, request(*sender, index as u16))
            );
            bench
                .entered
                .recv()
                .await
                .expect("every worker is now inside the store");
        }
        assert!(
            !bench.server.dispatch(peers[0], request(peers[0], 99)),
            "a full pool sheds instead of queueing payloads it cannot start"
        );
        assert_eq!(bench.server.shed(), 1);

        bench.release.add_permits(SHARD_SERVING_WORKERS);
        for _ in 0..SHARD_SERVING_WORKERS {
            bench
                .delivered
                .recv()
                .await
                .expect("every held write finishes");
        }
        assert!(
            bench.server.dispatch(peers[0], request(peers[0], 7)),
            "a freed worker takes the next request"
        );
        bench.entered.recv().await.expect("the last write starts");
        bench.release.add_permits(1);
        bench.delivered.recv().await.expect("and finishes");
    })
    .await
    .expect("bounded");
}
