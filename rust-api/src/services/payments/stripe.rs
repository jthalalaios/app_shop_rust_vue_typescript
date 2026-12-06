//! Stripe (PaymentIntents API, `https://api.stripe.com/v1`).
//!
//! * One PaymentIntent per local payment, with automatic payment methods: the browser confirms
//!   it with Stripe.js (cards, 3-D Secure, wallets, ...), card data never touches this server.
//! * Every POST carries an `Idempotency-Key`, so a retried call returns the first result.
//! * Errors are classified once: 4xx refusals are `Rejected` (retrying cannot help), network
//!   errors, 409 idempotency races, 429 and 5xx are `Unavailable` (retry later, same key).
//!   An authentication failure is a configuration error: logged loudly, never shown to users.
//! * Webhooks are authenticated with the `Stripe-Signature` header (HMAC-SHA256 of
//!   `<timestamp>.<raw body>` with the endpoint secret), compared in constant time, and refused
//!   outside a 5 minute window so a captured request cannot be replayed later.
//! * The secret key is only ever in the Authorization header; URLs are stripped from logged
//!   errors anyway, and response bodies are never logged.

use axum::http::HeaderMap;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Method, RequestBuilder};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::Sha256;

use super::gateway::{
    CreateCustomer, CreatePayment, PaymentProvider, ProviderError, ProviderPayment, ProviderResult, WebhookEvent,
};
use crate::{config::StripeConfig, models::payment::PaymentStatus};

/// Webhooks older (or further in the future) than this are refused: replay protection
const WEBHOOK_TOLERANCE_SECS: i64 = 300;
/// Largest amount Stripe accepts for one charge (8 digits in the minor unit)
const MAX_AMOUNT: i64 = 99_999_999;
/// A real header has one or two; anything longer is not worth hashing
const MAX_SIGNATURES: usize = 8;

/// Stripe amounts are in the currency's smallest unit, which matches ISO 4217 except for these
const ZERO_DECIMAL: [&str; 15] =
    ["BIF", "CLP", "DJF", "GNF", "JPY", "KMF", "KRW", "MGA", "PYG", "RWF", "VND", "VUV", "XAF", "XOF", "XPF"];
/// Three-decimal currencies: Stripe requires the last digit to be 0
const THREE_DECIMAL: [&str; 5] = ["BHD", "JOD", "KWD", "OMR", "TND"];
/// Stripe represents these differently from ISO 4217 (whole units in a 2-decimal amount). Not
/// offered for online payment here rather than risking a charge 100 times off.
const UNSUPPORTED: [&str; 4] = ["HUF", "ISK", "TWD", "UGX"];

type HmacSha256 = Hmac<Sha256>;

pub struct Stripe {
    http: reqwest::Client,
    config: StripeConfig,
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ApiError,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(rename = "type")]
    kind: Option<String>,
    code: Option<String>,
    decline_code: Option<String>,
    param: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct Customer {
    id: String,
}

#[derive(Deserialize)]
struct Refund {
    id: String,
    status: Option<String>,
}

#[derive(Deserialize)]
struct PaymentIntent {
    id: String,
    status: String,
    amount: i64,
    currency: String,
    client_secret: Option<String>,
    last_payment_error: Option<ApiError>,
    latest_charge: Option<LatestCharge>,
}

/// `latest_charge` is an id unless the request expanded it
#[derive(Deserialize)]
#[serde(untagged)]
enum LatestCharge {
    Expanded(Charge),
    #[allow(dead_code)]
    Id(String),
}

#[derive(Deserialize)]
struct Charge {
    amount_refunded: i64,
    refunded: bool,
}

/// Maps a PaymentIntent status. `None`: a status this integration does not know (Stripe adds
/// some over the years); treated as a protocol error, never guessed.
fn map_status(status: &str, fully_refunded: bool) -> Option<PaymentStatus> {
    Some(match status {
        "requires_payment_method" | "requires_confirmation" => PaymentStatus::Pending,
        "requires_action" => PaymentStatus::RequiresAction,
        // Manual capture is never requested; if it ever shows up, the money is not ours yet
        "processing" | "requires_capture" => PaymentStatus::Processing,
        "succeeded" if fully_refunded => PaymentStatus::Refunded,
        "succeeded" => PaymentStatus::Succeeded,
        "canceled" => PaymentStatus::Cancelled,
        _ => return None,
    })
}

