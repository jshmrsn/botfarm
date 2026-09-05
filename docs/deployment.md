# Deployment

## Railway simulation server

The repository-root `Dockerfile` builds the Rust Axum simulation server and copies the game assets into a small Debian runtime image. `railway.json` selects that Dockerfile and configures `/health/ready` as the deployment health check.

1. Create a Railway service from this repository.
2. Attach a Railway Volume to the service. Login accounts, one-time-code challenges, and sessions are stored in SQLite on this volume.
3. Generate a public domain for the service.
4. Add these secret variables:

   - `BOTFARM_AUTH_TOKEN_SECRET`: 32 cryptographically random bytes encoded as 64 hexadecimal characters. Generate one with `openssl rand -hex 32` and keep it stable across deployments.
   - `BOTFARM_RESEND_API_KEY`: a Resend API key with permission to send email.
   - `BOTFARM_RESEND_FROM`: a sender on a verified Resend domain, for example `Botfarm <login@example.com>`.
   - `BOTFARM_AGENT_SERVER_ENDPOINT`: the HTTPS base URL of the deployed Rust agent server when agent-backed scenarios are enabled.
   - `BOTFARM_ADMIN_SECRET`: optional; set it to allow trusted clients to create agent-backed scenarios. Omitting it disables those scenarios for public users.

Railway provides `PORT` and `RAILWAY_VOLUME_MOUNT_PATH`. The container entrypoint validates all required production settings and derives:

- `BOTFARM_BIND=0.0.0.0:$PORT`
- `BOTFARM_DATABASE_URL=sqlite://$RAILWAY_VOLUME_MOUNT_PATH/botfarm.sqlite?mode=rwc`
- `BOTFARM_AUTH_REQUIRED=true`
- `BOTFARM_MAIL_MODE=resend`
- `BOTFARM_TRUST_PROXY_HEADERS=true` so per-address OTP throttling uses Railway's forwarded client address

Set `BOTFARM_DATABASE_URL` explicitly only when using a different durable SQLite path. Do not put any secret in the Dockerfile, `railway.json`, or repository variables intended for build output.

The server exposes:

- `/health/live` for process liveness
- `/health/ready` for SQLite readiness
- `/api/auth/*`, the simulation API, and `/ws`
- `/assets/*` for the Bevy client's game art

## Client

Build or run the Bevy WASM client with `BOTFARM_SERVER_URL` set to the Railway public URL:

```console
BOTFARM_SERVER_URL=https://your-server.up.railway.app ./dev.sh web
```

For production, publish the Trunk build output to a static host and compile it with the same `BOTFARM_SERVER_URL`. The server allows the browser client to call its API and WebSocket endpoints cross-origin.

## Local email-login testing

Authentication remains disabled by default for the existing local workflow. To exercise the login UI locally without sending email, set:

```console
BOTFARM_AUTH_REQUIRED=true
BOTFARM_AUTH_TOKEN_SECRET=<output of openssl rand -hex 32>
BOTFARM_MAIL_MODE=development
```

Run `./dev.sh server`; each requested six-digit code is logged in that terminal. Development code delivery is rejected when the server listens on a non-loopback address.

To test Resend locally, set `BOTFARM_MAIL_MODE=resend`, `BOTFARM_RESEND_API_KEY`, and `BOTFARM_RESEND_FROM` in `.env.local`. That file is ignored by Git.

## Legacy TypeScript/Kotlin deployment

The previous deployment built the React client with `npm build`, the Kotlin simulation server with `gradle :shadowJar`, and proxied `/api/*` plus `/ws` through a CDN. Those sources remain in the repository for reference, but the Railway image runs the Rust Axum simulation server.
