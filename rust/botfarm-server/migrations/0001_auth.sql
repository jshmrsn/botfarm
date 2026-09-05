PRAGMA foreign_keys = ON;

CREATE TABLE accounts (
    id TEXT PRIMARY KEY NOT NULL,
    normalized_email TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);

CREATE TABLE otp_challenges (
    id TEXT PRIMARY KEY NOT NULL,
    normalized_email TEXT NOT NULL,
    code_digest BLOB NOT NULL,
    requested_ip TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    attempts_remaining INTEGER NOT NULL,
    consumed_at INTEGER
);

CREATE INDEX otp_challenges_email_time
    ON otp_challenges(normalized_email, created_at DESC);
CREATE INDEX otp_challenges_ip_time
    ON otp_challenges(requested_ip, created_at DESC);

CREATE TABLE login_sessions (
    token_digest BLOB PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    revoked_at INTEGER
);

CREATE INDEX login_sessions_account ON login_sessions(account_id);
