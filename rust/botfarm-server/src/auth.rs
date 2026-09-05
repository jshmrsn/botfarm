use crate::{
    config::ServerConfig,
    mail::{LoginCodeEmail, MailDelivery},
    storage::{Database, now_millis},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::Rng as _;
use sqlx::Row as _;
use std::sync::Arc;
use subtle::ConstantTimeEq as _;
use uuid::Uuid;

const CODE_LIFETIME_MILLIS: i64 = 10 * 60 * 1_000;
const RATE_WINDOW_MILLIS: i64 = 10 * 60 * 1_000;
const EMAIL_RATE_LIMIT: i64 = 5;
const ADDRESS_RATE_LIMIT: i64 = 20;
const CODE_ATTEMPTS: i64 = 5;
const SESSION_LIFETIME_MILLIS: i64 = 30 * 24 * 60 * 60 * 1_000;
const SESSION_IDLE_MILLIS: i64 = 7 * 24 * 60 * 60 * 1_000;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("authentication is required")]
    AuthenticationRequired,
    #[error("the authenticated session is no longer valid")]
    InvalidSession,
    #[error("{0}")]
    InvalidRequest(String),
    #[error("too many sign-in attempts; try again later")]
    RateLimited,
    #[error("the service could not complete the request")]
    Internal(#[source] anyhow::Error),
}

impl From<sqlx::Error> for AuthError {
    fn from(value: sqlx::Error) -> Self {
        Self::Internal(value.into())
    }
}

#[derive(Clone, Debug)]
pub struct AuthPrincipal {
    pub user_id: String,
    pub email: String,
}

#[derive(Clone, Debug)]
pub struct LoginSession {
    pub principal: AuthPrincipal,
    pub token: String,
    pub expires_at_millis: i64,
}

#[derive(Clone)]
pub struct AuthService {
    database: Database,
    config: Arc<ServerConfig>,
    mail: Arc<dyn MailDelivery>,
}

impl AuthService {
    pub fn new(database: Database, config: Arc<ServerConfig>, mail: Arc<dyn MailDelivery>) -> Self {
        Self {
            database,
            config,
            mail,
        }
    }

