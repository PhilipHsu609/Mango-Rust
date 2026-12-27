use askama::Template;
use axum::{extract::State, response::Html};
use tower_sessions::Session;

use crate::{
    auth::{keep_session, User},
    error::Result,
    routes::presentation::{render_error, NavigationState},
    AppState,
};

/// Change Password page template
#[derive(Template)]
#[template(path = "change-password.html")]
struct ChangePasswordTemplate {
    nav: NavigationState,
    /// Lets password managers update the right login.
    username: String,
}

/// GET /change-password - Change password page (requires authentication)
pub async fn change_password_page(user: User) -> Result<Html<String>> {
    let template = ChangePasswordTemplate {
        nav: NavigationState::home().with_admin(user.is_admin), // No specific page active for change password
        username: user.username,
    };

    Ok(Html(template.render().map_err(render_error)?))
}

/// Request body for change password API endpoint
#[derive(serde::Deserialize, utoipa::ToSchema)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

/// POST /api/user/change-password - Change user's password (requires authentication)
/// Ends the user's other sessions.
#[utoipa::path(post, path = "/api/user/change-password", tag = "users", summary = "Change password", request_body = ChangePasswordRequest, responses((status = 200, description = "Password changed")))]
pub async fn change_password_api(
    State(state): State<AppState>,
    session: Session,
    user: User,
    axum::Json(request): axum::Json<ChangePasswordRequest>,
) -> Result<axum::http::StatusCode> {
    let token = state
        .storage
        .change_password(
            &user.username,
            &request.current_password,
            &request.new_password,
        )
        .await?;
    keep_session(&session, token).await?;

    Ok(axum::http::StatusCode::OK)
}

/// POST /api/user/logout-other-devices - End all sessions of the user but this one
#[utoipa::path(post, path = "/api/user/logout-other-devices", tag = "users", summary = "Log out other devices", responses((status = 200, description = "Other sessions ended")))]
pub async fn logout_other_devices(
    State(state): State<AppState>,
    session: Session,
    user: User,
) -> Result<axum::http::StatusCode> {
    let token = state.storage.renew_token(&user.username).await?;
    keep_session(&session, token).await?;
    tracing::info!("Ended the other sessions of user: {}", user.username);

    Ok(axum::http::StatusCode::OK)
}
