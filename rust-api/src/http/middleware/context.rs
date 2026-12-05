//! Per-request context: the caller's language (`Accept-Language`) and the request id, made
//! available to everything the request runs (errors render in the caller's language).

use axum::{
    extract::Request,
    http::{HeaderValue, header},
    middleware::Next,
    response::Response,
};

use crate::support::i18n::{self, Locale, RequestContext};

pub async fn request_context(req: Request, next: Next) -> Response {
    let locale = Locale::from_accept_language(req.headers().get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()));
    let request_id = req.headers().get("x-request-id").and_then(|v| v.to_str().ok()).map(str::to_owned);
    let mut response = i18n::scope(RequestContext { locale, request_id }, next.run(req)).await;
    // Caches and clients learn which language the body is in
    response.headers_mut().insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(locale.as_str()));
    response.headers_mut().append(header::VARY, HeaderValue::from_static("accept-language"));
    response
}
