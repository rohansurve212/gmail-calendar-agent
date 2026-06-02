use anyhow::{Context, Result};
use yup_oauth2::{InstalledFlowAuthenticator, InstalledFlowReturnMethod};

use crate::config::GoogleConfig;

/// Google API scopes required by this agent.
const SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/gmail.readonly",
    "https://www.googleapis.com/auth/gmail.modify",
    "https://www.googleapis.com/auth/calendar.events",
];

/// Type alias for the authenticator with the default HTTPS connector.
type DefaultAuthenticator = yup_oauth2::authenticator::Authenticator<
    yup_oauth2::hyper_rustls::HttpsConnector<
        hyper_util::client::legacy::connect::HttpConnector,
    >,
>;

/// Manages Google OAuth2 authentication.
///
/// On first run, this will open a browser for the user to authorize.
/// Subsequent runs use the cached token (auto-refreshed).
pub struct GoogleAuth {
    authenticator: DefaultAuthenticator,
}

impl GoogleAuth {
    /// Create a new authenticator from the client secret file.
    ///
    /// This reads the OAuth2 client secret JSON downloaded from
    /// Google Cloud Console and sets up the installed-app flow.
    pub async fn new(config: &GoogleConfig) -> Result<Self> {
        let secret = yup_oauth2::read_application_secret(&config.client_secret_path)
            .await
            .context(format!(
                "Failed to read client secret from {:?}",
                config.client_secret_path
            ))?;

        let authenticator = InstalledFlowAuthenticator::builder(
            secret,
            InstalledFlowReturnMethod::HTTPRedirect,
        )
        .persist_tokens_to_disk(&config.token_cache_path)
        .build()
        .await
        .context("Failed to build Google authenticator")?;

        tracing::info!("Google OAuth2 authenticator initialized");

        Ok(Self { authenticator })
    }

    /// Get a valid access token, refreshing if necessary.
    pub async fn access_token(&self) -> Result<String> {
        let token = self
            .authenticator
            .token(SCOPES)
            .await
            .context("Failed to obtain Google access token")?;

        Ok(token.token().unwrap_or("").to_string())
    }
}
