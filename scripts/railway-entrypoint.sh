#!/bin/sh
set -eu

fail() {
    printf 'Botfarm server configuration error: %s\n' "$1" >&2
    exit 64
}

[ -n "${PORT:-}" ] || fail 'Railway did not provide PORT'
[ -n "${RAILWAY_VOLUME_MOUNT_PATH:-}" ] || \
    fail 'attach a Railway Volume before starting the service'
[ -n "${BOTFARM_AUTH_TOKEN_SECRET:-}" ] || \
    fail 'set BOTFARM_AUTH_TOKEN_SECRET as a Railway secret variable'
[ -n "${BOTFARM_RESEND_API_KEY:-}" ] || \
    fail 'set BOTFARM_RESEND_API_KEY as a Railway secret variable'
[ -n "${BOTFARM_RESEND_FROM:-}" ] || \
    fail 'set BOTFARM_RESEND_FROM to an address on a verified Resend domain'

case "$PORT" in
    *[!0-9]*|'') fail 'PORT must be a decimal TCP port' ;;
esac

case "$RAILWAY_VOLUME_MOUNT_PATH" in
    /*) ;;
    *) fail 'RAILWAY_VOLUME_MOUNT_PATH must be absolute' ;;
esac

case "$BOTFARM_AUTH_TOKEN_SECRET" in
    *[!0-9a-fA-F]*) fail 'BOTFARM_AUTH_TOKEN_SECRET must be hexadecimal' ;;
esac
[ "${#BOTFARM_AUTH_TOKEN_SECRET}" -eq 64 ] || \
    fail 'BOTFARM_AUTH_TOKEN_SECRET must contain exactly 64 hexadecimal characters'

if [ -z "${BOTFARM_DATABASE_URL:-}" ]; then
    database_directory=${RAILWAY_VOLUME_MOUNT_PATH%/}
    BOTFARM_DATABASE_URL="sqlite://${database_directory}/botfarm.sqlite?mode=rwc"
fi

BOTFARM_BIND="0.0.0.0:${PORT}"
BOTFARM_AUTH_REQUIRED=true
BOTFARM_MAIL_MODE=resend
BOTFARM_TRUST_PROXY_HEADERS=true
export BOTFARM_BIND BOTFARM_DATABASE_URL BOTFARM_AUTH_REQUIRED BOTFARM_MAIL_MODE \
    BOTFARM_TRUST_PROXY_HEADERS

exec /usr/local/bin/botfarm-server
