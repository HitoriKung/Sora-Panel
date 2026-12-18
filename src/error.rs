use axum::{http::StatusCode, response::{IntoResponse, Response}, Json};
use serde_json::{json, Value};

#[derive(Debug)]
pub enum E {
    Http(StatusCode, String),
    Internal(anyhow::Error),
}
pub type R = Result<Json<Value>, E>;

pub fn bad(m: impl Into<String>) -> E { E::Http(StatusCode::BAD_REQUEST, m.into()) }
pub fn not_found(m: impl Into<String>) -> E { E::Http(StatusCode::NOT_FOUND, m.into()) }
pub fn forbidden(m: impl Into<String>) -> E { E::Http(StatusCode::FORBIDDEN, m.into()) }
pub fn ok() -> R { Ok(Json(json!({"ok": true}))) }

impl E {
    pub fn message(&self) -> String {
        match self { E::Http(_, m) => m.clone(), E::Internal(e) => format!("{e:#}") }
    }
}
impl<T: Into<anyhow::Error>> From<T> for E {
    fn from(e: T) -> Self { E::Internal(e.into()) }
}
impl IntoResponse for E {
    fn into_response(self) -> Response {
        let (s, m) = match self {
            E::Http(s, m) => (s, m),
            E::Internal(e) => {
                tracing::error!("{e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on the server. Details are in the panel log.".into())
            }
        };
        (s, Json(json!({"error": m}))).into_response()
    }
}
