-- Facebook Login for Business configuration id of the Instagram app ("API setup with Unified login").
-- Encrypted like the other credentials (TOKEN_ENC_KEY, AES-GCM, nonce || ciphertext), write-only via the API.
-- Only Instagram uses it; for YouTube and TikTok it stays null.
alter table platform_apps add column config_id_enc bytea;
