//! What pages of other sites, open in a user's browser, may do with Mango.

use axum::{
    body::Body,
    extract::State,
    http::{header, uri::Authority, HeaderMap, HeaderValue, Method, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::AppState;

// Mango's `cors` OPTIONS route applies to these roots and their descendants.
fn preflight_path(path: &str) -> bool {
    ["/api", "/uploads", "/img"].iter().any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
    })
}

pub async fn mango_cors(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    // These modes know the user without a login, so any site could act as them.
    if state.config.disable_login || !state.config.auth_proxy_header_name.is_empty() {
        return next.run(request).await;
    }
    let path = request.uri().path();
    // Deleting and moving library files is not part of Mango's API. Without CORS headers,
    // browsers refuse cross-site DELETE preflights in every auth mode.
    if path.starts_with("/api/admin/entry-delete/") || path.starts_with("/api/admin/move/") {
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

/// Refuse changes that a page of another site sends with the user's identity.
/// `SameSite` cookies do not stop other apps on the same domain, and logins by
/// proxy, Basic authentication or `disable_login` do not depend on a cookie.
pub async fn refuse_foreign_changes(request: Request<Body>, next: Next) -> Response {
    let headers = request.headers();
    // Browsers never add a bearer token themselves, and logging in through the
    // API uses no identity: Mango lets clients on other sites do both.
    let own_credentials = request.uri().path() == "/api/login"
        || header_text(headers, "authorization").is_some_and(|value| value.starts_with("Bearer "));
    let read_only = matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if read_only || own_credentials || !is_foreign(headers) {
        return next.run(request).await;
    }
    tracing::warn!(
        method = %request.method(),
        path = request.uri().path(),
        origin = ?headers.get(header::ORIGIN),
        host = ?headers.get(header::HOST),
        "Refused a change sent by another site"
    );
    (
        StatusCode::FORBIDDEN,
        "This change was sent by another site, so it was refused. If it was not, \
         the reverse proxy must pass on the Host header.",
    )
        .into_response()
}

fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// Whether a browser says that a page of another site sent the request.
/// Clients that are not browsers send neither header.
fn is_foreign(headers: &HeaderMap) -> bool {
    // Browsers leave this one out over plain HTTP.
    if let Some(site) = headers.get("sec-fetch-site") {
        return site != "same-origin" && site != "none";
    }
    let Some(origin) = headers.get(header::ORIGIN) else {
        return false;
    };
    let Ok(origin) = origin.to_str() else {
        return true;
    };
    // Other sites cannot set either header.
    !["host", "x-forwarded-host"]
        .iter()
        .filter_map(|name| header_text(headers, name))
        .any(|host| is_origin_of(origin, host))
}

fn is_origin_of(origin: &str, host: &str) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let default_port = if scheme == "https" { 443 } else { 80 };
    let address = |text: &str| {
        let authority = text.parse::<Authority>().ok()?;
        Some((
            authority.host().to_ascii_lowercase(),
            authority.port_u16().unwrap_or(default_port),
        ))
    };
    address(authority).is_some_and(|origin| address(host) == Some(origin))
}

/// Keep cookies set over HTTPS from ever being sent over plain HTTP. Only the
/// proxy knows how the browser connected.
pub async fn secure_cookies(request: Request<Body>, next: Next) -> Response {
    let https = header_text(request.headers(), "x-forwarded-proto")
        .and_then(|value| value.split(',').next())
        .is_some_and(|scheme| scheme.trim().eq_ignore_ascii_case("https"));
    let mut response = next.run(request).await;
    if https {
        for (name, value) in response.headers_mut().iter_mut() {
            if name == header::SET_COOKIE {
                let cookie = [value.as_bytes(), b"; Secure"].concat();
                if let Ok(cookie) = HeaderValue::from_bytes(&cookie) {
                    *value = cookie;
                }
            }
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn foreign(headers: &[(&'static str, &str)]) -> bool {
        let headers = headers
            .iter()
            .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
            .collect();
        is_foreign(&headers)
    }

    #[test]
    fn browsers_name_the_site_that_sent_a_request() {
        for (site, expected) in [
            ("same-origin", false),
            ("none", false),
            ("same-site", true),
            ("cross-site", true),
        ] {
            // The proxy may have changed the host; the browser knows better.
            assert_eq!(
                foreign(&[
                    ("sec-fetch-site", site),
                    ("origin", "https://a.b"),
                    ("host", "x")
                ]),
                expected
            );
        }
        assert!(!foreign(&[("host", "mango.lan")]));
    }

    #[test]
    fn the_origin_must_match_the_host_over_plain_http() {
        for (origin, host, expected) in [
            ("http://mango.lan", "mango.lan", false),
            ("http://Mango.lan", "mango.lan:80", false),
            ("https://mango.lan", "mango.lan:443", false),
            ("http://192.168.1.2:9000", "192.168.1.2:9000", false),
            ("http://[::1]:9000", "[::1]:9000", false),
            ("http://192.168.1.2:8080", "192.168.1.2:9000", true),
            ("http://192.168.1.2:8080", "192.168.1.2", true),
            ("http://other.lan", "mango.lan", true),
            ("http://mango.lan.evil.example", "mango.lan", true),
            ("null", "null", true),
            ("", "mango.lan", true),
        ] {
            assert_eq!(
                foreign(&[("origin", origin), ("host", host)]),
                expected,
                "{origin} {host}"
            );
        }
        let forwarded = [
            ("origin", "http://mango.lan"),
            ("host", "backend"),
            ("x-forwarded-host", "mango.lan"),
        ];
        assert!(!foreign(&forwarded));
    }
}
