-- OAuth app credentials per platform, entered by admins in the admin UI. Both values are encrypted
-- with the Hub's TOKEN_ENC_KEY (AES-GCM, nonce || ciphertext) and never returned by the API.
create table platform_apps (
    platform          text primary key check (platform in ('youtube', 'tiktok', 'instagram')),
    client_id_enc     bytea not null,
    client_secret_enc bytea not null,
    updated_by        uuid references users on delete set null,
    updated_at        timestamptz not null default now()
);
