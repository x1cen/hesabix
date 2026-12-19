#!/bin/sh
set -eu

if [ -z "${POSTGRES_APP_PASSWORD:-}" ]; then
  echo "ERROR: POSTGRES_APP_PASSWORD must be set" >&2
  exit 1
fi

ESCAPED_APP_PW="$(printf '%s' "$POSTGRES_APP_PASSWORD" | sed "s/'/''/g")"

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" <<-EOSQL
  DO \$\$
  BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'hesabix_app') THEN
      EXECUTE format(
        'CREATE ROLE hesabix_app LOGIN PASSWORD %L NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE',
        '${ESCAPED_APP_PW}'
      );
    ELSE
      EXECUTE format(
        'ALTER ROLE hesabix_app LOGIN PASSWORD %L NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE',
        '${ESCAPED_APP_PW}'
      );
    END IF;
  END
  \$\$;

  GRANT USAGE ON SCHEMA public TO hesabix_app;
  ALTER DEFAULT PRIVILEGES FOR ROLE "${POSTGRES_USER}" IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO hesabix_app;
  ALTER DEFAULT PRIVILEGES FOR ROLE "${POSTGRES_USER}" IN SCHEMA public
    GRANT USAGE, SELECT ON SEQUENCES TO hesabix_app;
EOSQL
