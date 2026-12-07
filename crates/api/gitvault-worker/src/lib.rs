//! The background worker binary's library: configuration, the adapters the
//! consumers need, the reflog reader and the service runner. `main.rs` wires
//! them to MySQL and git.
//!
//! Services:
//! - the outbox relay (`gitvault_jobs::OutboxWorker`) dispatching to the
//!   webhooks consumer (`gitvault_webhooks::consumer::OutboxConsumer`) and,
//!   once its ports have production adapters, the notifications consumer
//!   ([`adapters::NotifyHandler`]); the webhooks consumer only queues
//!   deliveries;
//! - the webhook delivery worker (`gitvault_webhooks::worker::DeliveryWorker`)
//!   over the MySQL queue (`gitvault_store_mysql::webhooks::MysqlDeliveryQueue`), sending with
//!   `gitvault_outbound::HttpsSender`;
//! - the ref history reconciler (`gitvault_jobs::reconcile::Reconciler`).

pub mod adapters;
pub mod app;
pub mod config;
pub mod reflog;
