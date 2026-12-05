//! Client identification and the global per-IP rate limit.
//!
//! The client IP comes from X-Forwarded-For only as far as we trust it: with N trusted proxy
//! hops, the N-th entry from the right is the address our outermost proxy saw. Entries
//! further left are client-supplied and ignored, so a forged header cannot dodge the limits.

use std::net::{IpAddr, SocketAddr};

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{services::rate_limiter::Decision, state::AppState, support::errors::AppError};

#[derive(Debug, Clone, Copy)]
pub struct ClientIp(pub IpAddr);

pub fn resolve_ip(headers: &HeaderMap, peer: Option<IpAddr>, trusted_hops: usize) -> IpAddr {
    let fallback = peer.unwrap_or(IpAddr::from([0, 0, 0, 0]));
    if trusted_hops == 0 {
        return fallback;
    }
    // Several X-Forwarded-For headers are one comma separated list, in order
    let hops: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    hops.len().checked_sub(trusted_hops).and_then(|i| hops.get(i)).and_then(|raw| raw.parse::<IpAddr>().ok()).unwrap_or(fallback)
}

pub async fn identify_and_throttle(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    let ip = resolve_ip(req.headers(), peer, state.config.trusted_proxy_hops);
    req.extensions_mut().insert(ClientIp(ip));

    let limit = state.config.rate_limit_per_minute;
    let decision = match state.limiter.check(&format!("ip:{ip}"), limit, 60).await {
        Ok(d) => Some(d),
        Err(e) => {
            // Fail open for general traffic; credential endpoints have their own fail-closed limits
            tracing::error!(error = %e, "global rate limiter unavailable");
            None
        }
    };

    let mut response = match decision {
        Some(d) if !d.allowed => AppError::TooManyRequests { retry_after: d.retry_after, message: None }.into_response(),
        _ => next.run(req).await,
    };
    if let Some(d) = decision {
        set_rate_headers(&mut response, d);
    }
    response
}

fn set_rate_headers(response: &mut Response, d: Decision) {
    let headers = response.headers_mut();
    headers.insert("x-ratelimit-limit", HeaderValue::from(d.limit));
    headers.insert("x-ratelimit-remaining", HeaderValue::from(d.remaining));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(xff: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", xff.parse().unwrap());
        h
    }

    #[test]
    fn takes_the_trusted_hop_not_the_spoofed_one() {
        let peer = Some("10.0.0.9".parse().unwrap());
        // client forged "1.1.1.1", our proxy appended the real address
        assert_eq!(resolve_ip(&headers("1.1.1.1, 203.0.113.7"), peer, 1).to_string(), "203.0.113.7");
        assert_eq!(resolve_ip(&headers("203.0.113.7, 10.0.0.2"), peer, 2).to_string(), "203.0.113.7");
        // no proxies trusted: the socket address wins
        assert_eq!(resolve_ip(&headers("1.1.1.1"), peer, 0).to_string(), "10.0.0.9");
        // fewer hops than trusted, or garbage: socket address
        assert_eq!(resolve_ip(&headers("1.1.1.1"), peer, 2).to_string(), "10.0.0.9");
        assert_eq!(resolve_ip(&headers("not-an-ip"), peer, 1).to_string(), "10.0.0.9");
        assert_eq!(resolve_ip(&HeaderMap::new(), peer, 1).to_string(), "10.0.0.9");
    }
}
