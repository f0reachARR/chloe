-- Stage 29: the MCP server that chat AIs use to operate a workspace's shell.

-- OAuth clients, including dynamically registered ones: oauth-as `Client` records as JSON.
-- A confidential client's secret is kept only as the hash inside the record.
CREATE TABLE oauth_clients (
    client_id TEXT PRIMARY KEY,
    record TEXT NOT NULL
);

-- Access and refresh tokens. The key is the token's SHA-256 and the records hold the hash in
-- place of the token, so the database never holds a token.
CREATE TABLE oauth_tokens (
    token_hash TEXT PRIMARY KEY,
    -- 'access' or 'refresh'
    kind TEXT NOT NULL,
    client_id TEXT NOT NULL,
    subject TEXT,
    family_id TEXT,
    record TEXT NOT NULL,
    expires_at INTEGER
);
CREATE INDEX oauth_tokens_client ON oauth_tokens (client_id);
CREATE INDEX oauth_tokens_subject ON oauth_tokens (subject);
CREATE INDEX oauth_tokens_family ON oauth_tokens (family_id);

-- A user's permission for one OAuth client to operate one workspace. Tokens carry
-- "mcp-grant:<id>" as their subject; a token whose grant is gone is refused.
-- AUTOINCREMENT: an id is never used again, so a token left over from a deleted grant (its
-- workspace was deleted) cannot stand for a later grant.
CREATE TABLE mcp_grants (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    login TEXT NOT NULL,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    client_id TEXT NOT NULL,
    client_name TEXT,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER
);
CREATE INDEX mcp_grants_login ON mcp_grants (login);
