//! Payment processing and invoicing: out of scope for this port, modelled
//! as ports so callers can depend on them.
//!
//! Legacy: `Billing::PaymentProcessors` and the Zuora, Braintree, Stripe,
//! PayPal and Azure adapters (packages/billing/app/models/billing/payment_processors.rb,
//! zuora.rb, stripe/, paypal/, azure/), invoices and receipts
//! (receipt.rb, billing_transaction.rb). No adapter is provided except
//! [`NoPayments`], which refuses everything.

use std::future::{ready, Future};

/// Failures. Closed set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaymentError {
    /// The processor declined (`Billing::PaymentDeclinedError`).
    Declined(String),
    /// No processor configured or reachable.
    Unavailable,
}

/// An amount in cents charged to a billing customer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Charge {
    pub customer_id: String,
    pub amount_cents: u64,
    pub description: String,
}

/// A payment processor (`Billing::PaymentProcessorAdapter`).
pub trait PaymentProcessor: Send + Sync {
    /// Authorize and capture; returns the processor transaction id.
    fn charge<'a>(&'a self, charge: &'a Charge) -> impl Future<Output = Result<String, PaymentError>> + Send + 'a;
    fn refund<'a>(&'a self, transaction_id: &'a str, amount_cents: u64) -> impl Future<Output = Result<(), PaymentError>> + Send + 'a;
}

/// One invoice for a billing cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invoice {
    pub id: String,
    pub customer_id: String,
    pub year: i64,
    pub month: u32,
    pub amount_cents: u64,
}

/// Invoicing (legacy Zuora invoices and receipts).
pub trait InvoiceProvider: Send + Sync {
    fn invoices<'a>(&'a self, customer_id: &'a str) -> impl Future<Output = Result<Vec<Invoice>, PaymentError>> + Send + 'a;
}

/// Refuses everything with `Unavailable`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPayments;

impl PaymentProcessor for NoPayments {
    fn charge<'a>(&'a self, _: &'a Charge) -> impl Future<Output = Result<String, PaymentError>> + Send + 'a {
        ready(Err(PaymentError::Unavailable))
    }
    fn refund<'a>(&'a self, _: &'a str, _: u64) -> impl Future<Output = Result<(), PaymentError>> + Send + 'a {
        ready(Err(PaymentError::Unavailable))
    }
}

impl InvoiceProvider for NoPayments {
    fn invoices<'a>(&'a self, _: &'a str) -> impl Future<Output = Result<Vec<Invoice>, PaymentError>> + Send + 'a {
        ready(Err(PaymentError::Unavailable))
    }
}
