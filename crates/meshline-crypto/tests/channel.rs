// SPDX-License-Identifier: GPL-3.0-or-later
//! Channel 发布权柄：一个频道可以发布任意多条，凭证一次性，订阅者没有发布路径。

mod common;

use common::Fixture;
use meshline_crypto::{Channel, CryptoError, Identity};

fn owner_and_channel() -> (Fixture, Channel) {
    let owner = Fixture::new();
    let channel = Channel::create(owner.identity.public(), "announcements").expect("rng");
    (owner, channel)
}

#[test]
fn one_channel_publishes_many_times_with_fresh_material() {
    let (owner, channel) = owner_and_channel();
    let subscriber = Fixture::with_seed(1);
    let grant = channel
        .grant(&owner.identity, &owner.phone, subscriber.laptop.public())
        .expect("grant");
    let key = grant
        .open(&subscriber.laptop, owner.identity.public())
        .expect("open");

    let publisher = channel.publisher(&owner.identity).expect("owner");
    let mut posts = Vec::new();
    for body in [b"first".as_slice(), b"second", b"third"] {
        let post = publisher.publish(body).expect("publish");
        assert_eq!(
            post.read(owner.identity.public(), &key, 0).expect("read"),
            body
        );
        posts.push(post);
    }

    // 三条都解出来了，而且序号严格递增、随机数各不相同：同一份一次性材料没有被复用。
    let counters: Vec<u64> = posts.iter().map(|post| post.counter()).collect();
    assert_eq!(counters, vec![0, 1, 2]);
    let mut encodings = std::collections::BTreeSet::new();
    for post in &posts {
        encodings.insert(post.to_bytes().expect("encode"));
    }
    assert_eq!(encodings.len(), 3, "三条发布不应有任何两条字节相同");

    // 同一频道再取一个权柄，序号接着往下走，不会重号。
    let another = channel.publisher(&owner.identity).expect("owner");
    assert_eq!(another.publish(b"fourth").expect("publish").counter(), 3);
}

#[test]
fn a_permit_carries_its_own_counter_and_channel() {
    let (owner, channel) = owner_and_channel();
    let publisher = channel.publisher(&owner.identity).expect("owner");
    let first = publisher.permit().expect("permit");
    let second = publisher.permit().expect("permit");
    assert_eq!(first.counter(), 0);
    assert_eq!(second.counter(), 1);
    assert_eq!(first.channel_id(), channel.id());
    assert_eq!(first.seal(b"once").expect("seal").channel(), channel.id());
    // 凭证被 `seal` 消费：同一张凭证在这里已经不存在，重复使用在类型上就通不过。
    assert_eq!(second.seal(b"twice").expect("seal").counter(), 1);
}

#[test]
fn only_the_channel_owner_gets_a_publish_authority() {
    let (owner, channel) = owner_and_channel();
    let subscriber = Fixture::with_seed(1);
    let stranger: &Identity = &subscriber.identity;

    assert!(matches!(
        channel.publisher(stranger),
        Err(CryptoError::WrongIdentity)
    ));
    // 同一身份换个名字建的频道也不会串：频道标识绑定了所有者。
    let other = Channel::create(subscriber.identity.public(), "announcements").expect("rng");
    assert_ne!(other.id(), channel.id());
    assert!(matches!(
        other.publisher(&owner.identity),
        Err(CryptoError::WrongIdentity)
    ));
}

#[test]
fn a_recreated_channel_carries_a_higher_epoch_and_a_new_key() {
    let (owner, first) = owner_and_channel();
    let subscriber = Fixture::with_seed(1);
    assert_eq!(first.epoch(), 0, "新建的频道从第 0 代开始");

    let old_grant = first
        .grant(&owner.identity, &owner.phone, subscriber.laptop.public())
        .expect("grant");
    let second = Channel::recreate(owner.identity.public(), "announcements", first.epoch())
        .expect("recreate");

    // 标识不变：还是同一个频道，它名下的历史与订阅者名单都跟着走。
    assert_eq!(second.id(), first.id());
    // 纪元前进一格，钥匙是重新生成的一把（不是沿阶梯推出来的 K_1）。
    assert_eq!(second.epoch(), 1);
    let new_grant = second
        .grant(&owner.identity, &owner.phone, subscriber.laptop.public())
        .expect("grant");
    assert_eq!(new_grant.epoch(), 1);
    let old_key = old_grant
        .open(&subscriber.laptop, owner.identity.public())
        .expect("open");
    let new_key = new_grant
        .open(&subscriber.laptop, owner.identity.public())
        .expect("open");
    assert!(
        !old_key.matches(&new_key),
        "重建换的是整把钥匙，沿着 step 推不出来"
    );

    // 重建之后发布的消息带新纪元，上一代的钥匙解不开它。
    let post = second
        .post(&owner.identity, b"after the rebuild")
        .expect("publish");
    assert!(matches!(
        post.read(owner.identity.public(), &old_key, 0),
        Err(CryptoError::GenerationMismatch { current: 0, got: 1 })
    ));
    assert_eq!(
        post.read(owner.identity.public(), &new_key, 1)
            .expect("read"),
        b"after the rebuild"
    );

    // 纪元接着往前推：重建第 n 次就在第 n 代。
    let third = Channel::recreate(owner.identity.public(), "announcements", second.epoch())
        .expect("recreate");
    assert_eq!(third.epoch(), 2);
    assert_eq!(third.id(), first.id());
}

#[test]
fn a_channel_epoch_cannot_overflow() {
    let (owner, _) = owner_and_channel();
    assert!(matches!(
        Channel::recreate(owner.identity.public(), "announcements", u32::MAX),
        Err(CryptoError::EpochExhausted)
    ));
}
