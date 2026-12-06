use std::{net::SocketAddr, path::PathBuf};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bind: SocketAddr,
    pub public_url: Url,
    pub database_directory: PathBuf,
    pub bootstrap_secret: String,
    pub oidc: OidcConfig,
    #[serde(default = "default_session_hours")]
    pub session_hours: u32,
    #[serde(default)]
    pub allow_insecure_loopback: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OidcConfig {
    // OIDC compares issuer strings exactly; URL normalization can add a trailing slash.
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    #[serde(default = "default_provider_name")]
    pub display_name: String,
}

fn default_session_hours() -> u32 {
    168
}

fn default_provider_name() -> String {
    "OpenID Connect".into()
}

impl Config {
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let contents = std::fs::read(path).context("Cannot read configuration file")?;
        // Avoid including deserialization values in errors: the file contains secrets.
        let config: Self = serde_json::from_slice(&contents).map_err(|error| {
            anyhow::anyhow!("Invalid configuration JSON at line {}", error.line())
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        self.validate_url(&self.public_url)?;
        let issuer = Url::parse(&self.oidc.issuer).context("OIDC issuer must be a URL")?;
        self.validate_url(&issuer)?;
        if self.public_url.path() != "/" {
            bail!("public_url must be an origin without a path");
        }
        if self.oidc.client_id.trim().is_empty() || self.oidc.client_secret.trim().is_empty() {
            bail!("OIDC client_id and client_secret must not be empty");
        }
        if self.oidc.display_name.trim().is_empty() || self.oidc.display_name.chars().count() > 100
        {
            bail!("OIDC display_name must contain 1 to 100 characters");
        }
        if self.bootstrap_secret.len() < 32 {
            bail!("bootstrap_secret must contain at least 32 bytes");
        }
        if !(1..=720).contains(&self.session_hours) {
            bail!("session_hours must be between 1 and 720");
        }
        if self.database_directory.as_os_str().is_empty() {
            bail!("database_directory must not be empty");
        }
        Ok(())
    }

    pub fn validate_url(&self, url: &Url) -> anyhow::Result<()> {
        let loopback = match url.host() {
            Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        if url.scheme() != "https"
            && !(self.allow_insecure_loopback && loopback && url.scheme() == "http")
        {
            bail!("URLs must use HTTPS; HTTP requires explicit loopback development mode");
        }
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            bail!("Configured URLs must not contain credentials, a query, or a fragment");
        }
        Ok(())
    }

    pub fn secure_cookies(&self) -> bool {
        self.public_url.scheme() == "https"
    }

    pub fn origin(&self) -> String {
        self.public_url.origin().ascii_serialization()
    }

    pub fn callback_url(&self) -> String {
        format!("{}auth/callback", self.public_url)
    }
}
