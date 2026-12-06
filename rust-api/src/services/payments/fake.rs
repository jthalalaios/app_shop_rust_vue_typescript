//! A stand-in provider for development and staging (`PAYMENT_PROVIDER=fake`, refused in
//! production): every payment succeeds at once and no money moves, so the whole flow
//! (order -> payment -> paid, cancellation -> refund) can be exercised without a Stripe account.
//!
//! Payment ids carry their amount and currency (`fake_pi_<amount>_<CUR>_<random>`), so they stay
//! readable after a restart; cancellations and refunds are kept in memory. Idempotency keys are
//! honoured like a real provider's: a retried create returns the first payment.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};

use axum::http::HeaderMap;

use super::gateway::{
    CreateCustomer, CreatePayment, PaymentProvider, ProviderError, ProviderPayment, ProviderResult, WebhookEvent,
};
use crate::models::payment::PaymentStatus;

#[derive(Default)]
pub struct Fake {
    state: Mutex<FakeState>,
}

#[derive(Default)]
struct FakeState {
    /// idempotency key -> payment id
    created: HashMap<String, String>,
    /// payment id -> status and refunded amount, once something happened to it
    changed: HashMap<String, (PaymentStatus, i64)>,
}

fn random_hex() -> String {
    let mut bytes = [0u8; 8];
    // A fake id only needs to be unique-ish; a getrandom failure falls back to the clock
    if getrandom::fill(&mut bytes).is_err() {
        bytes = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().to_le_bytes();
    }
    hex::encode(bytes)
}

/// `fake_pi_<amount>_<CUR>_<random>` -> (amount, currency)
fn parse_id(id: &str) -> Option<(i64, String)> {
    let mut parts = id.strip_prefix("fake_pi_")?.split('_');
    let amount = parts.next()?.parse().ok()?;
    let currency = parts.next().filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))?;
    parts.next().filter(|r| !r.is_empty())?;
    Some((amount, currency.to_owned()))
}

impl Fake {
    fn state(&self) -> MutexGuard<'_, FakeState> {
        // A panic while holding the lock cannot leave the maps inconsistent: keep using them
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn snapshot(&self, id: &str) -> ProviderResult<ProviderPayment> {
        let (amount_minor, currency) =
            parse_id(id).ok_or_else(|| ProviderError::rejected("resource_missing", "no such payment"))?;
        let (status, amount_refunded_minor) = self.state().changed.get(id).copied().unwrap_or((PaymentStatus::Succeeded, 0));
        Ok(ProviderPayment {
            id: id.to_owned(),
            status,
            amount_minor,
            currency,
            amount_refunded_minor,
            client_secret: None,
            failure_code: None,
            failure_message: None,
        })
    }
}

impl PaymentProvider for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn livemode(&self) -> bool {
        false
    }

    fn publishable_key(&self) -> Option<&str> {
        None
    }

    async fn create_customer(&self, _req: &CreateCustomer<'_>) -> ProviderResult<String> {
        Err(ProviderError::rejected("unsupported", "the fake provider has no customers"))
    }

    async fn create_payment(&self, req: &CreatePayment<'_>) -> ProviderResult<ProviderPayment> {
        if req.amount_minor < 1 {
            return Err(ProviderError::rejected("amount_too_small", "amount must be positive"));
        }
        let id = {
            let mut state = self.state();
            state
                .created
                .entry(req.idempotency_key.to_owned())
                .or_insert_with(|| format!("fake_pi_{}_{}_{}", req.amount_minor, req.currency, random_hex()))
                .clone()
        };
        tracing::info!(order_id = req.order_id, payment_id = req.payment_id, fake_payment = %id, "fake payment succeeded (no money moved)");
        self.snapshot(&id)
    }

    async fn retrieve_payment(&self, id: &str) -> ProviderResult<ProviderPayment> {
        self.snapshot(id)
    }

    async fn cancel_payment(&self, id: &str, _idempotency_key: &str) -> ProviderResult<ProviderPayment> {
        let current = self.snapshot(id)?;
        if !current.status.is_open() {
            return Err(ProviderError::rejected("payment_intent_unexpected_state", "only open payments can be cancelled"));
        }
        self.state().changed.insert(id.to_owned(), (PaymentStatus::Cancelled, 0));
        self.snapshot(id)
    }

    async fn refund_payment(&self, id: &str, amount_minor: i64, _idempotency_key: &str) -> ProviderResult<ProviderPayment> {
        let current = self.snapshot(id)?;
        if current.status != PaymentStatus::Succeeded {
            return Err(ProviderError::rejected("charge_already_refunded", "only succeeded payments can be refunded"));
        }
        let refunded = (current.amount_refunded_minor + amount_minor).min(current.amount_minor);
        let status = if refunded >= current.amount_minor { PaymentStatus::Refunded } else { PaymentStatus::Succeeded };
        self.state().changed.insert(id.to_owned(), (status, refunded));
        tracing::info!(fake_payment = %id, amount_minor, "fake refund (no money moved)");
        self.snapshot(id)
    }

    fn parse_webhook(&self, _headers: &HeaderMap, _body: &[u8]) -> ProviderResult<WebhookEvent> {
        Err(ProviderError::InvalidWebhook("the fake provider sends no webhooks"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(key: &str) -> CreatePayment<'_> {
        CreatePayment {
            amount_minor: 2500,
            currency: "EUR",
            currency_minor_unit: 2,
            customer_id: None,
            description: "order",
            idempotency_key: key,
            order_id: 1,
            payment_id: 1,
            user_id: 1,
        }
    }

    #[tokio::test]
    async fn create_is_idempotent_and_refunds_settle() {
        let fake = Fake::default();
        let first = fake.create_payment(&request("key-1")).await.unwrap();
        let retry = fake.create_payment(&request("key-1")).await.unwrap();
        let other = fake.create_payment(&request("key-2")).await.unwrap();
        assert_eq!(first.id, retry.id);
        assert_ne!(first.id, other.id);
        assert_eq!((first.status, first.amount_minor, first.currency.as_str()), (PaymentStatus::Succeeded, 2500, "EUR"));

        // Succeeded payments cannot be cancelled, only refunded
        assert!(fake.cancel_payment(&first.id, "c").await.is_err());
        let refunded = fake.refund_payment(&first.id, 2500, "r").await.unwrap();
        assert_eq!((refunded.status, refunded.amount_refunded_minor), (PaymentStatus::Refunded, 2500));
        assert!(fake.refund_payment(&first.id, 1, "r2").await.is_err());
    }

    #[test]
    fn ids_survive_a_restart() {
        assert_eq!(parse_id("fake_pi_2500_EUR_0a1b"), Some((2500, "EUR".to_owned())));
        assert_eq!(parse_id("fake_pi_2500_eur_0a1b"), None);
        assert_eq!(parse_id("fake_pi_2500_EUR_"), None);
        assert_eq!(parse_id("pi_123"), None);
    }
}
