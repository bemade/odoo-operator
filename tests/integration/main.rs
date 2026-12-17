//! Integration tests using envtest — spins up a real API server + etcd.
//!
//! Each submodule tests a specific area of concern. The shared harness and
//! helpers live in `common.rs`.
//!
//! Requirements: Go toolchain + clang (for rust2go/envtest build).
//! Run with: `cargo test --test integration`

mod common;

mod admin_password;
mod auto_init;
mod backup_job;
mod bootstrap;
mod child_resources;
mod database_missing_policy;
mod degraded;
mod empty_dir;
mod environment_labels;
mod finalizer;
mod finalizer_postgres_cleanup_failure;
mod finalizer_scale_down;
mod gc;
mod init_job;
mod job_deadline;
mod migrate_database;
mod migrate_filestore;
mod orphaned_jobs;
mod production_instance_ref;
mod restore_job;
mod scaling;
mod staging_refresh;
mod upgrade_job;
