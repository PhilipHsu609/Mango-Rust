use arc_swap::ArcSwap;
use askama::Template;
use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{header, HeaderValue, Method, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Router,
};
use std::sync::Arc;
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tower_sessions::{ExpiredDeletion, Expiry, Session, SessionManagerLayer};
use tower_sessions_sqlx_store::SqliteStore;
use utoipa::OpenApi;

use crate::{
    auth::{is_logged_in, require_auth, SESSION_TOKEN_KEY},
    config::Config,
    error::Result,
    library::{media::spawn_periodic_preparation, scan::spawn_periodic_scanner, Library},
    routes::presentation::{set_base_url, NavigationState},
    routes::{
        admin::{cache, dashboard, entries, maintenance, storage, users},
        api::{catalog, media, metadata, reading, tags},
        book::{entry_options, get_book, title_options, title_sheet},
        login::{api_login, get_login, logout, post_login},
        opds::{opds_index, opds_title},
        pages::{
            account::{change_password_api, change_password_page, logout_other_devices},
            catalog::{library as library_page, list_tags_page, search_entries, view_tag_page},
            home::home,
        },
        reader::{reader, reader_continue},
        reference::{api_reference, openapi_spec, ApiDoc},
    },
    Storage,
};

/// Shared application state
#[derive(Clone)]
pub struct AppState {
    pub storage: Storage,
    pub library: Arc<ArcSwap<Library>>,
    pub config: Arc<Config>,
    pub session_store: SqliteStore,
}

// Mango's `cors` OPTIONS route applies to these roots and their descendants.
fn preflight_path(path: &str) -> bool {
    ["/api", "/uploads", "/img"].iter().any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
    })
}

async fn mango_cors(request: Request<Body>, next: Next) -> Response {
    let path = request.uri().path();
    // Deleting library files is not part of Mango's API. Without CORS headers,
    // browsers refuse cross-site DELETE preflights in every auth mode.
    if path.starts_with("/api/admin/entry-delete/") {
        return next.run(request).await;
    }
    let preflight = request.method() == Method::OPTIONS && preflight_path(path);
    let api_path = path.starts_with("/api");
    let mut response = if preflight {
        let mut response = StatusCode::OK.into_response();
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
        response
            .headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
        response
    } else {
        next.run(request).await
    };

    if preflight || (api_path && response.status() != StatusCode::NOT_FOUND) {
        let headers = response.headers_mut();
        headers.insert("access-control-allow-origin", HeaderValue::from_static("*"));
        headers.insert(
            "access-control-allow-methods",
            HeaderValue::from_static("HEAD,GET,PUT,POST,DELETE,OPTIONS"),
        );
        headers.insert(
            "access-control-allow-headers",
            HeaderValue::from_static(
                "X-Requested-With,X-HTTP-Method-Override, Content-Type, Cache-Control, Accept,Authorization",
            ),
        );
    }
    response
}

/// Session key for the day the session was last renewed, in days since 1970.
const SESSION_RENEWED_KEY: &str = "renewed";

// tower-sessions 0.11 only persists modified sessions. Renew an existing session
// on reads too, so its stored expiry and browser cookie roll together. Once a day
// is enough; renewing writes to the database, and a page loads dozens of covers.
async fn refresh_active_session(session: Session, request: Request<Body>, next: Next) -> Response {
    if session.id().is_some() && is_logged_in(&session).await {
        let today = time::OffsetDateTime::now_utc().unix_timestamp() / 86400;
        // Storing a changed value marks the session as modified.
        if let Err(error) = session.insert(SESSION_RENEWED_KEY, today).await {
            tracing::error!("Error renewing session: {}", error);
        }
    }
    next.run(request).await
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorPageTemplate {
    nav: NavigationState,
    message: String,
}

fn is_non_browser_error_path(path: &str) -> bool {
    [
        "/api", "/uploads", "/img", "/static", "/css", "/js", "/opds",
    ]
    .iter()
    .any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
    })
}

