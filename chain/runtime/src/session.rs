// SPDX-License-Identifier: GPL-3.0-or-later
//! The node's session keys.
//!
//! There is no session pallet on this chain: Aura's and GRANDPA's authority sets are the genesis
//! lists, and only a runtime upgrade changes them. `sp_session::SessionKeys` is still how a node
//! derives and inserts its keys (`--alice` sets a dev seed), so the two key types are declared as
//! one session-key set here.

/// The aura + grandpa key set the node's keystore holds.
pub mod opaque {
    use alloc::vec::Vec;

    use crate::{Aura, Grandpa};

    sp_runtime::impl_opaque_keys! {
        /// One Aura key for block production and one GRANDPA key for finality.
        pub struct SessionKeys {
            /// Authoring key.
            pub aura: Aura,
            /// Finality key.
            pub grandpa: Grandpa,
        }
    }
}
