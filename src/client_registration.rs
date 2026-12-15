//! Bounded registration of a configured public profile, not an administrative DCR API.
use super::{no_store, App, Arc, Json, Response, State, StatusCode};
use axum::{extract::rejection::JsonRejection, response::IntoResponse};
use serde::Deserialize;
use serde_json::json;

pub const CALLBACK: &str = "https://chatgpt.com/connector_platform_oauth_redirect";
const PROFILES: &[(&str, &str)] = &[("clockify", "clockify-chatgpt")];

/// Integration served by a registered public profile, if that profile is enabled.
pub fn integration_for(app: &App, client_id: &str) -> Option<&'static str> {
    PROFILES.iter().find(|(id, client)| *client == client_id && app.cfg.integrations.contains_key(*id))
        .map(|(id, _)| *id)
}

pub fn available(app: &App) -> bool {
    app.cfg.bundled && PROFILES.iter().any(|(id, _)| app.cfg.integrations.contains_key(*id))
}

#[derive(Deserialize)]
pub struct Registration {
    redirect_uris: Vec<String>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
    token_endpoint_auth_method: Option<String>,
    scope: Option<String>,
}

fn invalid(error: &str) -> Response {
    no_store((StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response())
}

pub async fn register(
    State(app): State<Arc<App>>,
    request: Result<Json<Registration>, JsonRejection>,
) -> Response {
    if !available(&app) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(Json(req)) = request else {
        return invalid("invalid_client_metadata");
    };
    if req.redirect_uris.len() != 1 || req.redirect_uris[0] != CALLBACK {
        return invalid("invalid_redirect_uri");
    }
    if req.token_endpoint_auth_method.as_deref().is_some_and(|m| m != "none")
        || req.response_types.as_ref().is_some_and(|v| v.len() != 1 || v[0] != "code")
        || req.grant_types.as_ref().is_some_and(|v|
            !v.iter().any(|g| g == "authorization_code") ||
            v.iter().any(|g| g != "authorization_code" && g != "refresh_token"))
    {
        return invalid("invalid_client_metadata");
    }
    let enabled: Vec<_> = PROFILES.iter().filter_map(|(id, client_id)|
        app.cfg.integrations.get(*id).map(|integration| (*client_id, integration.scope.as_str()))
    ).collect();
    let selected = match req.scope.as_deref() {
        Some(scope) => {
            // ChatGPT adds the standard openid and offline_access scopes to the
            // integration scope; Keycloak allows exactly these on the profile.
            let requested: Vec<_> = scope.split_ascii_whitespace()
                .filter(|s| *s != "openid" && *s != "offline_access").collect();
            enabled.iter().find(|(_, allowed)| requested.as_slice() == [*allowed])
        },
        None if enabled.len() == 1 => enabled.first(),
        None => None,
    };
    let Some((client_id, scope)) = selected else {
        return invalid("invalid_scope");
    };
    // These are public identifiers, not credentials or proof of ChatGPT's identity.
    // Keycloak binds each profile to one callback and resource, requires login +
    // consent and PKCE S256, and never enables service accounts or password grants.
    no_store((StatusCode::CREATED, Json(json!({
        "client_id": client_id,
        "client_name": "ChatGPT",
        "redirect_uris": [CALLBACK],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "scope": scope
    }))).into_response())
}
