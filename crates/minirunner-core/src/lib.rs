//! MiniRunner core. This crate has no macOS-only dependencies so
//! `cargo test` runs on Linux CI and on a Mac.

pub mod app_setup;
pub mod cache;
pub mod config;
pub mod connect;
pub mod engine;
pub mod fixed;
pub mod free_pool;
pub mod github;
pub mod launchd;
pub mod manifest;
pub mod monitor;
pub mod router;
pub mod runner;
pub mod secrets;
pub mod timeutil;
pub mod workflow;

pub use cache::{plan_eviction, plan_log_rotation, CacheKind, CacheRecord, EvictPlan};
pub use config::{Config, Provider, ProviderKind};
pub use engine::{Engine, JobEvent, Snapshot, TickInput, TickOutcome};
pub use github::{BillingUsage, GithubApi, MockGithub};
pub use monitor::{HysteresisController, PressureLevel, Sample, ScaleDirective};
pub use router::{decide_route, select_overflow, PublishReason, RouterPayload};
pub use secrets::{MemorySecretStore, SecretStore, ACCOUNT_APP_KEY, ACCOUNT_PAT};
