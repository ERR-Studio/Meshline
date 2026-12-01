//! Merkle 树：叶子摘要 → 单根，以及可验证的包含证明。
//!
//! 只依赖 `core` + `alloc`，供存储层的分片校验与 Substrate runtime 复用。
//!
//! 形状约定：叶子按顺序两两合并；奇数层最后一个节点**原样上提**，不做复制。复制会制造
//! 两棵叶子数不同却同根的树（CVE-2012-2459 那一类），上提则不会，代价是证明里要带上
//! 叶子总数。

use alloc::vec::Vec;

use crate::hash::{Hash, digest, joined};

/// 叶子域分隔标签。
pub const LEAF_CONTEXT: &str = "meshline.merkle.leaf.v1";

/// 内部节点域分隔标签。
pub const NODE_CONTEXT: &str = "meshline.merkle.node.v1";

/// 把一段数据压成叶子摘要。
#[must_use]
pub fn leaf(data: &[u8]) -> Hash {
    digest(LEAF_CONTEXT, &[data])
}

fn node(left: &Hash, right: &Hash) -> Hash {
    digest(
        NODE_CONTEXT,
        &[left.as_bytes().as_slice(), right.as_bytes().as_slice()],
    )
}

/// 计算叶子序列的根。空序列得到全零根，由调用方自行决定是否接受空输入。
#[must_use]
pub fn root(leaves: &[Hash]) -> Hash {
    if leaves.is_empty() {
        return Hash::from_bytes([0u8; Hash::LEN]);
    }
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        level = next_level(&level);
    }
    level[0]
}

fn next_level(level: &[Hash]) -> Vec<Hash> {
    let mut next = Vec::with_capacity(level.len().div_ceil(2));
    for pair in level.chunks(2) {
        match pair {
            [left, right] => next.push(node(left, right)),
            [single] => next.push(*single),
            [] => {}
        }
    }
    next
}

/// 生成某个叶子的包含证明；下标越界返回 `None`。
#[must_use]
pub fn proof(leaves: &[Hash], index: usize) -> Option<Vec<Hash>> {
    if index >= leaves.len() {
        return None;
    }
    let mut level = leaves.to_vec();
    let mut position = index;
    let mut path = Vec::new();
    while level.len() > 1 {
        let sibling = position ^ 1;
        if sibling < level.len() {
            path.push(level[sibling]);
        }
        level = next_level(&level);
        position /= 2;
    }
    Some(path)
}

/// 校验某个叶子属于给定根。
///
/// `count` 是叶子总数，`index` 是该叶子的位置；两者一起决定了每一层是合并还是上提。
#[must_use]
pub fn verify(root: &Hash, index: usize, count: usize, leaf: &Hash, path: &[Hash]) -> bool {
    if count == 0 || index >= count {
        return false;
    }
    let mut position = index;
    let mut level_len = count;
    let mut current = *leaf;
    let mut used = 0;
    while level_len > 1 {
        let sibling = position ^ 1;
        if sibling < level_len {
            let Some(step) = path.get(used) else {
                return false;
            };
            used += 1;
            current = if position % 2 == 0 {
                node(&current, step)
            } else {
                node(step, &current)
            };
        }
        position /= 2;
        level_len = level_len.div_ceil(2);
    }
    used == path.len() && current.ct_eq(root)
}

/// 把一串分片压成根，并给出每片的包含证明，方便存储层一次性写入。
#[must_use]
pub fn tree(leaves: &[Hash]) -> (Hash, Vec<Vec<Hash>>) {
    let proofs = (0..leaves.len()).filter_map(|index| proof(leaves, index)).collect();
    (root(leaves), proofs)
}

/// 供签名与摘要复用的拼接辅助。
pub(crate) fn node_bytes(left: &Hash, right: &Hash) -> Vec<u8> {
    joined(&[left.as_bytes().as_slice(), right.as_bytes().as_slice()])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(count: usize) -> Vec<Hash> {
        (0..count).map(|index| leaf(&[index as u8])).collect()
    }

    #[test]
    fn every_leaf_proves_against_the_root() {
        for count in 1..=16 {
            let nodes = leaves(count);
            let expected = root(&nodes);
            for index in 0..count {
                let path = proof(&nodes, index).expect("in range");
                assert!(verify(&expected, index, count, &nodes[index], &path));
            }
        }
    }

    #[test]
    fn wrong_leaf_or_wrong_count_is_rejected() {
        let nodes = leaves(5);
        let expected = root(&nodes);
        let path = proof(&nodes, 2).expect("in range");
        assert!(!verify(&expected, 2, 5, &nodes[3], &path));
        assert!(!verify(&expected, 2, 6, &nodes[2], &path));
        assert!(!verify(&expected, 5, 5, &nodes[2], &path));
    }

    #[test]
    fn unpromoted_duplication_is_not_the_same_tree() {
        let three = leaves(3);
        let mut four = three.clone();
        four.push(*three.last().expect("non-empty"));
        assert!(!root(&three).ct_eq(&root(&four)));
    }

    #[test]
    fn empty_input_has_the_zero_root() {
        assert_eq!(root(&[]), Hash::from_bytes([0u8; Hash::LEN]));
        assert!(proof(&[], 0).is_none());
    }
}
