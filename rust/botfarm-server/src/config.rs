use rand::Rng as _;
use std::{net::SocketAddr, path::PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MailMode {
    Development,
    Resend,
}

#[derive(Clone)]
pub struct ServerConfig {
    pub bind: SocketAddr,
    pub public_dir: PathBuf,
    pub database_url: String,
    pub authentication_required: bool,
    pub trust_proxy_headers: bool,
    pub mail_mode: MailMode,
    pub resend_api_url: url::Url,
    pub resend_api_key: String,
    pub resend_from: String,
    token_key: [u8; 32],
}

impl ServerConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        let bind = std::env::var("BOTFARM_BIND")
            .unwrap_or_else(|_| "127.0.0.1:5001".into())
            .parse()
            .map_err(|error| anyhow::anyhow!("invalid BOTFARM_BIND: {error}"))?;
        let public_dir = std::env::var_os("BOTFARM_PUBLIC_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("client/public"));
        let database_url = std::env::var("BOTFARM_DATABASE_URL")
            .unwrap_or_else(|_| "sqlite://botfarm.sqlite?mode=rwc".into());
        let authentication_required = env_bool("BOTFARM_AUTH_REQUIRED", false)?;
        let trust_proxy_headers = env_bool("BOTFARM_TRUST_PROXY_HEADERS", false)?;
        let mail_mode = match std::env::var("BOTFARM_MAIL_MODE")
            .unwrap_or_else(|_| "development".into())
            .to_ascii_lowercase()
            .as_str()
        {
            "development" => MailMode::Development,
            "resend" => MailMode::Resend,
            value => {
                anyhow::bail!("invalid BOTFARM_MAIL_MODE {value:?}; expected development or resend")
            }
        };
        let resend_api_url = parse_resend_url(
            &std::env::var("BOTFARM_RESEND_API_URL")
                .unwrap_or_else(|_| "https://api.resend.com/emails".into()),
        )?;
        let resend_api_key = std::env::var("BOTFARM_RESEND_API_KEY").unwrap_or_default();
        let resend_from = std::env::var("BOTFARM_RESEND_FROM").unwrap_or_default();
        let token_key = match std::env::var("BOTFARM_AUTH_TOKEN_SECRET") {
            Ok(value) => parse_token_key(&value)?,
            Err(_) if authentication_required => anyhow::bail!(
                "BOTFARM_AUTH_TOKEN_SECRET is required when BOTFARM_AUTH_REQUIRED=true; provide 32 random bytes encoded as 64 hexadecimal characters"
            ),
            Err(_) => {
                let mut key = [0_u8; 32];
                rand::rng().fill(&mut key);
                tracing::warn!(
                    "BOTFARM_AUTH_TOKEN_SECRET is unset; generated a temporary local key, so login sessions will not survive a restart"
                );
                key
            }
        };
        let config = Self {
            bind,
            public_dir,
            database_url,
            authentication_required,
            trust_proxy_headers,
            mail_mode,
            resend_api_url,
            resend_api_key,
            resend_from,
            token_key,
        };
        config.validate()?;
        Ok(config)
    }

    pub fn for_test(database_url: String, token_key: [u8; 32]) -> Self {
        Self {
            bind: "127.0.0.1:0".parse().expect("test bind address"),
            public_dir: PathBuf::from("client/public"),
            database_url,
            authentication_required: true,
            trust_proxy_headers: false,
            mail_mode: MailMode::Development,
            resend_api_url: "https://api.resend.com/emails"
                .parse()
                .expect("static Resend URL"),
            resend_api_key: String::new(),
            resend_from: String::new(),
            token_key,
        }
    }

    pub const fn token_key(&self) -> &[u8; 32] {
        &self.token_key
    }

    fn validate(&self) -> anyhow::Result<()> {
        if self.mail_mode == MailMode::Resend {
            if self.resend_api_key.trim().is_empty() {
                anyhow::bail!("BOTFARM_RESEND_API_KEY is required in Resend mail mode");
            }
            if self.resend_from.trim().is_empty() {
                anyhow::bail!("BOTFARM_RESEND_FROM is required in Resend mail mode");
            }
        }
        if self.authentication_required
            && !self.bind.ip().is_loopback()
            && self.mail_mode == MailMode::Development
        {
            anyhow::bail!(
                "development OTP delivery is restricted to loopback; set BOTFARM_MAIL_MODE=resend for a public listener"
            );
        }
        Ok(())
    }
}

impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServerConfig")
            .field("bind", &self.bind)
            .field("public_dir", &self.public_dir)
            .field("database_url", &self.database_url)
            .field("authentication_required", &self.authentication_required)
            .field("trust_proxy_headers", &self.trust_proxy_headers)
            .field("mail_mode", &self.mail_mode)
            .field("resend_api_url", &self.resend_api_url)
            .field("resend_api_key", &"[REDACTED]")
            .field("resend_from", &self.resend_from)
            .field("token_key", &"[REDACTED]")
            .finish()
    }
}

fn env_bool(name: &str, default: bool) -> anyhow::Result<bool> {
    match std::env::var(name) {
        Err(_) => Ok(default),
        Ok(value) if matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes") => {
            Ok(true)
        }
        Ok(value) if matches!(value.to_ascii_lowercase().as_str(), "0" | "false" | "no") => {
            Ok(false)
        }
        Ok(value) => anyhow::bail!("invalid {name} value {value:?}; expected true or false"),
    }
}

fn parse_resend_url(value: &str) -> anyhow::Result<url::Url> {
    let url = url::Url::parse(value)?;
    let loopback_http =
        url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"));
    if url.scheme() != "https" && !loopback_http {
        anyhow::bail!("BOTFARM_RESEND_API_URL must use HTTPS except on loopback");
    }
    if !url.username().is_empty() || url.password().is_some() {
        anyhow::bail!("BOTFARM_RESEND_API_URL must not contain credentials");
    }
    Ok(url)
}

fn parse_token_key(value: &str) -> anyhow::Result<[u8; 32]> {
    let bytes = hex::decode(value)
        .map_err(|_| anyhow::anyhow!("BOTFARM_AUTH_TOKEN_SECRET must be hexadecimal"))?;
    bytes.try_into().map_err(|_| {
        anyhow::anyhow!(
            "BOTFARM_AUTH_TOKEN_SECRET must contain exactly 32 bytes (64 hexadecimal characters)"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_key_requires_exactly_32_hex_bytes() {
        assert_eq!(parse_token_key(&"ab".repeat(32)).unwrap(), [0xab; 32]);
        assert!(parse_token_key("not-hex").is_err());
        assert!(parse_token_key(&"ab".repeat(31)).is_err());
    }

    #[test]
    fn resend_url_rejects_plaintext_remote_hosts_and_credentials() {
        assert!(parse_resend_url("http://api.resend.com/emails").is_err());
        assert!(parse_resend_url("https://key@api.resend.com/emails").is_err());
        assert!(parse_resend_url("http://127.0.0.1:9999/emails").is_ok());
    }
}
