use axum::{
    async_trait,
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{header, request::Parts, Extensions, HeaderMap, HeaderName, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use std::net::SocketAddr;
use std::str::FromStr;
use tower_sessions::{
    cookie::{Cookie, SameSite},
    session::Id,
    Session, SessionStore,
};

use crate::{error::Error, routes::presentation::url, AppState};

/// Session key for storing user token.
pub const SESSION_TOKEN_KEY: &str = "token";

/// Where a request came from, for the log. The proxy headers are only as
/// trustworthy as whoever connects, so nothing else may depend on them.
pub struct ClientAddress {
    peer: Option<SocketAddr>,
    forwarded_for: Option<String>,
}

impl ClientAddress {
    fn new(headers: &HeaderMap, extensions: &Extensions) -> Self {
        Self {
            peer: extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ConnectInfo(address)| *address),
            forwarded_for: headers
                .get("x-forwarded-for")
                .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned()),
        }
    }
}

#[async_trait]
impl<S: Send + Sync> FromRequestParts<S> for ClientAddress {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self::new(&parts.headers, &parts.extensions))
    }
}

/// Check a username and password and start a session for the user. Every way to
/// log in goes through here. Returns false for wrong credentials.
pub async fn log_in(
    state: &AppState,
    session: &Session,
    client: &ClientAddress,
    username: &str,
    password: &str,
) -> crate::error::Result<bool> {
    let ClientAddress {
        peer,
        forwarded_for,
    } = client;
    let token = match state.storage.verify_user(username, password).await {
        Ok(Some(token)) => token,
        Ok(None) => {
            tracing::warn!(?username, ?peer, ?forwarded_for, "Failed login attempt");
            return Ok(false);
        }
        Err(error) => {
            tracing::warn!(?username, ?peer, ?forwarded_for, %error, "Login refused");
            return Err(error);
        }
    };
    // A new ID, so that one planted in the browser before is worthless.
    let started = match session.cycle_id().await {
        Ok(()) => session.insert(SESSION_TOKEN_KEY, token).await,
        Err(error) => Err(error),
    };
    started.map_err(|error| Error::Internal(format!("Failed to save session: {error}")))?;
    Ok(true)
}

/// Keep this session logged in after its user got a new token.
pub async fn keep_session(session: &Session, token: String) -> crate::error::Result<()> {
    if is_logged_in(session).await {
        session
            .insert(SESSION_TOKEN_KEY, token)
            .await
            .map_err(|error| Error::Internal(format!("Failed to save session: {error}")))?;
    }
    Ok(())
}

pub async fn is_logged_in(session: &Session) -> bool {
    matches!(session.get::<String>(SESSION_TOKEN_KEY).await, Ok(Some(_)))
}

/// The cookie that holds the page a visitor asked for before logging in. Kept
/// in the browser, so that visitors without a login cannot fill the database.
fn return_path_cookie(state: &AppState, path: String, seconds: i64) -> Cookie<'static> {
    Cookie::build((format!("mango-return-{}", state.config.port), path))
        .path(url("/login"))
        .http_only(true)
        .same_site(SameSite::Strict)
        .max_age(time::Duration::seconds(seconds))
        .build()
}

/// The page to show after login, and the header that forgets it.
pub fn take_return_path(
    state: &AppState,
    headers: &HeaderMap,
) -> Option<(String, [(HeaderName, String); 1])> {
    let expired = return_path_cookie(state, String::new(), 0);
    let path = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(Cookie::split_parse_encoded)
        .filter_map(|cookie| cookie.ok())
        .find(|cookie| cookie.name() == expired.name())
        .map(|cookie| cookie.value().to_owned())?;
    // Browsers read `//` and `/\` as the start of another site's address.
    let path = if path.starts_with('/') && !path.starts_with("//") && !path.contains('\\') {
        path
    } else {
        "/".to_owned()
    };
    Some((path, [(header::SET_COOKIE, expired.to_string())]))
}

