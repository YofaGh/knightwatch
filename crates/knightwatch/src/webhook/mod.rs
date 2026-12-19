mod dispatcher;
mod target;

#[cfg(test)]
mod target_tests;

pub use target::WebhookTarget;

use crate::prelude::*;

/// `flag_urls` are the `--webhook` urls; stored ones come from the secrets.
pub fn init_webhook_dispatcher(
    cancel_token: tokio_util::sync::CancellationToken,
    flag_urls: &[String],
) {
    if !get_settings().webhooks.enabled {
        return;
    }
    let mut raw_urls = get_secrets().webhook_urls.clone();
    raw_urls.extend_from_slice(flag_urls);
    raw_urls.dedup();
    if raw_urls.is_empty() {
        return;
    }

    let targets: Vec<WebhookTarget> = raw_urls
        .iter()
        .filter_map(|u| match WebhookTarget::parse(u) {
            Ok(t) => Some(t),
            Err(e) => {
                warn!("webhook: invalid url `{u}`: {e}");
                None
            }
        })
        .collect();

    if targets.is_empty() {
        return;
    }
    info!(
        count = targets.len(),
        urls = targets
            .iter()
            .map(|t| t.url.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        "starting webhook dispatcher"
    );
    tokio::spawn(dispatcher::run_dispatcher(targets, cancel_token));
}
