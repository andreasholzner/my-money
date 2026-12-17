-- The second factor (US-3): one TOTP secret, shared with the owner's
-- authenticator app. Created when the setup screen is first shown, and set up
-- once a code from it is confirmed; until then the password alone opens the
-- app, which then shows nothing but the setup. `last_step` is the time step of
-- the last code used, so no code opens the app twice.
CREATE TABLE totp (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    secret       BLOB NOT NULL,
    confirmed_at TEXT,
    last_step    INTEGER
);
