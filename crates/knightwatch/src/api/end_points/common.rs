use axum::{
    Extension,
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use axum_extra::{TypedHeader, headers};

use kw_types::api::{
    HealthResponse, LoginRequest, LoginResponse, UpdateCheckRequest, UpdateStatus,
};

use super::super::{session, utils::internal_server_error};
use crate::{
    config::{LoginOutcome, client_ip, get_settings},
    observability::history,
};

pub async fn shutdown(
    State(cancel_token): State<tokio_util::sync::CancellationToken>,
) -> &'static str {
    cancel_token.cancel();
    "Shutting down…"
}

pub async fn update_status() -> Json<UpdateStatus> {
    Json(crate::update::status())
}

pub async fn install_update() -> (StatusCode, String) {
    match crate::update::install().await {
        Ok(text) => (StatusCode::OK, text),
        Err(crate::update::InstallError::Busy) => (
            StatusCode::CONFLICT,
            "An update is already running".to_string(),
        ),
        Err(crate::update::InstallError::Failed(text)) => (StatusCode::INTERNAL_SERVER_ERROR, text),
    }
}

/// A refusal carries its reason: the dashboard shows the body.
pub async fn set_update_check(
    Json(body): Json<UpdateCheckRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    crate::update::set_enabled(body.enabled).map_err(|e| {
        tracing::error!("cannot save update_check: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn health() -> Json<HealthResponse> {
    let uptime = super::super::handlers::START_TIME
        .get()
        .map_or(0, |t| t.elapsed().as_secs());
    Json(HealthResponse {
        status: "healthy".to_string(),
        timestamp: crate::utils::now_rfc3339(),
        version: crate::utils::get_version().to_string(),
        uptime: kw_utils::format_time(uptime),
    })
}

pub async fn info() -> Json<kw_types::Info> {
    Json(crate::utils::get_info().await)
}

/// The peer address is absent when the server runs without connect info
/// (tests); such logins are not rate-limited.
pub async fn login(
    connect_info: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    request_headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, StatusCode> {
    let ip = connect_info.map(|Extension(ConnectInfo(addr))| {
        client_ip(
            addr.ip(),
            &request_headers,
            &get_settings().api.trusted_proxies,
        )
    });
    match crate::config::login(&body.username, body.password, ip).await {
        None => return Err(StatusCode::NOT_FOUND),
        Some(LoginOutcome::Success(_)) => {}
        Some(LoginOutcome::WrongCredentials) => return Err(StatusCode::UNAUTHORIZED),
        Some(LoginOutcome::TooManyAttempts) => return Err(StatusCode::TOO_MANY_REQUESTS),
    }
    let token = uuid::Uuid::new_v4().to_string();
    let user_session = session::Session::new(body.username, token.clone());
    session::get_sessions()
        .write()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .insert(user_session);
    Ok(Json(LoginResponse { token }))
}

pub async fn logout(
    TypedHeader(auth): TypedHeader<headers::Authorization<headers::authorization::Bearer>>,
) -> StatusCode {
    session::get_sessions()
        .write()
        .map_or(StatusCode::INTERNAL_SERVER_ERROR, |mut sessions| {
            sessions.remove_by_token(auth.token());
            StatusCode::OK
        })
}

pub async fn history(
    Query(query): Query<kw_types::history::HistoryQuery>,
) -> Result<Json<Vec<kw_types::event::StoredEvent>>, (StatusCode, String)> {
    history::query_history(query)
        .await
        .map(Json)
        .map_err(|err| internal_server_error(&err))
}
