/// Bot tokens and webhook urls, in `secrets.json` (webhook urls carry secrets too).
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Secrets {
    pub telegram_token: Option<String>,
    #[serde(default)]
    pub slack_bot_token: Option<String>,
    #[serde(default)]
    pub slack_app_token: Option<String>,
    #[serde(default)]
    pub webhook_urls: Vec<String>,
}

// hand-written so `{:?}` never prints the bot token or webhook urls (Slack and
// Discord urls carry their secret in the url itself)
impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Secrets")
            .field(
                "telegram_token",
                &self.telegram_token.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "slack_bot_token",
                &self.slack_bot_token.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "slack_app_token",
                &self.slack_app_token.as_ref().map(|_| "[redacted]"),
            )
            .field("webhook_urls", &self.webhook_urls.len())
            .finish()
    }
}

impl super::store::JsonStore for Secrets {
    const NAME: &'static str = "secrets";
    fn path() -> Option<std::path::PathBuf> {
        super::paths::config_file_path("secrets.json")
    }
}
