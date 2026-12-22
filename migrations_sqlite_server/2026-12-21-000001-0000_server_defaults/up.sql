-- The shared SQLite migrations seed a desktop admin without credentials.
-- Require setup on the server, but never reopen an already claimed account.
UPDATE
    local_instance
SET
    is_setup = FALSE,
    manual_poll_interval_secs = 60,
    allow_private_addresses = FALSE
WHERE
    EXISTS (
        SELECT
            1
        FROM
            local_users
        WHERE
            id = 1
            AND is_admin
            AND password_hash IS NULL
            AND oidc_subject IS NULL);