    pub async fn request_code(&self, email: &str, source_address: &str) -> Result<(), AuthError> {
        let email = normalize_email(email)?;
        let now = now_millis();
        let window_start = now - RATE_WINDOW_MILLIS;
        let email_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM otp_challenges WHERE normalized_email = ? AND created_at >= ?",
        )
        .bind(&email)
        .bind(window_start)
        .fetch_one(self.database.pool())
        .await?;
        let address_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM otp_challenges WHERE requested_ip = ? AND created_at >= ?",
        )
        .bind(source_address)
        .bind(window_start)
        .fetch_one(self.database.pool())
        .await?;
        if email_count >= EMAIL_RATE_LIMIT || address_count >= ADDRESS_RATE_LIMIT {
            return Err(AuthError::RateLimited);
        }

        let challenge_id = Uuid::new_v4();
        let code = login_code();
        let digest = self.digest(
            b"login-code",
            &[challenge_id.as_bytes(), email.as_bytes(), code.as_bytes()],
        );
        sqlx::query(
            "INSERT INTO otp_challenges(\
                id, normalized_email, code_digest, requested_ip, created_at, expires_at, \
                attempts_remaining, consumed_at\
             ) VALUES(?, ?, ?, ?, ?, ?, ?, NULL)",
        )
        .bind(challenge_id.to_string())
        .bind(&email)
        .bind(digest.as_slice())
        .bind(source_address)
        .bind(now)
        .bind(now + CODE_LIFETIME_MILLIS)
        .bind(CODE_ATTEMPTS)
        .execute(self.database.pool())
        .await?;

        if let Err(error) = self
            .mail
            .send_login_code(LoginCodeEmail {
                recipient: email,
                code,
            })
            .await
        {
            sqlx::query("DELETE FROM otp_challenges WHERE id = ?")
                .bind(challenge_id.to_string())
                .execute(self.database.pool())
                .await?;
            return Err(AuthError::Internal(error));
        }
        Ok(())
    }

    pub async fn verify_code(&self, email: &str, code: &str) -> Result<LoginSession, AuthError> {
        let email = normalize_email(email)?;
        if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid_code());
        }
        let now = now_millis();
        let mut transaction = self.database.pool().begin().await?;
        let challenge = sqlx::query(
            "SELECT id, code_digest FROM otp_challenges \
             WHERE normalized_email = ? AND consumed_at IS NULL AND expires_at > ? \
               AND attempts_remaining > 0 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(&email)
        .bind(now)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or_else(invalid_code)?;
        let challenge_id = challenge.try_get::<String, _>("id")?;
        let expected = challenge.try_get::<Vec<u8>, _>("code_digest")?;
        let challenge_uuid =
            Uuid::parse_str(&challenge_id).map_err(|error| AuthError::Internal(error.into()))?;
        let actual = self.digest(
            b"login-code",
            &[challenge_uuid.as_bytes(), email.as_bytes(), code.as_bytes()],
        );
        if expected.as_slice().ct_eq(actual.as_slice()).unwrap_u8() != 1 {
            sqlx::query(
                "UPDATE otp_challenges SET attempts_remaining = attempts_remaining - 1 \
                 WHERE id = ? AND consumed_at IS NULL",
            )
            .bind(&challenge_id)
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            return Err(invalid_code());
        }

        let consumed = sqlx::query(
            "UPDATE otp_challenges SET consumed_at = ? WHERE id = ? AND consumed_at IS NULL",
        )
        .bind(now)
        .bind(&challenge_id)
        .execute(&mut *transaction)
        .await?;
        if consumed.rows_affected() != 1 {
            return Err(invalid_code());
        }

        let existing =
            sqlx::query_scalar::<_, String>("SELECT id FROM accounts WHERE normalized_email = ?")
                .bind(&email)
                .fetch_optional(&mut *transaction)
                .await?;
        let user_id = match existing {
            Some(id) => id,
            None => {
                let id = Uuid::new_v4().to_string();
                sqlx::query(
                    "INSERT INTO accounts(id, normalized_email, created_at) VALUES(?, ?, ?)",
                )
                .bind(&id)
                .bind(&email)
                .bind(now)
                .execute(&mut *transaction)
                .await?;
                id
            }
        };
        let token = random_token();
        let token_digest = self.digest(b"login-session", &[token.as_bytes()]);
        let expires_at_millis = now + SESSION_LIFETIME_MILLIS;
        sqlx::query(
            "INSERT INTO login_sessions(\
                token_digest, account_id, created_at, last_used_at, expires_at, revoked_at\
             ) VALUES(?, ?, ?, ?, ?, NULL)",
        )
        .bind(token_digest.as_slice())
        .bind(&user_id)
        .bind(now)
        .bind(now)
        .bind(expires_at_millis)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(LoginSession {
            principal: AuthPrincipal { user_id, email },
            token,
            expires_at_millis,
        })
    }

    pub async fn authenticate(&self, token: &str) -> Result<AuthPrincipal, AuthError> {
        if token.is_empty() {
            return Err(AuthError::AuthenticationRequired);
        }
        let digest = self.digest(b"login-session", &[token.as_bytes()]);
        let now = now_millis();
        let row = sqlx::query(
            "SELECT s.account_id, a.normalized_email FROM login_sessions s \
             JOIN accounts a ON a.id = s.account_id \
             WHERE s.token_digest = ? AND s.expires_at > ? AND s.last_used_at > ? \
               AND s.revoked_at IS NULL",
        )
        .bind(digest.as_slice())
        .bind(now)
        .bind(now - SESSION_IDLE_MILLIS)
        .fetch_optional(self.database.pool())
        .await?
        .ok_or(AuthError::InvalidSession)?;
        sqlx::query("UPDATE login_sessions SET last_used_at = ? WHERE token_digest = ?")
            .bind(now)
            .bind(digest.as_slice())
            .execute(self.database.pool())
            .await?;
        Ok(AuthPrincipal {
            user_id: row.try_get("account_id")?,
            email: row.try_get("normalized_email")?,
        })
    }

    pub async fn logout(&self, token: &str) -> Result<(), AuthError> {
        let digest = self.digest(b"login-session", &[token.as_bytes()]);
        let changed = sqlx::query(
            "UPDATE login_sessions SET revoked_at = ? WHERE token_digest = ? AND revoked_at IS NULL",
        )
        .bind(now_millis())
        .bind(digest.as_slice())
        .execute(self.database.pool())
        .await?;
        if changed.rows_affected() != 1 {
            return Err(AuthError::InvalidSession);
        }
        Ok(())
    }

    fn digest(&self, domain: &[u8], values: &[&[u8]]) -> [u8; 32] {
        let mut input = Vec::with_capacity(
            domain.len() + values.iter().map(|value| value.len() + 8).sum::<usize>(),
        );
        input.extend_from_slice(domain);
        for value in values {
            input.extend_from_slice(&(value.len() as u64).to_le_bytes());
            input.extend_from_slice(value);
        }
        *blake3::keyed_hash(self.config.token_key(), &input).as_bytes()
    }
}

