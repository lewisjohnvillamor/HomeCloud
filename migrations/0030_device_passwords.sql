-- Passwords for devices, not people.
--
-- A file manager that mounts the library over WebDAV signs every request
-- with a name and password and stores both. That must not be the account
-- password: it would sit in a drive mapping, could not be withdrawn from
-- one laptop alone, and checking it costs tens of milliseconds of Argon2
-- on each of the hundreds of requests a folder of files makes.
--
-- So each device has its own, generated here with 256 bits of entropy,
-- shown once, and stored as a hash, like a session.
CREATE TABLE device_passwords (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name text NOT NULL CHECK (name <> ''),
    token_hash bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz
);

-- Query shape: the devices one person has connected.
CREATE INDEX device_passwords_by_user ON device_passwords (user_id, created_at DESC);