impl TryFrom<PaymentIntent> for ProviderPayment {
    type Error = ProviderError;

    fn try_from(pi: PaymentIntent) -> ProviderResult<Self> {
        let (refunded_minor, fully_refunded) = match &pi.latest_charge {
            Some(LatestCharge::Expanded(charge)) => (charge.amount_refunded, charge.refunded),
            _ => (0, false),
        };
        let status = map_status(&pi.status, fully_refunded).ok_or_else(|| {
            tracing::error!(payment_intent = %pi.id, status = %pi.status, "unknown Stripe PaymentIntent status");
            ProviderError::Unavailable(format!("unknown status {}", pi.status))
        })?;
        // A decline only matters while the customer can still retry
        let failure = pi.last_payment_error.filter(|_| status == PaymentStatus::Pending);
        Ok(ProviderPayment {
            id: pi.id,
            status,
            amount_minor: pi.amount,
            currency: pi.currency.to_ascii_uppercase(),
            amount_refunded_minor: refunded_minor.max(0),
            client_secret: pi.client_secret,
            failure_code: failure
                .as_ref()
                .and_then(|e| e.decline_code.clone().or_else(|| e.code.clone()))
                .map(|c| truncate(&c, 100)),
            failure_message: failure.and_then(|e| e.message).map(|m| truncate(&m, 1000)),
        })
    }
}

fn truncate(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

/// A Stripe object id (`pi_...`), safe to put in a URL path
fn object_id<'a>(id: &'a str, prefix: &str) -> ProviderResult<&'a str> {
    let valid = id.len() <= 255
        && id.starts_with(prefix)
        && id.len() > prefix.len()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if valid { Ok(id) } else { Err(ProviderError::rejected("invalid_id", "not a Stripe object id")) }
}

/// Whether Stripe can charge `amount` (in `minor_unit` decimals of `currency`) as is
fn check_amount(currency: &str, minor_unit: i16, amount: i64) -> ProviderResult<()> {
    let unsupported = || ProviderError::rejected("currency_unsupported", "currency not supported for online payment");
    if UNSUPPORTED.contains(&currency) {
        return Err(unsupported());
    }
    let exponent = if ZERO_DECIMAL.contains(&currency) {
        0
    } else if THREE_DECIMAL.contains(&currency) {
        3
    } else {
        2
    };
    if minor_unit != exponent {
        return Err(unsupported());
    }
    if exponent == 3 && amount % 10 != 0 {
        return Err(unsupported());
    }
    if amount < 1 {
        return Err(ProviderError::rejected("amount_too_small", "amount must be positive"));
    }
    if amount > MAX_AMOUNT {
        return Err(ProviderError::rejected("amount_too_large", "amount exceeds Stripe's maximum"));
    }
    Ok(())
}

/// Verifies a `Stripe-Signature` header (`t=<unix>,v1=<hex>[,v1=<hex>...]`) against the raw
/// body. Several `v1` entries appear while a secret is being rolled: any one may match.
fn verify_signature(secret: &str, header: &str, body: &[u8], now: i64) -> ProviderResult<()> {
    let mut timestamp: Option<&str> = None;
    let mut signatures: Vec<Vec<u8>> = Vec::new();
    for part in header.split(',') {
        let Some((key, value)) = part.trim().split_once('=') else { continue };
        match key {
            "t" => timestamp = Some(value),
            // Not hex, or not a SHA-256 length: cannot match, skip it
            "v1" if signatures.len() < MAX_SIGNATURES => {
                if let Ok(bytes) = hex::decode(value)
                    && bytes.len() == 32
                {
                    signatures.push(bytes);
                }
            }
            _ => {}
        }
    }
    let timestamp = timestamp.ok_or(ProviderError::InvalidWebhook("signature header has no timestamp"))?;
    let signed_at: i64 = timestamp.parse().map_err(|_| ProviderError::InvalidWebhook("signature timestamp is not a number"))?;
    if signatures.is_empty() {
        return Err(ProviderError::InvalidWebhook("signature header has no v1 signature"));
    }
    if (now - signed_at).abs() > WEBHOOK_TOLERANCE_SECS {
        return Err(ProviderError::InvalidWebhook("signature timestamp outside the tolerance window"));
    }

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|_| ProviderError::InvalidWebhook("unusable secret"))?;
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    // verify_slice compares in constant time: no timing oracle on the expected signature
    if signatures.iter().any(|sig| mac.clone().verify_slice(sig).is_ok()) {
        Ok(())
    } else {
        Err(ProviderError::InvalidWebhook("signature mismatch"))
    }
}

