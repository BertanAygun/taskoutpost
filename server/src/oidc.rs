use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use openidconnect::{
    AccessTokenHash, AuthorizationCode, ClientId, ClientSecret, EndpointMaybeSet, EndpointNotSet,
    EndpointSet, Nonce, OAuth2TokenResponse, PkceCodeVerifier, RedirectUrl, TokenResponse,
    core::{CoreClient, CoreProviderMetadata},
};

use crate::config::Config;

pub type DiscoveredClient = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

pub struct Oidc {
    pub client: DiscoveredClient,
    http: reqwest::Client,
}

pub struct Identity {
    pub subject: String,
    pub display_name: String,
    pub email: String,
}

impl Oidc {
    pub async fn discover(config: &Config) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()?;
        let issuer = openidconnect::IssuerUrl::new(config.oidc.issuer.clone())?;
        let metadata = CoreProviderMetadata::discover_async(issuer, &http)
            .await
            .map_err(|_| anyhow!("OIDC discovery failed; check issuer URL and connectivity"))?;
        Self::from_metadata(config, metadata, http)
    }

    pub fn from_metadata(
        config: &Config,
        metadata: CoreProviderMetadata,
        http: reqwest::Client,
    ) -> anyhow::Result<Self> {
        config.validate_url(metadata.authorization_endpoint().url())?;
        config.validate_url(metadata.jwks_uri().url())?;
        let token_endpoint = metadata
            .token_endpoint()
            .context("OIDC provider has no token endpoint")?;
        config.validate_url(token_endpoint.url())?;
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(config.oidc.client_id.clone()),
            Some(ClientSecret::new(config.oidc.client_secret.clone())),
        )
        .set_redirect_uri(RedirectUrl::new(config.callback_url())?);
        Ok(Self { client, http })
    }

    pub async fn identity(
        &self,
        config: &Config,
        code: String,
        verifier: String,
        nonce: String,
    ) -> anyhow::Result<Identity> {
        // Providers can rotate signing keys without restarting this application.
        let metadata = CoreProviderMetadata::discover_async(
            openidconnect::IssuerUrl::new(config.oidc.issuer.clone())?,
            &self.http,
        )
        .await
        .map_err(|_| anyhow!("OIDC discovery refresh failed"))?;
        let refreshed = Self::from_metadata(config, metadata, self.http.clone())?;
        let client = &refreshed.client;
        let response = client
            .exchange_code(AuthorizationCode::new(code))?
            .set_pkce_verifier(PkceCodeVerifier::new(verifier))
            .request_async(&self.http)
            .await
            .map_err(|_| anyhow!("OIDC token exchange failed"))?;
        let token = response.id_token().context("Missing ID token")?;
        let validator = client.id_token_verifier();
        let claims = token
            .claims(&validator, &Nonce::new(nonce))
            .map_err(|_| anyhow!("ID token validation failed"))?;
        if let Some(expected) = claims.access_token_hash() {
            let actual = AccessTokenHash::from_token(
                response.access_token(),
                token.signing_alg()?,
                token.signing_key(&validator)?,
            )?;
            if actual != *expected {
                bail!("Access token hash validation failed");
            }
        }
        let email = claims
            .email()
            .context("Provider did not supply email")?
            .as_str();
        if email.trim().is_empty() || email.len() > 320 {
            bail!("Provider supplied an invalid email");
        }
        let name = claims
            .name()
            .and_then(|names| names.get(None))
            .map(|name| name.as_str())
            .or_else(|| claims.preferred_username().map(|name| name.as_str()))
            .unwrap_or(email)
            .trim();
        let name: String = name.chars().take(100).collect();
        Ok(Identity {
            subject: claims.subject().as_str().to_owned(),
            display_name: if name.is_empty() {
                email.chars().take(100).collect()
            } else {
                name
            },
            email: email.to_owned(),
        })
    }
}
