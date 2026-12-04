//! Form requests: `ValidatedJson<T>` / `ValidatedQuery<T>` deserialize, normalise
//! (`FormRequest::prepare`, Laravel's prepareForValidation) and validate the input before the
//! handler runs. Malformed input becomes a 400/422 in the standard error shape.

use std::borrow::Cow;

use axum::{
    extract::{FromRequest, FromRequestParts, Query, Request, rejection::JsonRejection},
    http::request::Parts,
};
use serde::de::DeserializeOwned;
use validator::{Validate, ValidationErrors, ValidationErrorsKind};

use super::{
    errors::{AppError, FieldErrors},
    i18n::Msg,
};

pub trait FormRequest: DeserializeOwned + Validate {
    /// Normalise input before validation (trim strings, lower-case emails, ...)
    fn prepare(&mut self) {}
}

pub struct ValidatedJson<T>(pub T);
pub struct ValidatedQuery<T>(pub T);

impl<S, T> FromRequest<S> for ValidatedJson<T>
where
    S: Send + Sync,
    T: FormRequest,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let axum::Json(mut value) = axum::Json::<T>::from_request(req, state).await.map_err(|rejection| match rejection {
            JsonRejection::MissingJsonContentType(_) => AppError::BadRequest(Msg::new("validation.json_expected")),
            // Wrong type / missing / unknown field: serde names the field, never echoes the payload
            JsonRejection::JsonDataError(e) => {
                AppError::field("body", Msg::new("validation.body_invalid").arg("detail", e.body_text()))
            }
            _ => AppError::BadRequest(Msg::new("validation.json_malformed")),
        })?;
        value.prepare();
        value.validate().map_err(into_app_error)?;
        Ok(Self(value))
    }
}

impl<S, T> FromRequestParts<S> for ValidatedQuery<T>
where
    S: Send + Sync,
    T: FormRequest,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(mut value) = Query::<T>::from_request_parts(parts, state)
            .await
            .map_err(|e| AppError::field("query", Msg::new("validation.query_invalid").arg("detail", e.body_text())))?;
        value.prepare();
        value.validate().map_err(into_app_error)?;
        Ok(Self(value))
    }
}

pub fn into_app_error(errors: ValidationErrors) -> AppError {
    let mut out = FieldErrors::new();
    flatten(&errors, "", &mut out);
    AppError::Validation(out)
}

fn flatten(errors: &ValidationErrors, prefix: &str, out: &mut FieldErrors) {
    for (field, kind) in errors.errors() {
        let path = if prefix.is_empty() { field.to_string() } else { format!("{prefix}.{field}") };
        match kind {
            ValidationErrorsKind::Field(list) => {
                // Rule messages are catalog keys (`message = "validation.…"`); a rule without one
                // gets the generic "invalid" message naming the field
                let messages = list.iter().map(|e| match &e.message {
                    Some(key) => Msg::new(Cow::Owned(key.clone().into_owned())),
                    None => Msg::new("validation.invalid").arg("field", &path),
                });
                out.entry(path.clone()).or_default().extend(messages);
            }
            ValidationErrorsKind::Struct(inner) => flatten(inner, &path, out),
            ValidationErrorsKind::List(items) => {
                for (index, inner) in items {
                    flatten(inner, &format!("{path}.{index}"), out);
                }
            }
        }
    }
}

/// Trims surrounding whitespace in place
pub fn trim(value: &mut String) {
    let trimmed = value.trim();
    if trimmed.len() != value.len() {
        *value = trimmed.to_owned();
    }
}

/// Trims an optional string; an empty result becomes `None`
pub fn trim_opt(value: &mut Option<String>) {
    if let Some(v) = value.as_mut() {
        trim(v);
        if v.is_empty() {
            *value = None;
        }
    }
}

/// User-typed free text (chat, support): drops control and invisible formatting characters
/// (bidi overrides that can disguise text, zero-width tricks), keeps line breaks and tabs,
/// collapses more than two consecutive blank lines, and trims. Length rules run afterwards,
/// so a message of only whitespace becomes empty and is rejected.
pub fn sanitize_text(value: &mut String) {
    let mut out = String::with_capacity(value.len());
    let mut newlines = 0;
    for ch in value.chars() {
        // ZWJ / ZWNJ (U+200C/D) stay: emoji sequences and some scripts need them
        let invisible =
            matches!(ch, '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}');
        if ch == '\r' || invisible || (ch.is_control() && ch != '\n' && ch != '\t') {
            continue;
        }
        if ch == '\n' {
            newlines += 1;
            if newlines > 2 {
                continue;
            }
        } else {
            newlines = 0;
        }
        out.push(ch);
    }
    *value = out.trim().to_owned();
}

/// Escapes LIKE / ILIKE wildcards so user input is matched literally
pub fn escape_like(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    for ch in term.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_text_is_sanitized() {
        let mut s = "  hi\u{202E}there\u{0007}\r\n\n\n\n\nbye\t!  ".to_owned();
        sanitize_text(&mut s);
        assert_eq!(s, "hithere\n\nbye\t!");
        let mut blank = " \u{200B} \n ".to_owned();
        sanitize_text(&mut blank);
        assert!(blank.is_empty());
    }

    #[test]
    fn like_wildcards_are_escaped() {
        assert_eq!(escape_like(r"50%_off\"), r"50\%\_off\\");
        assert_eq!(escape_like("plain"), "plain");
    }
}