/// The PaymentIntent an event is about: the object itself, or the one a charge / refund belongs to
fn payment_ref(object: &serde_json::Value) -> Option<String> {
    let field = match object.get("object")?.as_str()? {
        "payment_intent" => "id",
        "charge" | "refund" => "payment_intent",
        _ => return None,
    };
    object.get(field)?.as_str().filter(|id| object_id(id, "pi_").is_ok()).map(str::to_owned)
}

impl Stripe {
    pub fn new(http: reqwest::Client, config: StripeConfig) -> Self {
        Self { http, config }
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let mut request =
            self.http.request(method, format!("{}/v1{path}", self.config.api_url)).bearer_auth(&self.config.secret_key);
        if let Some(version) = &self.config.api_version {
            request = request.header("Stripe-Version", version);
        }
        request
    }

    fn post(&self, path: &str, idempotency_key: &str) -> RequestBuilder {
        self.request(Method::POST, path).header("Idempotency-Key", idempotency_key)
    }

    async fn send<T: DeserializeOwned>(&self, operation: &'static str, request: RequestBuilder) -> ProviderResult<T> {
        let response = request.send().await.map_err(|e| {
            let timeout = e.is_timeout();
            tracing::warn!(operation, error = %e.without_url(), timeout, "Stripe request failed");
            ProviderError::Unavailable(if timeout { "timeout" } else { "unreachable" }.into())
        })?;
        let status = response.status();
        // Stripe's request id is what their support asks for
        let request_id = response.headers().get("request-id").and_then(|v| v.to_str().ok()).unwrap_or("-").to_owned();
        let body = response.bytes().await.map_err(|e| {
            tracing::warn!(operation, %status, %request_id, error = %e.without_url(), "Stripe response unreadable");
            ProviderError::Unavailable("unreadable response".into())
        })?;

        if status.is_success() {
            return serde_json::from_slice(&body).map_err(|e| {
                tracing::error!(operation, %status, %request_id, error = %e, "unexpected Stripe response shape");
                ProviderError::Unavailable("unexpected response".into())
            });
        }

        let error = serde_json::from_slice::<ErrorEnvelope>(&body).ok().map(|e| e.error);
        let code = error.as_ref().and_then(|e| e.code.clone()).unwrap_or_else(|| format!("http_{}", status.as_u16()));
        let kind = error.as_ref().and_then(|e| e.kind.clone()).unwrap_or_default();
        let param = error.as_ref().and_then(|e| e.param.clone());
        let message = error.and_then(|e| e.message).unwrap_or_default();

        match status.as_u16() {
            401 | 403 => {
                tracing::error!(operation, %status, %request_id, %code, "Stripe refused the API key: check STRIPE_SECRET_KEY");
                Err(ProviderError::Unavailable("authentication".into()))
            }
            // 409: the same idempotency key is in flight elsewhere; 429: rate limited
            409 | 429 => {
                tracing::warn!(operation, %status, %request_id, %code, "Stripe asked to retry later");
                Err(ProviderError::Unavailable(code))
            }
            s if s >= 500 => {
                tracing::warn!(operation, %status, %request_id, %code, "Stripe server error");
                Err(ProviderError::Unavailable(code))
            }
            _ => {
                tracing::info!(operation, %status, %request_id, %code, %kind, ?param, "Stripe rejected the request");
                Err(ProviderError::Rejected { code, param, message: truncate(&message, 1000) })
            }
        }
    }
}

