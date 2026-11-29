use axum::http::StatusCode;

use kw_types::api::ScreenshotImage;

pub const fn bad_request(message: String) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, message)
}

pub const fn not_found(message: String) -> (StatusCode, String) {
    (StatusCode::NOT_FOUND, message)
}

/// The requested poll interval, or 400 if the trackers would refuse it.
pub fn poll_interval(ms: u64) -> Result<std::time::Duration, (StatusCode, String)> {
    let interval = std::time::Duration::from_millis(ms);
    crate::utils::check_poll_interval(interval).map_err(|e| bad_request(e.to_string()))?;
    Ok(interval)
}

pub fn internal_server_error(error: &crate::errors::Error) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

pub fn screenshot_to_image(screenshot: crate::screen_capture::Screenshot) -> ScreenshotImage {
    ScreenshotImage {
        data: base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            &screenshot.image,
        ),
        mime: "image/png".to_string(),
        monitor_name: screenshot.monitor_name,
        monitor_id: screenshot.monitor_id,
        width: screenshot.width,
        height: screenshot.height,
        timestamp: crate::utils::now_rfc3339(),
    }
}

pub const fn should_enable_auth(config: &crate::config::AppConfig) -> bool {
    // anything behind auth_middleware needs a way to log in
    config.args.enable_auth
        || config.args.enable_shutdown
        || config.args.allow_process_commands
        || config.args.screen_commands_active()
        || config.args.system_resources_commands_active()
        || config.args.systemd_commands_active()
        || config.args.docker_commands_active()
}
