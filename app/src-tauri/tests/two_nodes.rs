//! 两个节点、两个 `ClientApi`：A 加 B 的联系人卡片、发一条消息，B 的客户端把它显示出来，两边都看到
//! 「已投递」。
//!
//! 真东西：两份临时配置、两把真的密钥文件、两条真的 libp2p swarm 在 127.0.0.1 上用 TCP + Noise 互连、
//! 真的端侧加密与三态状态机。唯一的注入是存储面——两个节点各自只有自己一个候选节点，附件写入会明确
//! 失败（这是没有存储对端时的真实状态）。
//!
//! B 这一侧没有任何「刷新」动作：它在收到消息之前只调过 `startup` 与 `add_contact`，消息出现在
//! `messages` 里就是节点推过来、外壳记下来的结果。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use meshline_app::client::api::ClientApi;
use meshline_app::client::types::{ExchangeMode, MessageState, MessageView};
use meshline_app::client::{NodeClientApi, Provenance};
use meshline_node::keystore::Keystore;
use meshline_node::node::now_ms;

const SECRET: &str = "潮水六点转向";
const BUDGET: Duration = Duration::from_secs(90);

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// 同一进程里一次只让一组节点跑：CI 的小机器上并行的 swarm 会互相抢 CPU，失败的是调度而不是行为。
fn slot() -> &'static Mutex<()> {
    static SLOT: OnceLock<Mutex<()>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(()))
}

/// 一个用完即删的临时节点目录：配置、密钥与联系人簿都在里面。
struct NodeDir(PathBuf);

impl NodeDir {
    fn new(name: &str) -> Self {
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "meshline-app-two-nodes-{name}-{}-{index}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the node directory");
        Self(dir)
    }

    /// 写一份最小配置（客户端角色，端口交给内核挑），并建好密钥文件。
    fn prepare(&self) -> PathBuf {
        let dir = &self.0;
        let text = format!(
            "schema_version = 1\n\
             profile_name = \"app-test\"\n\
             [node]\n\
             roles = [\"client\"]\n\
             data_dir = \"{dir}\"\n\
             keystore = \"file\"\n\
             log_level = \"warn\"\n\
             [network]\n\
             public_addresses = [\"/ip4/127.0.0.1/tcp/0\"]\n\
             [network.nat]\n\
             direct_timeout_ms = 3000\n\
             [transport]\n\
             enabled = [\"internet\"]\n\
             [transport.internet]\n\
             tcp = {{ enabled = true, port = 0 }}\n\
             quic = {{ enabled = false, port = 0 }}\n",
            dir = dir.display()
        );
        let config = dir.join("config.toml");
        std::fs::write(&config, text).expect("write the config");
        Keystore::create(&dir.join("identity.key"), "app-test", now_ms()).expect("create keystore");
        config
    }
}

