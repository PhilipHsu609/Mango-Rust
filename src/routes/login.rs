use askama::Template;
use axum::{
    extract::{
        rejection::{FormRejection, JsonRejection},
        State,
    },
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect},
    Form, Json,
};
use serde::Deserialize;
use serde_json::json;
use tower_sessions::Session;

use crate::{
    auth::{log_in, take_return_path, ClientAddress},
    error::{Error, Result},
    routes::presentation::{render_error, url},
    AppState,
};

/// Login page template
#[derive(Template)]
#[template(path = "login.html")]
struct LoginTemplate;

/// Login form data
#[derive(Deserialize, utoipa::ToSchema)]
pub struct LoginForm {
    username: String,
    password: String,
}

/// GET /login - Show login page
pub async fn get_login() -> Result<Html<String>> {
    Ok(Html(LoginTemplate.render().map_err(render_error)?))
}

/// POST /login - Process login
pub async fn post_login(
    State(state): State<AppState>,
    session: Session,
    client: ClientAddress,
    headers: HeaderMap,
    form: std::result::Result<Form<LoginForm>, FormRejection>,
) -> Result<axum::response::Response> {
    let Form(form) = match form {
        Ok(form) => form,
        Err(_) => return Ok(Redirect::to(&url("/login")).into_response()),
    };

    match log_in(&state, &session, &client, &form.username, &form.password).await {
        Ok(true) => {
            tracing::info!("User {} logged in successfully", form.username);
            Ok(match take_return_path(&state, &headers) {
                Some((path, forget)) => (forget, Redirect::to(&url(&path))).into_response(),
                None => Redirect::to(&url("/")).into_response(),
            })
        }
        Ok(false) => Ok(Redirect::to(&url("/login")).into_response()),
        // The page explains the wait.
        Err(Error::TooManyAttempts(seconds)) => {
            Ok(Redirect::to(&url(&format!("/login?wait={seconds}"))).into_response())
        }
        Err(error) => Err(error),
    }
}

/// POST /api/login - Authenticate using Mango's JSON API contract.
#[utoipa::path(post, path = "/api/login", tag = "users", summary = "Log in", request_body = LoginForm, responses((status = 200, description = "Login succeeded"), (status = 403, description = "Login failed"), (status = 429, description = "Too many wrong passwords; try again later")))]
pub async fn api_login(
    State(state): State<AppState>,
    session: Session,
    client: ClientAddress,
    request: std::result::Result<Json<LoginForm>, JsonRejection>,
) -> impl IntoResponse {
    let Json(form) = match request {
        Ok(request) => request,
        Err(error) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({"success": false, "error": error.body_text()})),
            )
                .into_response()
        }
    };

    match log_in(&state, &session, &client, &form.username, &form.password).await {
        Ok(true) => {}
        Ok(false) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({"success": false, "error": "Nil assertion failed"})),
            )
                .into_response()
        }
        Err(error) => {
            let status = match error {
                Error::TooManyAttempts(_) => StatusCode::TOO_MANY_REQUESTS,
                _ => StatusCode::FORBIDDEN,
            };
            return (
                status,
                Json(json!({"success": false, "error": error.to_string()})),
            )
                .into_response();
        }
    }

    if let Err(error) = session.save().await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"success": false, "error": error.to_string()})),
        )
            .into_response();
    }
    let is_admin = match state.storage.is_admin(&form.username).await {
        Ok(is_admin) => is_admin,
        Err(error) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({"success": false, "error": error.to_string()})),
            )
                .into_response()
        }
    };
    let Some(session_id) = session.id() else {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"success": false, "error": "Session ID unavailable"})),
        )
            .into_response();
    };

    (
        StatusCode::OK,
        Json(json!({
            "success": true,
            "session_id": session_id.to_string(),
            "is_admin": is_admin
        })),
    )
        .into_response()
}

/// GET /logout - Clear session and redirect to login
pub async fn logout(session: Session) -> Redirect {
    // Clear session
    let _ = session.flush().await;
    tracing::info!("User logged out");
    Redirect::to(&url("/login"))
}
