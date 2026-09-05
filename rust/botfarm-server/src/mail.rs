use crate::config::ServerConfig;
use async_trait::async_trait;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoginCodeEmail {
    pub recipient: String,
    pub code: String,
}

#[async_trait]
pub trait MailDelivery: Send + Sync {
    async fn send_login_code(&self, email: LoginCodeEmail) -> anyhow::Result<()>;
}

pub struct ResendMailDelivery {
    api_url: url::Url,
    api_key: String,
    from: String,
    client: reqwest::Client,
}

#[derive(Serialize)]
struct ResendEmailRequest<'a> {
    from: &'a str,
    to: [&'a str; 1],
    subject: &'a str,
    text: String,
}

impl ResendMailDelivery {
    pub fn new(config: &ServerConfig) -> anyhow::Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(DELIVERY_TIMEOUT)
            .timeout(DELIVERY_TIMEOUT)
            .user_agent("botfarm-server/0.1")
            .build()?;
        Ok(Self {
            api_url: config.resend_api_url.clone(),
            api_key: config.resend_api_key.clone(),
            from: config.resend_from.clone(),
            client,
        })
    }
}

#[async_trait]
impl MailDelivery for ResendMailDelivery {
    async fn send_login_code(&self, email: LoginCodeEmail) -> anyhow::Result<()> {
        let payload = ResendEmailRequest {
            from: &self.from,
            to: [&email.recipient],
            subject: "Your Botfarm sign-in code",
            text: format!(
                "Your Botfarm sign-in code is {}. It expires in 10 minutes.\n\nIf you did not request this code, you can ignore this email.",
                email.code
            ),
        };
        let response = self
            .client
            .post(self.api_url.clone())
            .bearer_auth(&self.api_key)
            .json(&payload)
            .send()
            .await?;
        if !response.status().is_success() {
            anyhow::bail!("Resend API returned HTTP {}", response.status());
        }
        Ok(())
    }
}

pub struct DevelopmentMailDelivery;

#[async_trait]
impl MailDelivery for DevelopmentMailDelivery {
    async fn send_login_code(&self, email: LoginCodeEmail) -> anyhow::Result<()> {
        tracing::warn!(
            recipient = %email.recipient,
            code = %email.code,
            "development login code delivery"
        );
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct RecordingMailDelivery {
    messages: Arc<Mutex<Vec<LoginCodeEmail>>>,
}

impl RecordingMailDelivery {
    pub fn messages(&self) -> Vec<LoginCodeEmail> {
        self.messages
            .lock()
            .expect("recording mail mutex poisoned")
            .clone()
    }
}

#[async_trait]
impl MailDelivery for RecordingMailDelivery {
    async fn send_login_code(&self, email: LoginCodeEmail) -> anyhow::Result<()> {
        self.messages
            .lock()
            .map_err(|_| anyhow::anyhow!("recording mail mutex poisoned"))?
            .push(email);
        Ok(())
    }
}
