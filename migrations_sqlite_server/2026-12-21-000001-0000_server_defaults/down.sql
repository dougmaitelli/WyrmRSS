-- Restore the desktop seed only if setup is still pending.
UPDATE
    local_instance
SET
    is_setup = TRUE,
    manual_poll_interval_secs = 0,
    allow_private_addresses = TRUE
WHERE
    NOT is_setup;

