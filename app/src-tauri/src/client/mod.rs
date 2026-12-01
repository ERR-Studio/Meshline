//! 外壳的后端层：接缝（`api`）、线上形状（`types`）、唯一实现（`standin`）与它的只读样本（`catalogue`）。

pub mod api;
pub mod catalogue;
pub mod standin;
pub mod types;

pub use api::{ClientApi, ClientApiError};
pub use standin::StandInClientApi;
pub use types::RoleSnapshot;
