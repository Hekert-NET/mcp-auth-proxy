-- Run as schema owner; the runtime database role must not own this schema.
CREATE TABLE credentials (
    issuer text NOT NULL,
    subject text NOT NULL,
    integration text NOT NULL,
    ciphertext text NOT NULL CHECK (ciphertext LIKE 'vault:v%'),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (issuer, subject, integration)
);
-- Grant SELECT, INSERT, UPDATE, DELETE on credentials to the dedicated runtime role only.