impl PaymentProvider for Stripe {
    fn name(&self) -> &'static str {
        "stripe"
    }

    fn livemode(&self) -> bool {
        self.config.livemode()
    }

    fn publishable_key(&self) -> Option<&str> {
        Some(&self.config.publishable_key)
    }

    async fn create_customer(&self, req: &CreateCustomer<'_>) -> ProviderResult<String> {
        let user_id = req.user_id.to_string();
        let form = [("email", req.email), ("name", req.name), ("metadata[user_id]", user_id.as_str())];
        let customer: Customer = self.send("customers.create", self.post("/customers", req.idempotency_key).form(&form)).await?;
        object_id(&customer.id, "cus_")?;
        tracing::info!(user_id = req.user_id, customer = %customer.id, "Stripe customer created");
        Ok(customer.id)
    }

    async fn create_payment(&self, req: &CreatePayment<'_>) -> ProviderResult<ProviderPayment> {
        check_amount(req.currency, req.currency_minor_unit, req.amount_minor)?;
        let (amount, currency) = (req.amount_minor.to_string(), req.currency.to_ascii_lowercase());
        let (order_id, payment_id, user_id) = (req.order_id.to_string(), req.payment_id.to_string(), req.user_id.to_string());
        let mut form: Vec<(&str, &str)> = vec![
            ("amount", amount.as_str()),
            ("currency", currency.as_str()),
            ("automatic_payment_methods[enabled]", "true"),
            ("description", req.description),
            ("metadata[order_id]", order_id.as_str()),
            ("metadata[payment_id]", payment_id.as_str()),
            ("metadata[user_id]", user_id.as_str()),
        ];
        if let Some(customer) = req.customer_id {
            form.push(("customer", object_id(customer, "cus_")?));
        }
        let pi: PaymentIntent =
            self.send("payment_intents.create", self.post("/payment_intents", req.idempotency_key).form(&form)).await?;
        ProviderPayment::try_from(pi)
    }

    async fn retrieve_payment(&self, id: &str) -> ProviderResult<ProviderPayment> {
        let path = format!("/payment_intents/{}", object_id(id, "pi_")?);
        // The latest charge tells whether (and how much) it was refunded
        let request = self.request(Method::GET, &path).query(&[("expand[]", "latest_charge")]);
        let pi: PaymentIntent = self.send("payment_intents.retrieve", request).await?;
        ProviderPayment::try_from(pi)
    }

    async fn cancel_payment(&self, id: &str, idempotency_key: &str) -> ProviderResult<ProviderPayment> {
        let path = format!("/payment_intents/{}/cancel", object_id(id, "pi_")?);
        let form = [("cancellation_reason", "abandoned"), ("expand[]", "latest_charge")];
        let pi: PaymentIntent = self.send("payment_intents.cancel", self.post(&path, idempotency_key).form(&form)).await?;
        ProviderPayment::try_from(pi)
    }

    async fn refund_payment(&self, id: &str, amount_minor: i64, idempotency_key: &str) -> ProviderResult<ProviderPayment> {
        let id = object_id(id, "pi_")?;
        if amount_minor < 1 {
            return Err(ProviderError::rejected("amount_too_small", "nothing left to refund"));
        }
        let amount = amount_minor.to_string();
        let form = [("payment_intent", id), ("amount", amount.as_str()), ("reason", "requested_by_customer")];
        let refund: Refund = self.send("refunds.create", self.post("/refunds", idempotency_key).form(&form)).await?;
        match refund.status.as_deref() {
            Some("failed" | "canceled") => {
                tracing::error!(payment_intent = %id, refund = %refund.id, status = ?refund.status, "Stripe refund failed");
                Err(ProviderError::rejected("refund_failed", "the refund failed at Stripe"))
            }
            _ => {
                tracing::info!(payment_intent = %id, refund = %refund.id, status = ?refund.status, amount_minor, "Stripe refund created");
                self.retrieve_payment(id).await
            }
        }
    }

    fn parse_webhook(&self, headers: &HeaderMap, body: &[u8]) -> ProviderResult<WebhookEvent> {
        let header = headers
            .get("stripe-signature")
            .and_then(|v| v.to_str().ok())
            .ok_or(ProviderError::InvalidWebhook("missing Stripe-Signature header"))?;
        verify_signature(&self.config.webhook_secret, header, body, chrono::Utc::now().timestamp())?;

        let payload: serde_json::Value =
            serde_json::from_slice(body).map_err(|_| ProviderError::InvalidWebhook("payload is not JSON"))?;
        let text = |field: &str| payload.get(field).and_then(|v| v.as_str());
        if text("object") != Some("event") {
            return Err(ProviderError::InvalidWebhook("payload is not an event"));
        }
        let id =
            text("id").filter(|id| object_id(id, "evt_").is_ok()).ok_or(ProviderError::InvalidWebhook("event id missing"))?;
        let event_type = text("type")
            .filter(|t| (1..=100).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_lowercase() || b == b'.' || b == b'_'))
            .ok_or(ProviderError::InvalidWebhook("event type missing"))?;
        let livemode =
            payload.get("livemode").and_then(|v| v.as_bool()).ok_or(ProviderError::InvalidWebhook("event livemode missing"))?;
        let payment_ref = payload.pointer("/data/object").and_then(payment_ref);

        Ok(WebhookEvent { id: id.to_owned(), event_type: event_type.to_owned(), livemode, payment_ref })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "whsec_test_secret";

    fn sign(secret: &str, timestamp: i64, body: &[u8]) -> String {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{timestamp}.").as_bytes());
        mac.update(body);
        hex::encode(mac.finalize().into_bytes())
    }

    #[test]
    fn genuine_webhooks_are_accepted() {
        let body = br#"{"id":"evt_1","object":"event"}"#;
        let now = 1_800_000_000;
        let header = format!("t={now},v1={}", sign(SECRET, now, body));
        assert!(verify_signature(SECRET, &header, body, now).is_ok());
        // Within the window, either side
        assert!(verify_signature(SECRET, &header, body, now + WEBHOOK_TOLERANCE_SECS).is_ok());
        assert!(verify_signature(SECRET, &header, body, now - 30).is_ok());
        // While a secret is rolled, Stripe signs with both; v0 entries are ignored
        let rolled = format!("t={now},v1={},v1={},v0=abc", "00".repeat(32), sign(SECRET, now, body));
        assert!(verify_signature(SECRET, &rolled, body, now).is_ok());
    }

    #[test]
    fn forged_altered_and_replayed_webhooks_are_refused() {
        let body = br#"{"id":"evt_1","object":"event","type":"payment_intent.succeeded"}"#;
        let now = 1_800_000_000;
        let good = sign(SECRET, now, body);
        let refused = |header: &str, body: &[u8], at: i64| verify_signature(SECRET, header, body, at).is_err();

        // Altered body
        assert!(refused(&format!("t={now},v1={good}"), br#"{"id":"evt_1","object":"event","type":"x"}"#, now));
        // Another secret
        assert!(refused(&format!("t={now},v1={}", sign("whsec_other", now, body)), body, now));
        // Replayed later / signed in the future
        assert!(refused(&format!("t={now},v1={good}"), body, now + WEBHOOK_TOLERANCE_SECS + 1));
        assert!(refused(&format!("t={now},v1={good}"), body, now - WEBHOOK_TOLERANCE_SECS - 1));
        // The timestamp is part of what is signed
        assert!(refused(&format!("t={},v1={good}", now + 1), body, now));
        // Malformed headers
        for header in ["", "v1=abc", &format!("t={now}"), &format!("t=abc,v1={good}"), &format!("t={now},v1=zz")] {
            assert!(refused(header, body, now), "{header:?}");
        }
    }

    #[test]
    fn payment_intent_statuses() {
        assert_eq!(map_status("requires_payment_method", false), Some(PaymentStatus::Pending));
        assert_eq!(map_status("requires_confirmation", false), Some(PaymentStatus::Pending));
        assert_eq!(map_status("requires_action", false), Some(PaymentStatus::RequiresAction));
        assert_eq!(map_status("processing", false), Some(PaymentStatus::Processing));
        assert_eq!(map_status("requires_capture", false), Some(PaymentStatus::Processing));
        assert_eq!(map_status("succeeded", false), Some(PaymentStatus::Succeeded));
        assert_eq!(map_status("succeeded", true), Some(PaymentStatus::Refunded));
        assert_eq!(map_status("canceled", false), Some(PaymentStatus::Cancelled));
        assert_eq!(map_status("something_new", false), None);
    }

    #[test]
    fn payment_intents_are_parsed() {
        let declined: PaymentIntent = serde_json::from_str(
            r#"{"id":"pi_1","object":"payment_intent","status":"requires_payment_method","amount":1999,"currency":"eur",
                "client_secret":"pi_1_secret_x","latest_charge":"ch_1",
                "last_payment_error":{"type":"card_error","code":"card_declined","decline_code":"insufficient_funds","message":"Your card has insufficient funds."}}"#,
        )
        .unwrap();
        let p = ProviderPayment::try_from(declined).unwrap();
        assert_eq!((p.status, p.amount_minor, p.currency.as_str()), (PaymentStatus::Pending, 1999, "EUR"));
        assert_eq!(p.failure_code.as_deref(), Some("insufficient_funds"));
        assert!(!format!("{p:?}").contains("secret"), "client secrets never reach logs");

        let refunded: PaymentIntent = serde_json::from_str(
            r#"{"id":"pi_2","status":"succeeded","amount":500,"currency":"usd","client_secret":null,
                "last_payment_error":null,"latest_charge":{"id":"ch_2","amount_refunded":500,"refunded":true}}"#,
        )
        .unwrap();
        let p = ProviderPayment::try_from(refunded).unwrap();
        assert_eq!((p.status, p.amount_refunded_minor), (PaymentStatus::Refunded, 500));
        assert!(p.failure_code.is_none());
    }

    #[test]
    fn amounts_follow_stripe_currency_rules() {
        assert!(check_amount("EUR", 2, 1999).is_ok());
        assert!(check_amount("JPY", 0, 1500).is_ok());
        assert!(check_amount("KWD", 3, 12_340).is_ok());
        // Last digit of three-decimal amounts must be 0
        assert!(check_amount("KWD", 3, 12_345).is_err());
        // Minor unit snapshot disagrees with Stripe's representation
        assert!(check_amount("JPY", 2, 1500).is_err());
        assert!(check_amount("EUR", 0, 19).is_err());
        // Represented differently by Stripe: refused rather than charged 100x off
        assert!(check_amount("HUF", 2, 100_000).is_err());
        assert!(check_amount("EUR", 2, 0).is_err());
        assert!(check_amount("EUR", 2, MAX_AMOUNT + 1).is_err());
    }

    #[test]
    fn object_ids_are_safe_path_segments() {
        assert!(object_id("pi_3Mtw", "pi_").is_ok());
        assert!(object_id("pi_", "pi_").is_err());
        assert!(object_id("pi_1/../../customers", "pi_").is_err());
        assert!(object_id("cus_1", "pi_").is_err());
        assert!(object_id(&format!("pi_{}", "a".repeat(300)), "pi_").is_err());
    }

    #[test]
    fn events_point_at_their_payment_intent() {
        let pi = serde_json::json!({"object": "payment_intent", "id": "pi_1"});
        let charge = serde_json::json!({"object": "charge", "id": "ch_1", "payment_intent": "pi_2"});
        let refund = serde_json::json!({"object": "refund", "id": "re_1", "payment_intent": "pi_3"});
        let customer = serde_json::json!({"object": "customer", "id": "cus_1"});
        let orphan_charge = serde_json::json!({"object": "charge", "id": "ch_1", "payment_intent": null});
        assert_eq!(payment_ref(&pi).as_deref(), Some("pi_1"));
        assert_eq!(payment_ref(&charge).as_deref(), Some("pi_2"));
        assert_eq!(payment_ref(&refund).as_deref(), Some("pi_3"));
        assert_eq!(payment_ref(&customer), None);
        assert_eq!(payment_ref(&orphan_charge), None);
    }
}
