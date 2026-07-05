CREATE TABLE IF NOT EXISTS crypto_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    kem_algorithm TEXT NOT NULL DEFAULT 'ml-kem-768',
    kem_ciphertext BLOB NOT NULL,
    public_key BLOB NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
