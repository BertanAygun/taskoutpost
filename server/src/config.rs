use std::{
    ffi::OsString,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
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

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Address,
    Url,
    Hours,
    Flag,
}

/// Environment variables that override `config.json`, as (name, JSON path, kind, file variant).
const ENVIRONMENT: &[(&str, &[&str], Kind, bool)] = &[
    ("TASKOUTPOST_BIND", &["bind"], Kind::Address, false),
    ("TASKOUTPOST_PUBLIC_URL", &["public_url"], Kind::Url, false),
    (
        "TASKOUTPOST_DATABASE_DIRECTORY",
        &["database_directory"],
        Kind::Text,
        false,
    ),
    (
        "TASKOUTPOST_BOOTSTRAP_SECRET",
        &["bootstrap_secret"],
        Kind::Text,
        true,
    ),
    (
        "TASKOUTPOST_SESSION_HOURS",
        &["session_hours"],
        Kind::Hours,
        false,
    ),
    (
        "TASKOUTPOST_ALLOW_INSECURE_LOOPBACK",
        &["allow_insecure_loopback"],
        Kind::Flag,
        false,
    ),
    (
        "TASKOUTPOST_OIDC_ISSUER",
        &["oidc", "issuer"],
        Kind::Text,
        false,
    ),
    (
        "TASKOUTPOST_OIDC_CLIENT_ID",
        &["oidc", "client_id"],
        Kind::Text,
        false,
    ),
    (
        "TASKOUTPOST_OIDC_CLIENT_SECRET",
        &["oidc", "client_secret"],
        Kind::Text,
        true,
    ),
    (
        "TASKOUTPOST_OIDC_DISPLAY_NAME",
        &["oidc", "display_name"],
        Kind::Text,
        false,
    ),
];

/// Names of the configuration environment variables that would apply, for logging.
pub fn environment_overrides(env: impl Fn(&str) -> Option<OsString>) -> Vec<String> {
    ENVIRONMENT
        .iter()
        .flat_map(|(name, _, _, file)| {
            let mut names = vec![(*name).to_owned()];
            if *file {
                names.push(format!("{name}_FILE"));
            }
            names
        })
        .filter(|name| env(name).is_some())
        .collect()
}

fn apply_environment(
    config: &mut Value,
    env: &impl Fn(&str) -> Option<OsString>,
) -> anyhow::Result<()> {
    for (name, path, kind, file) in ENVIRONMENT {
        let file_name = format!("{name}_FILE");
        let text = match (env(name), file.then(|| env(&file_name)).flatten()) {
            (Some(_), Some(_)) => bail!("Set only one of {name} and {file_name}"),
            (Some(value), None) => value
                .into_string()
                .map_err(|_| anyhow::anyhow!("{name} must be valid UTF-8"))?,
            (None, Some(location)) => {
                let contents = std::fs::read_to_string(&location)
                    .with_context(|| format!("Cannot read the file named by {file_name}"))?;
                // Secret files commonly end with a newline that is not part of the secret.
                contents.trim_end_matches(['\r', '\n']).to_owned()
            }
            (None, None) => continue,
        };
        if text.trim().is_empty() {
            bail!("{name} is set but empty");
        }
        let value = match kind {
            Kind::Text => Value::String(text),
            Kind::Address => {
                text.parse::<SocketAddr>()
                    .map_err(|_| anyhow::anyhow!("{name} must be an IP address and port"))?;
                Value::String(text)
            }
            Kind::Url => {
                Url::parse(&text).map_err(|_| anyhow::anyhow!("{name} must be a URL"))?;
                Value::String(text)
            }
            Kind::Hours => Value::from(
                text.parse::<u32>()
                    .map_err(|_| anyhow::anyhow!("{name} must be a whole number of hours"))?,
            ),
            Kind::Flag => Value::Bool(match text.as_str() {
                "true" => true,
                "false" => false,
                _ => bail!("{name} must be true or false"),
            }),
        };
        let mut target = &mut *config;
        for key in &path[..path.len() - 1] {
            let object = target
                .as_object_mut()
                .context("Configuration JSON must be an object")?;
            target = object
                .entry(*key)
                .or_insert_with(|| Value::Object(Map::new()));
        }
        target
            .as_object_mut()
            .with_context(|| format!("Configuration field for {name} must be inside an object"))?
            .insert(path[path.len() - 1].to_owned(), value);
    }
    Ok(())
}

impl Config {
    /// Loads JSON settings, then applies `TASKOUTPOST_*` environment overrides.
    /// A missing file is allowed only when `required` is false.
    pub fn load(path: &Path, required: bool) -> anyhow::Result<Self> {
        Self::load_with(path, required, |name| std::env::var_os(name))
    }

    pub fn load_with(
        path: &Path,
        required: bool,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> anyhow::Result<Self> {
        let mut value = match std::fs::read(path) {
            Ok(contents) => {
                // Avoid including values in errors: the file contains secrets.
                let value: Value = serde_json::from_slice(&contents).map_err(|error| {
                    anyhow::anyhow!("Invalid configuration JSON at line {}", error.line())
                })?;
                if !value.is_object() {
                    bail!("Configuration JSON must be an object");
                }
                value
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !required => {
                Value::Object(Map::new())
            }
            Err(error) => return Err(error).context("Cannot read configuration file"),
        };
        apply_environment(&mut value, &env)?;
        let config: Self = serde_json::from_value(value).map_err(|error| {
            let message = error.to_string();
            // Field-name errors are safe to show; type errors can echo secret values.
            if message.starts_with("missing field") || message.starts_with("unknown field") {
                anyhow::anyhow!("Invalid configuration: {message}")
            } else {
                anyhow::anyhow!("Invalid configuration: a field has the wrong type or format")
            }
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
