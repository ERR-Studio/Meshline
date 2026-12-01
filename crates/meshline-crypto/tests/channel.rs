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