async fn browser_error_pages(
    State(state): State<AppState>,
    session: Session,
    request: Request<Body>,
    next: Next,
) -> Response {
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    if is_non_browser_error_path(&path)
        || !(response.status().is_client_error() || response.status().is_server_error())
    {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let body = to_bytes(body, 16 * 1024).await.unwrap_or_default();
    let message = std::str::from_utf8(&body)
        .ok()
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "HTTP {}: {}",
                parts.status.as_u16(),
                parts.status.canonical_reason().unwrap_or("Error")
            )
        });
    let is_admin = match session.get::<String>(SESSION_TOKEN_KEY).await {
        Ok(Some(token)) => state.storage.verify_admin(&token).await.unwrap_or(false),
        _ => false,
    };
    let nav = NavigationState {
        active: None,
        is_admin,
    };
    let html = ErrorPageTemplate { nav, message }
        .render()
        .unwrap_or_else(|_| "<!DOCTYPE html><html><body><p>Error</p></body></html>".to_owned());

    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::CONTENT_ENCODING);
    parts.headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    Response::from_parts(parts, Body::from(html))
}

/// Build and run the Axum server
pub async fn run(config: Config) -> Result<()> {
    // Initialize tracing
    tracing::info!("Starting Mango-Rust server");
    tracing::info!("Host: {}:{}", config.host, config.port);
    tracing::info!("Base URL: {}", config.base_url);
    set_base_url(&config.base_url);
    tracing::info!("Library path: {}", config.library_path.display());

    // Initialize storage (connects to database, runs migrations)
    let storage = Storage::new(&config.db_path).await?;
    storage.init_admin_if_needed().await?;
    tracing::info!("Database initialized at {}", config.db_path.display());

    // Wrap config in Arc early (needed for periodic scanner)
    let config = Arc::new(config);

    if !config.library_path.is_dir() {
        tracing::info!("The library folder does not exist, creating it");
        if let Err(error) = tokio::fs::create_dir_all(&config.library_path).await {
            tracing::error!("Failed to create the library folder: {}", error);
        }
    }

    // Initialize library scanner
    tracing::info!("Initializing library");
    let mut library = Library::new(config.library_path.clone(), storage.clone(), &config);

    // Try to load from cache first (fast)
    library.try_load_from_cache().await?;

    // Use ArcSwap for lock-free reads
    let library = Arc::new(ArcSwap::from_pointee(library));

    // Scan in the background now, also when the cache was loaded: it may be outdated.
    if config.scan_interval_minutes > 0 {
        tracing::info!(
            "Starting periodic library scanner (interval: {} minutes)",
            config.scan_interval_minutes
        );
        spawn_periodic_scanner(
            library.clone(),
            storage.clone(),
            config.clone(),
            config.scan_interval_minutes as u64,
        );
    } else {
        tracing::info!("Periodic library scanning disabled, scanning once");
        let library_clone = library.clone();
        let storage_clone = storage.clone();
        let config_clone = config.clone();
        tokio::spawn(async move {
            let start = std::time::Instant::now();
            let scan_guard = crate::library::scan::SCAN_LOCK.lock().await;
            match crate::library::scan::rescan_and_publish(
                &library_clone,
                &storage_clone,
                &config_clone,
                &scan_guard,
            )
            .await
            {
                Ok(stats) => {
                    tracing::info!(
                        "Background library scan completed in {:.2}s - {} titles, {} entries",
                        start.elapsed().as_secs_f64(),
                        stats.titles,
                        stats.entries
                    );
                }
                Err(e) => {
                    tracing::error!("Background library scan failed: {}", e);
                }
            }
        });
    }

    if config.thumbnail_generation_interval_hours > 0 {
        spawn_periodic_preparation(
            library.clone(),
            storage.clone(),
            config.thumbnail_generation_interval_hours,
        );
    }

    tracing::info!("Library initialization complete (server ready)");

    // Create session store (uses same database)
    let session_store = SqliteStore::new(storage.pool().clone());
    session_store
        .migrate()
        .await
        .map_err(|e| crate::error::Error::Internal(format!("Session migration failed: {}", e)))?;

    let expired_sessions = session_store.clone();
    tokio::spawn(async move {
        loop {
            if let Err(error) = expired_sessions.delete_expired().await {
                tracing::warn!("Failed to delete expired sessions: {}", error);
            }
            tokio::time::sleep(std::time::Duration::from_secs(86400)).await;
        }
    });

    // Create application state
    let app_state = AppState {
        storage: storage.clone(),
        library,
        config: config.clone(),
        session_store: session_store.clone(),
    };

    let session_layer = SessionManagerLayer::new(session_store)
        .with_name(format!("mango-sessid-{}", config.port))
        .with_path(config.base_url.clone())
        .with_secure(false) // Set to true in production with HTTPS
        .with_expiry(Expiry::OnInactivity(time::Duration::days(365)));

    // Build router
    let api_document = axum::body::Bytes::from(ApiDoc::openapi().to_json()?);
    let app = Router::new()
        // Public routes (no auth required)
        .route("/login", get(get_login).post(post_login))
        .route("/api", get(api_reference))
        .route("/openapi.json", get(openapi_spec))
        .route("/api/login", post(api_login))
        // Static files (no auth required)
        .nest_service("/static", ServeDir::new("static"))
        .route_service("/favicon.ico", ServeFile::new("static/favicon.ico"))
        .route_service("/robots.txt", ServeFile::new("static/robots.txt"))
        .route_service("/manifest.json", ServeFile::new("static/manifest.json"))
        // Protected routes (auth required)
        .nest(
            "/uploads",
            Router::new()
                .fallback_service(ServeDir::new(config.upload_path.clone()))
                .layer(middleware::map_response(|response: Response<_>| async {
                    media::forbid_svg_scripts(response)
                })),
        )
        .route("/", get(home))
        .route("/library", get(library_page))
        .route("/library/entries", get(search_entries))
        .route("/book/:id", get(get_book))
        .route("/book/:id/sheet", get(title_sheet))
        .route("/book/:id/options", get(title_options))
        .route("/book/:id/:eid/options", get(entry_options))
        .route("/change-password", get(change_password_page))
        .route("/logout", get(logout))
        // Tags routes
        .route("/tags", get(list_tags_page))
        .route("/tags/:tag", get(view_tag_page))
        // Admin routes (requires admin access)
        .route("/admin", get(dashboard::admin_dashboard))
        .route("/admin/storage", get(storage::storage_page))
        .route("/admin/missing", get(maintenance::missing_items_page))
        .route("/admin/user", get(users::users_page))
        .route(
            "/admin/user/edit",
            get(users::user_edit_page).post(users::user_edit_post),
        )
        .route(
            "/admin/user/edit/:username",
            post(users::user_edit_post_existing),
        )
        // Cache debug route
        .route("/debug/cache", get(cache::cache_debug_page))
        // Admin API routes
        .route("/api/admin/scan", post(maintenance::scan_library))
        .route("/api/admin/scan_progress", get(maintenance::scan_progress))
        .route("/api/admin/storage", get(storage::get_storage))
        // Cache API routes
        .route(
            "/api/cache/save-library",
            post(cache::cache_save_library_api),
        )
        .route(
            "/api/cache/load-library",
            post(cache::cache_load_library_api),
        )
        .route(
            "/api/admin/titles/missing",
            get(maintenance::get_missing_titles).delete(maintenance::delete_all_missing_titles),
        )
        .route(
            "/api/admin/titles/missing/:id",
            delete(maintenance::delete_missing_title),
        )
        .route(
            "/api/admin/entries/missing",
            get(maintenance::get_missing_entries).delete(maintenance::delete_all_missing_entries),
        )
        .route(
            "/api/admin/entries/missing/:id",
            delete(maintenance::delete_missing_entry),
        )
        .route(
            "/api/admin/entry-delete/:tid/:eid",
            get(entries::delete_preview).delete(entries::delete_entry),
        )
        .route(
            "/api/admin/users",
            get(users::get_users).post(users::create_user),
        )
        .route(
            "/api/admin/users/:username",
            patch(users::update_user).delete(users::delete_user),
        )
        .route(
            "/api/admin/user/delete/:username",
            delete(users::delete_user_api),
        )
        // Reader routes
        .route("/reader/:tid/:eid", get(reader_continue))
        .route("/reader/:tid/:eid/:page", get(reader))
        // API routes
        .route("/api/library", get(catalog::get_library))
        .route("/api/book/:tid", get(catalog::get_title))
        .route(
            "/api/sort_opt",
            get(metadata::get_sort_opt).put(metadata::update_sort_opt),
        )
        .route("/api/page/:tid/:eid/:page", get(media::get_page))
        .route("/api/cover/:tid/:eid", get(media::get_cover))
        .route("/api/download/:tid/:eid", get(media::download_entry))
        // OPDS catalog routes
        .route("/opds", get(opds_index))
        .route("/opds/book/:title_id", get(opds_title))
        // Tags API routes
        .route("/api/tags", get(tags::list_tags))
        .route("/api/tags/:tid", get(tags::get_title_tags))
        .route(
            "/api/admin/tags/:tid/:tag",
            put(tags::add_tag).delete(tags::delete_tag),
        )
        // Home page API routes
        .route(
            "/api/library/continue_reading",
            get(reading::continue_reading),
        )
        .route("/api/library/start_reading", get(reading::start_reading))
        .route("/api/library/recently_added", get(reading::recently_added))
        // Progress API
        .route("/api/progress/:tid/:page", put(reading::update_progress))
        // Dimensions API (for reader)
        .route("/api/dimensions/:tid/:eid", get(media::get_dimensions))
        // User API
        .route("/api/user/change-password", post(change_password_api))
        .route("/api/user/logout-other-devices", post(logout_other_devices))
        // Admin metadata API
        .route(
            "/api/admin/sort_title/:tid",
            put(metadata::update_sort_title),
        )
        .route(
            "/api/admin/display_name/:tid/:name",
            put(metadata::update_display_name),
        )
        .route(
            "/api/admin/upload/cover",
            post(media::upload_cover).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        // Bulk progress API
        .route(
            "/api/bulk_progress/:action/:tid",
            put(reading::bulk_progress),
        )
        // Thumbnail generation API
        .route(
            "/api/admin/thumbnail_progress",
            get(maintenance::thumbnail_progress),
        )
        .route(
            "/api/admin/generate_thumbnails",
            post(maintenance::generate_thumbnails),
        )
        // Add state and middleware
        .layer(axum::Extension(api_document))
        .layer(middleware::from_fn_with_state(
            app_state.clone(),
            require_auth,
        ))
        .layer(middleware::from_fn_with_state(
            app_state.clone(),
            browser_error_pages,
        ))
        .layer(middleware::from_fn(refresh_active_session))
        .layer(session_layer)
        .layer(TraceLayer::new_for_http())
        .layer(middleware::from_fn(mango_cors))
        .with_state(app_state);

    // Bind and serve
    let addr = format!("{}:{}", config.host, config.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("Server listening on {}", addr);
    tracing::info!("Visit http://{}{} to access Mango", addr, config.base_url);

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .map_err(|e| crate::error::Error::Internal(format!("Server error: {}", e)))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use tower_sessions::{
        session::{Id, Record},
        ExpiredDeletion, SessionStore,
    };
    use tower_sessions_sqlx_store::SqliteStore;

    /// The store compares dates as text; a mismatch would log everyone out.
    #[tokio::test]
    async fn the_cleanup_deletes_expired_sessions_only() {
        let dir = tempfile::tempdir().unwrap();
        let storage = crate::Storage::new(&dir.path().join("test.db"))
            .await
            .unwrap();
        let store = SqliteStore::new(storage.pool().clone());
        store.migrate().await.unwrap();
        for days in [-2, 2, 365] {
            let record = Record {
                id: Id::default(),
                data: Default::default(),
                expiry_date: time::OffsetDateTime::now_utc() + time::Duration::days(days),
            };
            store.save(&record).await.unwrap();
        }

        store.delete_expired().await.unwrap();

        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tower_sessions")
            .fetch_one(storage.pool())
            .await
            .unwrap();
        assert_eq!(left, 2);
    }
}