fn invalid_code() -> AuthError {
    AuthError::InvalidRequest("the sign-in code is invalid or expired".into())
}

fn normalize_email(value: &str) -> Result<String, AuthError> {
    let value = value.trim();
    if value.len() > 254 || value.chars().any(char::is_control) || value.matches('@').count() != 1 {
        return Err(AuthError::InvalidRequest(
            "enter a valid email address".into(),
        ));
    }
    let (local, domain) = value
        .split_once('@')
        .ok_or_else(|| AuthError::InvalidRequest("enter a valid email address".into()))?;
    if local.is_empty()
        || domain.is_empty()
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || value.chars().any(char::is_whitespace)
    {
        return Err(AuthError::InvalidRequest(
            "enter a valid email address".into(),
        ));
    }
    Ok(format!(
        "{}@{}",
        local.to_lowercase(),
        domain.to_lowercase()
    ))
}

fn login_code() -> String {
    format!("{:06}", rand::rng().random_range(0..1_000_000_u32))
}

fn random_token() -> String {
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let mut bytes = [0_u8; 32];
    bytes[..16].copy_from_slice(first.as_bytes());
    bytes[16..].copy_from_slice(second.as_bytes());
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ServerConfig, mail::RecordingMailDelivery};

    async fn service() -> (AuthService, RecordingMailDelivery) {
        let database = Database::connect("sqlite::memory:").await.unwrap();
        database.migrate().await.unwrap();
        let config = Arc::new(ServerConfig::for_test("sqlite::memory:".into(), [7; 32]));
        let mail = RecordingMailDelivery::default();
        (
            AuthService::new(database, config, Arc::new(mail.clone())),
            mail,
        )
    }

    #[tokio::test]
    async fn code_login_issues_and_revokes_an_opaque_session() {
        let (auth, mail) = service().await;
        auth.request_code(" Player@Example.COM ", "127.0.0.1")
            .await
            .unwrap();
        let message = mail.messages().pop().unwrap();
        assert_eq!(message.recipient, "player@example.com");

        let session = auth
            .verify_code("player@example.com", &message.code)
            .await
            .unwrap();
        assert_ne!(session.token, session.principal.user_id);
        let principal = auth.authenticate(&session.token).await.unwrap();
        assert_eq!(principal.user_id, session.principal.user_id);
        assert_eq!(principal.email, "player@example.com");

        auth.logout(&session.token).await.unwrap();
        assert!(matches!(
            auth.authenticate(&session.token).await,
            Err(AuthError::InvalidSession)
        ));
    }

    #[tokio::test]
    async fn wrong_codes_consume_the_attempt_budget() {
        let (auth, mail) = service().await;
        auth.request_code("player@example.com", "127.0.0.1")
            .await
            .unwrap();
        let correct = mail.messages().pop().unwrap().code;
        let wrong = if correct == "000000" {
            "000001"
        } else {
            "000000"
        };
        for _ in 0..CODE_ATTEMPTS {
            assert!(auth.verify_code("player@example.com", wrong).await.is_err());
        }
        assert!(auth.verify_code("player@example.com", wrong).await.is_err());
    }

    #[tokio::test]
    async fn login_code_requests_are_rate_limited_by_email() {
        let (auth, _) = service().await;
        for _ in 0..EMAIL_RATE_LIMIT {
            auth.request_code("player@example.com", "127.0.0.1")
                .await
                .unwrap();
        }
        assert!(matches!(
            auth.request_code("player@example.com", "127.0.0.1").await,
            Err(AuthError::RateLimited)
        ));
    }
}