impl Drop for NodeDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 反复读会话消息，直到条件成立或预算用完。
fn eventually<F>(what: &str, mut check: F) -> Vec<MessageView>
where
    F: FnMut() -> Option<Vec<MessageView>>,
{
    let deadline = Instant::now() + BUDGET;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_sent_message_reaches_delivered_and_the_other_client_surfaces_it() {
    let _slot = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir_a = NodeDir::new("a");
    let dir_b = NodeDir::new("b");
    let a = NodeClientApi::with_config(dir_a.prepare());
    let b = NodeClientApi::with_config(dir_b.prepare());

    assert_eq!(
        a.startup().expect("a starts").provenance,
        Provenance::Node,
        "the client is backed by a real node"
    );
    assert_eq!(b.startup().expect("b starts").provenance, Provenance::Node);

    // 线下交换：两边都拿到对方的联系人卡片。
    let card_b = b.contact_card().expect("b's contact card");
    let card_a = a.contact_card().expect("a's contact card");
    let contact_b = a
        .add_contact(ExchangeMode::Qr, &card_b)
        .expect("a learns b");
    let contact_a = b
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("b learns a");

    // 会话列表来自节点自己的联系人簿，不是样本。
    let conversations = a.conversations().expect("a's conversations");
    assert_eq!(conversations.len(), 1, "exactly the one contact");
    assert_eq!(conversations[0].id, contact_b.id);
    assert_eq!(conversations[0].subtitle, contact_b.fingerprint);

    let sent = a
        .send_message(&contact_b.id, SECRET)
        .expect("a sends through the node");
    assert_eq!(sent.body, SECRET);
    assert!(sent.from_self);
    assert_ne!(
        sent.state,
        MessageState::Delivered,
        "the first state is before the receiver confirms"
    );
    // 发送不写本地草稿式的假状态：三态只由节点推进。
    assert!(matches!(
        sent.state,
        MessageState::LocalPendingChain | MessageState::OnChainPendingDelivery
    ));

    // 发送端：节点把状态推到终点。
    let delivered = eventually("a to read 已投递", || {
        let messages = a.messages(&contact_b.id).ok()?;
        let delivered = messages
            .iter()
            .any(|message| message.id == sent.id && message.state == MessageState::Delivered);
        delivered.then_some(messages)
    });
    assert_eq!(delivered.len(), 1);

    // 接收端：什么都没刷新过，消息已经在记录里了（节点推过来的）。
    let received = eventually("b to surface the message", || {
        let messages = b.messages(&contact_a.id).ok()?;
        (!messages.is_empty()).then_some(messages)
    });
    assert_eq!(received.len(), 1, "one message, no duplicates");
    let message = &received[0];
    assert_eq!(message.body, SECRET);
    assert_eq!(message.id, sent.id);
    assert!(!message.from_self);
    assert_eq!(message.state, MessageState::Delivered);
    assert_eq!(message.conversation_id, contact_a.id);
    assert_eq!(
        message.sender_label, "app-test",
        "the sender's display name"
    );

    // 连发：每一条都重新握手（对端重启后旧会话会失效，缓存「已握过手」会让消息静默停在
    // 「已上链待投递」）。三条都要到，顺序不变。
    for body in ["第二条", "第三条"] {
        a.send_message(&contact_b.id, body).expect("a sends again");
    }
    let three = eventually("b to hold all three", || {
        let messages = b.messages(&contact_a.id).ok()?;
        (messages.len() == 3).then_some(messages)
    });
    let bodies: Vec<&str> = three.iter().map(|message| message.body.as_str()).collect();
    assert_eq!(bodies, vec![SECRET, "第二条", "第三条"]);

    // B 的会话列表也看得到这条会话，并带着最后一条消息的时间。
    let b_conversations = b.conversations().expect("b's conversations");
    assert_eq!(b_conversations.len(), 1);
    assert_eq!(b_conversations[0].id, contact_a.id);
    assert!(b_conversations[0].last_message_at_ms.is_some());
}

#[test]
fn a_peer_that_restarted_is_reached_again_and_the_stale_send_is_not_faked() {
    let _slot = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir_a = NodeDir::new("a");
    let dir_b = NodeDir::new("b");
    let a = NodeClientApi::with_config(dir_a.prepare());
    let config_b = dir_b.prepare();

    let first_b = NodeClientApi::with_config(&config_b);
    let card_b = first_b.contact_card().expect("b's contact card");
    let card_a = a.contact_card().expect("a's contact card");
    let contact_b = a
        .add_contact(ExchangeMode::Qr, &card_b)
        .expect("a learns b");
    let contact_a = first_b
        .add_contact(ExchangeMode::Qr, &card_a)
        .expect("b learns a");
    a.send_message(&contact_b.id, "第一次")
        .expect("a sends to the original b");
    eventually("the original b to hold it", || {
        let messages = first_b.messages(&contact_a.id).ok()?;
        (!messages.is_empty()).then_some(messages)
    });

    // B 重启：同一个身份、新的进程状态（会话在内存里没了），地址也可能换了。
    drop(first_b);
    let second_b = NodeClientApi::with_config(&config_b);
    let fresh_card = second_b.contact_card().expect("the restarted b's card");
    let same = a
        .add_contact(ExchangeMode::Qr, &fresh_card)
        .expect("a learns the new endpoint");
    assert_eq!(same.id, contact_b.id, "the same identity came back");

    // 用旧会话发出去的那条到不了：它不该被显示成已投递。
    let stale = a
        .send_message(&contact_b.id, "第二次")
        .expect("the send itself is accepted");
    std::thread::sleep(Duration::from_millis(1500));
    eprintln!(
        "b2 transcript: {:?}",
        second_b.messages(&contact_a.id).map(|m| m
            .iter()
            .map(|m| (m.body.clone(), m.state))
            .collect::<Vec<_>>())
    );
    eprintln!(
        "a transcript: {:?}",
        a.messages(&contact_b.id).map(|m| m
            .iter()
            .map(|m| (m.body.clone(), m.state))
            .collect::<Vec<_>>())
    );
    let still_pending = a
        .messages(&contact_b.id)
        .expect("a's transcript")
        .into_iter()
        .find(|message| message.id == stale.id)
        .expect("the stale message is still listed");
    assert_eq!(
        still_pending.state,
        MessageState::OnChainPendingDelivery,
        "an unconfirmed send is never shown as delivered"
    );

    // 下一条会因为上一条没被确认而重新握手，于是到了。
    let recovered = a
        .send_message(&contact_b.id, "第三次")
        .expect("a sends after re-handshaking");
    let delivered = eventually("the restarted b to hold the third message", || {
        let messages = second_b.messages(&contact_a.id).ok()?;
        messages
            .iter()
            .any(|message| message.body == "第三次")
            .then_some(messages)
    });
    assert!(
        delivered.iter().all(|message| message.body != "第二次"),
        "the message sent on the dead session never reached b"
    );
    assert_eq!(
        a.messages(&contact_b.id)
            .expect("a's transcript")
            .into_iter()
            .find(|message| message.id == recovered.id)
            .map(|message| message.state),
        Some(MessageState::Delivered)
    );
}
