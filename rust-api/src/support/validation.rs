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

use super::errors::{AppError, FieldErrors};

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
            JsonRejection::MissingJsonContentType(_) => {
                AppError::BadRequest("Expected a JSON body (Content-Type: application/json).".into())
            }
            // Wrong type / missing field: say which, without echoing the payload
            JsonRejection::JsonDataError(e) => AppError::field("body", e.body_text()),
            _ => AppError::BadRequest("Malformed JSON body.".into()),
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
        let Query(mut value) =
            Query::<T>::from_request_parts(parts, state).await.map_err(|e| AppError::field("query", e.body_text()))?;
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
                let messages = list.iter().map(|e| {
                    e.message.clone().unwrap_or_else(|| Cow::Owned(format!("The {path} field is invalid."))).into_owned()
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
    fn like_wildcards_are_escaped() {
        assert_eq!(escape_like(r"50%_off\"), r"50\%\_off\\");
        assert_eq!(escape_like("plain"), "plain");
    }
}