/// Authentication middleware that checks if user is logged in
/// Matches original Mango's AuthHandler
pub async fn require_auth(
    State(state): State<AppState>,
    session: Session,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if request.method() == axum::http::Method::OPTIONS || is_public_path(path) {
        return next.run(request).await;
    }

    let callback_path = path.to_owned();
    let is_opds_path = path.starts_with("/opds") || path.starts_with("/api/download");

    let authorization = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .map(str::to_owned);

    // Cookie sessions take precedence over Authorization credentials and configured identities.
    if let Ok(Some(token)) = session.get::<String>(SESSION_TOKEN_KEY).await {
        match state.storage.verify_token(&token).await {
            Ok(Some(username)) => {
                request.extensions_mut().insert(username);
                return next.run(request).await;
            }
            Ok(None) => {
                let _ = session.flush().await;
            }
            Err(error) => tracing::error!("Error verifying token: {}", error),
        }
    }

    // Mango accepts Basic credentials on any protected path and stores the token in the session.
    if let Some(credentials) = authorization
        .as_deref()
        .and_then(|value| value.strip_prefix("Basic "))
    {
        if let Some((username, password)) = basic_credentials(credentials) {
            let client = ClientAddress::new(request.headers(), request.extensions());
            match log_in(&state, &session, &client, &username, &password).await {
                Ok(true) => {
                    request.extensions_mut().insert(username);
                    return next.run(request).await;
                }
                Ok(false) => {}
                Err(error @ Error::TooManyAttempts(_)) => return error.into_response(),
                Err(error) => tracing::error!("Error verifying user: {}", error),
            }
        }
    }

    if let Some(session_id) = authorization
        .as_deref()
        .and_then(|value| value.strip_prefix("Bearer "))
    {
        match Id::from_str(session_id) {
            Ok(id) => match state.session_store.load(&id).await {
                Ok(Some(record)) => {
                    if let Some(token) = record
                        .data
                        .get(SESSION_TOKEN_KEY)
                        .and_then(serde_json::Value::as_str)
                    {
                        match state.storage.verify_token(token).await {
                            Ok(Some(username)) => {
                                request.extensions_mut().insert(username);
                                return next.run(request).await;
                            }
                            Ok(None) => {}
                            Err(error) => {
                                tracing::error!("Error verifying bearer session token: {}", error)
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => tracing::error!("Error loading bearer session: {}", error),
            },
            Err(error) => tracing::debug!("Invalid bearer session ID: {}", error),
        }
    }

    if state.config.disable_login {
        if let Some(username) =
            authenticated_configured_user(&state, &state.config.default_username).await
        {
            request.extensions_mut().insert(username);
            return next.run(request).await;
        }
    } else if !state.config.auth_proxy_header_name.is_empty() {
        let proxy = ClientAddress::new(request.headers(), request.extensions())
            .peer
            .filter(|peer| state.config.trusts_proxy(peer.ip()));
        if let Some(username) = proxy
            .and_then(|_| request.headers().get(&state.config.auth_proxy_header_name))
            .and_then(|header| header.to_str().ok())
        {
            if let Some(username) = authenticated_configured_user(&state, username).await {
                request.extensions_mut().insert(username);
                return next.run(request).await;
            }
        }
    }

    if is_opds_path {
        return (
            StatusCode::UNAUTHORIZED,
            [(
                axum::http::header::WWW_AUTHENTICATE,
                "Basic realm=\"Mango\"",
            )],
        )
            .into_response();
    }

    if path.starts_with("/api") {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    let cookie = return_path_cookie(&state, callback_path, 3600);
    (
        [(header::SET_COOKIE, cookie.encoded().to_string())],
        Redirect::to(&url("/login")),
    )
        .into_response()
}

async fn authenticated_configured_user(state: &AppState, username: &str) -> Option<String> {
    match state.storage.username_exists(username).await {
        Ok(true) => Some(username.to_owned()),
        Ok(false) => None,
        Err(error) => {
            tracing::error!("Error checking configured auth user: {}", error);
            None
        }
    }
}

/// Check if a path should skip authentication
/// Matches original AuthHandler's exclude logic
fn is_public_path(path: &str) -> bool {
    path == "/login"
        || path == "/logout"
        || path.starts_with("/api/login")
        || path.starts_with("/static/")
        || path.starts_with("/img/")
        || path.starts_with("/css/")
        || path.starts_with("/js/")
        || matches!(path, "/favicon.ico" | "/robots.txt" | "/manifest.json")
}

/// Username and password from the value of a Basic authorization header.
fn basic_credentials(encoded: &str) -> Option<(String, String)> {
    use base64::{engine::general_purpose, Engine as _};

    let decoded = general_purpose::STANDARD.decode(encoded).ok()?;
    let credentials = String::from_utf8(decoded).ok()?;
    let (username, password) = credentials.split_once(':')?;
    Some((username.to_owned(), password.to_owned()))
}

/// Username extractor that can be used as a handler parameter
/// Extracts username from request extensions (set by require_auth middleware)
pub struct Username(pub String);

#[async_trait]
impl<S> FromRequestParts<S> for Username
where
    S: Send + Sync,
{
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<String>()
            .cloned()
            .map(Username)
            .ok_or(StatusCode::UNAUTHORIZED)
    }
}

/// AdminOnly extractor that requires the authenticated user to be an admin
/// Similar to Username but also verifies admin status
pub struct AdminOnly(pub String);

#[async_trait]
impl FromRequestParts<AppState> for AdminOnly {
    type Rejection = (StatusCode, &'static str);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // First check if user is authenticated
        let username = parts
            .extensions
            .get::<String>()
            .cloned()
            .ok_or((StatusCode::UNAUTHORIZED, "Not authenticated"))?;

        // Check if user is admin
        let is_admin = state.storage.is_admin(&username).await.map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to verify admin status",
            )
        })?;

        if is_admin {
            Ok(AdminOnly(username))
        } else {
            Err((StatusCode::FORBIDDEN, "Admin access required"))
        }
    }
}

/// User extractor that provides username and admin status
/// Can be used in any authenticated handler
pub struct User {
    pub username: String,
    pub is_admin: bool,
}

#[async_trait]
impl FromRequestParts<AppState> for User {
    type Rejection = StatusCode;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // Get username from request extensions
        let username = parts
            .extensions
            .get::<String>()
            .cloned()
            .ok_or(StatusCode::UNAUTHORIZED)?;

        // Check if user is admin
        let is_admin = state
            .storage
            .is_admin(&username)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

        Ok(User { username, is_admin })
    }
}
