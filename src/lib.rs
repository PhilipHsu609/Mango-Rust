pub mod auth;
pub mod config;
mod cross_site;
pub mod library;
mod passwords;
pub mod routes;
pub mod server;
pub mod storage;

// Re-exports
pub use config::Config;
pub use library::Library;
pub(crate) use routes::presentation::base_url;
pub use server::AppState;
pub use storage::Storage;

// Common types and utilities
pub mod error {
    use axum::{
        http::StatusCode,
        response::{IntoResponse, Response},
    };

    pub type Result<T> = std::result::Result<T, Error>;

    #[derive(Debug, thiserror::Error)]
    pub enum Error {
        #[error("Database error: {0}")]
        Database(#[from] sqlx::Error),

        #[error("IO error: {0}")]
        Io(#[from] std::io::Error),

        #[error("Archive error: {0}")]
        Archive(#[from] compress_tools::Error),

        #[error("JSON error: {0}")]
        Json(#[from] serde_json::Error),

        #[error("Cache serialization failed: {0}")]
        CacheSerialization(String),

        #[error("Config error: {0}")]
        Config(String),

        #[error("Not found: {0}")]
        NotFound(String),

        #[error("{0}")]
        BadRequest(String),

        #[error("Conflict: {0}")]
        Conflict(String),

        #[error("Forbidden: {0}")]
        Forbidden(String),

        #[error("Too many attempts. Try again in {}.", if *.0 > 90 { format!("{} minutes", .0.div_ceil(60)) } else { format!("{} seconds", .0) })]
        TooManyAttempts(u64),

        #[error("Internal server error: {0}")]
        Internal(String),
    }

    impl IntoResponse for Error {
        fn into_response(self) -> Response {
            let status = match &self {
                Error::NotFound(_) => StatusCode::NOT_FOUND,
                Error::BadRequest(_) => StatusCode::BAD_REQUEST,
                Error::Conflict(_) => StatusCode::CONFLICT,
                Error::Forbidden(_) => StatusCode::FORBIDDEN,
                Error::TooManyAttempts(_) => StatusCode::TOO_MANY_REQUESTS,
                Error::Database(_)
                | Error::Io(_)
                | Error::Internal(_)
                | Error::Archive(_)
                | Error::Json(_)
                | Error::CacheSerialization(_) => StatusCode::INTERNAL_SERVER_ERROR,
                Error::Config(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };

            (status, self.to_string()).into_response()
        }
    }
}
