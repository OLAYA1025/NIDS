-- La única cuenta del panel. `id` solo puede valer true, así que no caben dos.
CREATE TABLE app_user (
    id            BOOLEAN PRIMARY KEY DEFAULT true CHECK (id),
    username      TEXT NOT NULL,
    password_hash TEXT NOT NULL, -- argon2, con su sal y sus parámetros
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Se guarda la huella (SHA-256) del secreto que lleva la cookie, no el secreto:
-- leer esta tabla no permite entrar.
CREATE TABLE session (
    token_hash BYTEA PRIMARY KEY,
    expires_at TIMESTAMPTZ NOT NULL
);
