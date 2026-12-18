//! Canonical Scene IR, transaction history, frame-boundary media and loopback control.
pub use ourvideo_core::MutationOrigin as CommandOrigin;
pub use ourvideo_core::*;

pub mod checkpoint;
pub mod curves;
pub mod debounce;
pub mod engine;
pub mod history;
pub mod hotswap;
pub mod journal;
mod mutation;
pub mod tcp;

pub use checkpoint::recover_latest_checkpoint;
pub use debounce::{BakeJob, BakeScheduler};
pub use engine::{SyncConfig, SyncEngine};
pub use hotswap::HotSwapMailbox;
pub use tcp::{ControlClient, ControlServer, SharedEngine, handle_control};
