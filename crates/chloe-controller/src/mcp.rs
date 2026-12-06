//! Storage for the MCP server's OAuth authorization server and its grants.
//!
//! [`OAuthStore`] implements oauth-as's [`Storage`] over its own [`MemoryStorage`], which keeps
//! the protocol's atomicity and revocation rules, and copies clients and tokens to SQLite so they
//! survive a restart. Tokens are replaced by their SHA-256 before they reach either, so neither
//! memory nor the database holds a token; the token a caller presents is put back into the
//! records it reads. Authorization codes, device grants and revocation barriers are kept in
//! memory only: they live for minutes, and nothing is in flight across a restart.
//!
//! A [`Grant`] is a user's permission for one client to operate one workspace. Tokens carry
//! `mcp-grant:<id>` as their subject.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oauth_as::{
    AuthorizationCodeRecord, AuthorizationCodeState, Client, ClientId, DeviceGrant,
    DeviceGrantState, IssuedToken, MemoryStorage, RefreshTokenRecord, RevocationWindow, Storage,
    StorageError, WriteOutcome,
};
use sqlx::{Row, SqlitePool};

use crate::Error;
use crate::store::{Store, now, token_hash};

/// The subject of tokens issued for a grant.
pub fn grant_subject(id: i64) -> String {
    format!("mcp-grant:{id}")
}

/// The grant a token's subject names.
pub fn grant_of_subject(subject: &str) -> Option<i64> {
    subject.strip_prefix("mcp-grant:")?.parse().ok()
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct Grant {
    pub id: i64,
    pub login: String,
    pub workspace_id: i64,
    pub client_id: String,
    pub client_name: Option<String>,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

fn grant(row: &sqlx::sqlite::SqliteRow) -> Result<Grant, Error> {
    Ok(Grant {
        id: row.try_get("id")?,
        login: row.try_get("login")?,
        workspace_id: row.try_get("workspace_id")?,
        client_id: row.try_get("client_id")?,
        client_name: row.try_get("client_name")?,
        created_at: row.try_get("created_at")?,
        last_used_at: row.try_get("last_used_at")?,
    })
}

impl Store {
    pub async fn create_mcp_grant(
        &self,
        login: &str,
        workspace_id: i64,
        client_id: &str,
        client_name: Option<&str>,
    ) -> Result<Grant, Error> {
        let row = sqlx::query(
            "INSERT INTO mcp_grants (login, workspace_id, client_id, client_name, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             RETURNING id, login, workspace_id, client_id, client_name, created_at, last_used_at",
        )
        .bind(login)
        .bind(workspace_id)
        .bind(client_id)
        .bind(client_name)
        .bind(now())
        .fetch_one(self.pool())
        .await?;
        grant(&row)
    }

    /// The grant, recording that it was used.
    pub async fn use_mcp_grant(&self, id: i64) -> Result<Option<Grant>, Error> {
        let row = sqlx::query(
            "UPDATE mcp_grants SET last_used_at = ?2 WHERE id = ?1
             RETURNING id, login, workspace_id, client_id, client_name, created_at, last_used_at",
        )
        .bind(id)
        .bind(now())
        .fetch_optional(self.pool())
        .await?;
        row.map(|row| grant(&row)).transpose()
    }

    pub async fn mcp_grants(&self, login: &str) -> Result<Vec<Grant>, Error> {
        let rows = sqlx::query(
            "SELECT id, login, workspace_id, client_id, client_name, created_at, last_used_at
             FROM mcp_grants WHERE login = ?1 ORDER BY id",
        )
        .bind(login)
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(grant).collect()
    }

    /// The store for the OAuth authorization server, loaded from this database.
    pub async fn oauth_store(&self) -> Result<OAuthStore, Error> {
        OAuthStore::open(self.pool().clone()).await
    }

    /// Deletes one of the user's grants. Its tokens stop working at once (the grant is gone), and
    /// [`OAuthStore::revoke_subject`] removes them.
    pub async fn delete_mcp_grant(&self, login: &str, id: i64) -> Result<bool, Error> {
        let result = sqlx::query("DELETE FROM mcp_grants WHERE id = ?1 AND login = ?2")
            .bind(id)
            .bind(login)
            .execute(self.pool())
            .await?;
        Ok(result.rows_affected() > 0)
    }
}

/// See the module docs.
pub struct OAuthStore {
    inner: MemoryStorage,
    pool: SqlitePool,
    /// Serializes the operations that change the store, so that what reaches the database follows
    /// the order of the changes in memory.
    writes: tokio::sync::Mutex<()>,
}

fn storage_error(error: impl std::fmt::Display) -> StorageError {
    StorageError::new(format!("database: {error}"))
}

fn unix(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// The key a token is kept under.
fn key(token: &str) -> String {
    format!("sha256:{}", token_hash(token))
}

fn hashed_token(token: &IssuedToken) -> IssuedToken {
    let mut token = token.clone();
    token.access_token = key(&token.access_token);
    token
}

fn hashed_refresh(record: &RefreshTokenRecord) -> RefreshTokenRecord {
    let mut record = record.clone();
    record.refresh_token = key(&record.refresh_token);
    record
}

fn presented_token(token: &IssuedToken, presented: &str) -> Arc<IssuedToken> {
    let mut token = token.clone();
    token.access_token = presented.to_string();
    Arc::new(token)
}

fn presented_refresh(mut record: RefreshTokenRecord, presented: &str) -> RefreshTokenRecord {
    record.refresh_token = presented.to_string();
    record
}

impl OAuthStore {
    /// Loads the clients and the unexpired tokens from the database.
    pub async fn open(pool: SqlitePool) -> Result<Self, Error> {
        let store = Self {
            inner: MemoryStorage::new(),
            pool,
            writes: tokio::sync::Mutex::new(()),
        };
        let rows = sqlx::query("SELECT record FROM oauth_clients")
            .fetch_all(&store.pool)
            .await?;
        for row in rows {
            let client: Client = serde_json::from_str(row.try_get("record")?)
                .map_err(|e| Error::Invalid(format!("an OAuth client record: {e}")))?;
            store.inner.put_client(client).await.map_err(invalid)?;
        }
        sqlx::query("DELETE FROM oauth_tokens WHERE expires_at IS NOT NULL AND expires_at <= ?1")
            .bind(now())
            .execute(&store.pool)
            .await?;
        let rows = sqlx::query("SELECT kind, record FROM oauth_tokens")
            .fetch_all(&store.pool)
            .await?;
        for row in rows {
            let record: &str = row.try_get("record")?;
            let outcome = match row.try_get::<&str, _>("kind")? {
                "access" => {
                    let token: IssuedToken = serde_json::from_str(record)
                        .map_err(|e| Error::Invalid(format!("an OAuth token record: {e}")))?;
                    store.inner.put_token(token).await.map_err(invalid)?
                }
                _ => {
                    let refresh: RefreshTokenRecord = serde_json::from_str(record)
                        .map_err(|e| Error::Invalid(format!("an OAuth token record: {e}")))?;
                    store
                        .inner
                        .put_refresh_token(refresh)
                        .await
                        .map_err(invalid)?
                }
            };
            debug_assert!(outcome.is_applied());
        }
        Ok(store)
    }

    /// Revokes every token issued for `subject` (a deleted grant's tokens).
    pub async fn revoke_subject(&self, subject: &str) -> Result<u64, StorageError> {
        let families: Vec<String> = sqlx::query(
            "SELECT DISTINCT family_id FROM oauth_tokens
             WHERE subject = ?1 AND family_id IS NOT NULL",
        )
        .bind(subject)
        .fetch_all(&self.pool)
        .await
        .map_err(storage_error)?
        .iter()
        .filter_map(|row| row.try_get("family_id").ok())
        .collect();
        let now = SystemTime::now();
        let window = RevocationWindow {
            recorded_at: now,
            until: now + Duration::from_secs(60 * 60),
        };
        let mut revoked = 0;
        for family in families {
            revoked += self.revoke_token_family(&family, window).await?;
        }
        // Tokens outside any family (none are issued today) go too.
        let _guard = self.writes.lock().await;
        let keys: Vec<(String, String)> =
            sqlx::query("SELECT token_hash, kind FROM oauth_tokens WHERE subject = ?1")
                .bind(subject)
                .fetch_all(&self.pool)
                .await
                .map_err(storage_error)?
                .iter()
                .filter_map(|row| {
                    Some((row.try_get("token_hash").ok()?, row.try_get("kind").ok()?))
                })
                .collect();
        for (token_key, kind) in keys {
            match kind.as_str() {
                "access" => self.inner.delete_token(&token_key).await?,
                _ => {
                    self.inner.take_refresh_token(&token_key).await?;
                }
            }
            self.delete_row(&token_key).await?;
            revoked += 1;
        }
        Ok(revoked)
    }

    async fn save_client(&self, client: &Client) -> Result<(), StorageError> {
        let record = serde_json::to_string(client).map_err(storage_error)?;
        sqlx::query(
            "INSERT INTO oauth_clients (client_id, record) VALUES (?1, ?2)
             ON CONFLICT (client_id) DO UPDATE SET record = excluded.record",
        )
        .bind(client.client_id.as_str())
        .bind(record)
        .execute(&self.pool)
        .await
        .map_err(storage_error)?;
        Ok(())
    }

    /// Saves a token whose key is already hashed.
    async fn save_token(&self, token: &IssuedToken) -> Result<(), StorageError> {
        let record = serde_json::to_string(token).map_err(storage_error)?;
        self.save_row(
            &token.access_token,
            "access",
            token.client_id.as_str(),
            token.subject.as_deref(),
            token.family_id.as_deref(),
            &record,
            Some(token.expires_at),
        )
        .await
    }

    /// Saves a refresh token whose key is already hashed.
    async fn save_refresh(&self, record: &RefreshTokenRecord) -> Result<(), StorageError> {
        // A retry window would keep the response, with the next tokens in it, in the record.
        // chloe leaves the window off; never write such a response to the database.
        let mut record = record.clone();
        record.retry = None;
        let json = serde_json::to_string(&record).map_err(storage_error)?;
        self.save_row(
            &record.refresh_token,
            "refresh",
            record.client_id.as_str(),
            record.subject.as_deref(),
            Some(&record.family_id),
            &json,
            record.expires_at,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn save_row(
        &self,
        token_key: &str,
        kind: &str,
        client_id: &str,
        subject: Option<&str>,
        family_id: Option<&str>,
        record: &str,
        expires_at: Option<SystemTime>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO oauth_tokens
                 (token_hash, kind, client_id, subject, family_id, record, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (token_hash) DO UPDATE SET
                 kind = excluded.kind, client_id = excluded.client_id,
                 subject = excluded.subject, family_id = excluded.family_id,
                 record = excluded.record, expires_at = excluded.expires_at",
        )
        .bind(token_key)
        .bind(kind)
        .bind(client_id)
        .bind(subject)
        .bind(family_id)
        .bind(record)
        .bind(expires_at.map(unix))
        .execute(&self.pool)
        .await
        .map_err(storage_error)?;
        Ok(())
    }

    async fn delete_row(&self, token_key: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM oauth_tokens WHERE token_hash = ?1")
            .bind(token_key)
            .execute(&self.pool)
            .await
            .map_err(storage_error)?;
        Ok(())
    }

    /// Deletes the saved tokens, among those `filter` selects, that memory no longer holds.
    async fn resync(&self, filter: Resync<'_>) -> Result<(), StorageError> {
        let query = match filter {
            Resync::Client(id) => {
                sqlx::query("SELECT token_hash, kind FROM oauth_tokens WHERE client_id = ?1")
                    .bind(id)
            }
            Resync::Family(id) => {
                sqlx::query("SELECT token_hash, kind FROM oauth_tokens WHERE family_id = ?1")
                    .bind(id)
            }
            Resync::All => sqlx::query("SELECT token_hash, kind FROM oauth_tokens"),
        };
        let rows = query.fetch_all(&self.pool).await.map_err(storage_error)?;
        for row in rows {
            let token_key: String = row.try_get("token_hash").map_err(storage_error)?;
            let kind: String = row.try_get("kind").map_err(storage_error)?;
            let present = match kind.as_str() {
                "access" => self.inner.get_token(&token_key).await?.is_some(),
                _ => self.inner.get_refresh_token(&token_key).await?.is_some(),
            };
            if !present {
                self.delete_row(&token_key).await?;
            }
        }
        Ok(())
    }
}

enum Resync<'a> {
    Client(&'a str),
    Family(&'a str),
    All,
}

fn invalid(error: StorageError) -> Error {
    Error::Invalid(error.to_string())
}

impl Storage for OAuthStore {
    async fn get_client(&self, client_id: &ClientId) -> Result<Option<Arc<Client>>, StorageError> {
        self.inner.get_client(client_id).await
    }

    async fn put_client(&self, client: Client) -> Result<(), StorageError> {
        let _guard = self.writes.lock().await;
        self.inner.put_client(client.clone()).await?;
        self.save_client(&client).await
    }

    async fn compare_and_swap_client(
        &self,
        expected: &Client,
        updated: Client,
    ) -> Result<bool, StorageError> {
        let _guard = self.writes.lock().await;
        let swapped = self
            .inner
            .compare_and_swap_client(expected, updated.clone())
            .await?;
        if swapped {
            self.save_client(&updated).await?;
        }
        Ok(swapped)
    }

    async fn delete_client(
        &self,
        client_id: &ClientId,
        window: RevocationWindow,
    ) -> Result<bool, StorageError> {
        let _guard = self.writes.lock().await;
        let deleted = self.inner.delete_client(client_id, window).await?;
        if deleted {
            sqlx::query("DELETE FROM oauth_clients WHERE client_id = ?1")
                .bind(client_id.as_str())
                .execute(&self.pool)
                .await
                .map_err(storage_error)?;
            self.resync(Resync::Client(client_id.as_str())).await?;
        }
        Ok(deleted)
    }

    async fn put_device_grant(&self, grant: DeviceGrant) -> Result<(), StorageError> {
        self.inner.put_device_grant(grant).await
    }

    async fn get_device_grant(
        &self,
        device_code: &str,
    ) -> Result<Option<DeviceGrant>, StorageError> {
        self.inner.get_device_grant(device_code).await
    }

    async fn find_device_grant_by_user_code(
        &self,
        normalized_user_code: &str,
    ) -> Result<Option<DeviceGrant>, StorageError> {
        self.inner
            .find_device_grant_by_user_code(normalized_user_code)
            .await
    }

    async fn take_device_grant(
        &self,
        device_code: &str,
    ) -> Result<Option<DeviceGrant>, StorageError> {
        self.inner.take_device_grant(device_code).await
    }

    async fn compare_and_swap_device_grant(
        &self,
        expected: &DeviceGrantState,
        updated: DeviceGrant,
    ) -> Result<bool, StorageError> {
        self.inner
            .compare_and_swap_device_grant(expected, updated)
            .await
    }

    async fn put_authorization_code(
        &self,
        record: AuthorizationCodeRecord,
    ) -> Result<(), StorageError> {
        self.inner.put_authorization_code(record).await
    }

    async fn compare_and_swap_authorization_code(
        &self,
        expected: &AuthorizationCodeState,
        updated: AuthorizationCodeRecord,
    ) -> Result<bool, StorageError> {
        self.inner
            .compare_and_swap_authorization_code(expected, updated)
            .await
    }

    async fn take_authorization_code(
        &self,
        code: &str,
    ) -> Result<Option<AuthorizationCodeRecord>, StorageError> {
        self.inner.take_authorization_code(code).await
    }

    async fn put_token(&self, token: IssuedToken) -> Result<WriteOutcome, StorageError> {
        let _guard = self.writes.lock().await;
        let token = hashed_token(&token);
        let outcome = self.inner.put_token(token.clone()).await?;
        if outcome.is_applied() {
            self.save_token(&token).await?;
        }
        Ok(outcome)
    }

    async fn get_token(
        &self,
        access_token: &str,
    ) -> Result<Option<Arc<IssuedToken>>, StorageError> {
        let found = self.inner.get_token(&key(access_token)).await?;
        Ok(found.map(|token| presented_token(&token, access_token)))
    }

    async fn delete_token(&self, access_token: &str) -> Result<(), StorageError> {
        let _guard = self.writes.lock().await;
        let token_key = key(access_token);
        self.inner.delete_token(&token_key).await?;
        self.delete_row(&token_key).await
    }

    async fn put_refresh_token(
        &self,
        record: RefreshTokenRecord,
    ) -> Result<WriteOutcome, StorageError> {
        let _guard = self.writes.lock().await;
        let record = hashed_refresh(&record);
        let outcome = self.inner.put_refresh_token(record.clone()).await?;
        if outcome.is_applied() {
            self.save_refresh(&record).await?;
        }
        Ok(outcome)
    }

    async fn get_refresh_token(
        &self,
        refresh_token: &str,
    ) -> Result<Option<Arc<RefreshTokenRecord>>, StorageError> {
        let found = self.inner.get_refresh_token(&key(refresh_token)).await?;
        Ok(found.map(|record| Arc::new(presented_refresh((*record).clone(), refresh_token))))
    }

    async fn rotate_refresh_token(
        &self,
        expected: &RefreshTokenRecord,
        spent: &RefreshTokenRecord,
        access: &IssuedToken,
        next: Option<&RefreshTokenRecord>,
    ) -> Result<bool, StorageError> {
        let _guard = self.writes.lock().await;
        let expected = hashed_refresh(expected);
        let spent = hashed_refresh(spent);
        let access = hashed_token(access);
        let next = next.map(hashed_refresh);
        let rotated = self
            .inner
            .rotate_refresh_token(&expected, &spent, &access, next.as_ref())
            .await?;
        if rotated {
            if spent.refresh_token != expected.refresh_token {
                self.delete_row(&expected.refresh_token).await?;
            }
            self.save_refresh(&spent).await?;
            self.save_token(&access).await?;
            if let Some(next) = &next {
                self.save_refresh(next).await?;
            }
        }
        Ok(rotated)
    }

    async fn take_refresh_token(
        &self,
        refresh_token: &str,
    ) -> Result<Option<RefreshTokenRecord>, StorageError> {
        let _guard = self.writes.lock().await;
        let token_key = key(refresh_token);
        let taken = self.inner.take_refresh_token(&token_key).await?;
        if taken.is_some() {
            self.delete_row(&token_key).await?;
        }
        Ok(taken.map(|record| presented_refresh(record, refresh_token)))
    }

    async fn revoke_token_family(
        &self,
        family_id: &str,
        window: RevocationWindow,
    ) -> Result<u64, StorageError> {
        let _guard = self.writes.lock().await;
        let revoked = self.inner.revoke_token_family(family_id, window).await?;
        self.resync(Resync::Family(family_id)).await?;
        Ok(revoked)
    }

    async fn sweep_expired(&self, now: SystemTime) -> Result<u64, StorageError> {
        let _guard = self.writes.lock().await;
        let swept = self.inner.sweep_expired(now).await?;
        self.resync(Resync::All).await?;
        Ok(swept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::pool;

    #[tokio::test]
    async fn conforms_to_the_storage_contract() {
        let violations = oauth_as::storage_conformance::check_storage(|| async {
            OAuthStore::open(pool().await).await.unwrap()
        })
        .await;
        assert!(violations.is_empty(), "{violations:#?}");
    }

    fn access_token(token: &str, family: &str, subject: &str) -> IssuedToken {
        let far = SystemTime::now() + Duration::from_secs(3600);
        let json = serde_json::json!({
            "access_token": token,
            "client_id": "c1",
            "subject": subject,
            "scope": "",
            "resource": [],
            "issued_at": SystemTime::now(),
            "grant_established_at": SystemTime::now(),
            "expires_at": far,
            "family_id": family,
        });
        serde_json::from_value(json).unwrap()
    }

    #[tokio::test]
    async fn keeps_tokens_across_restarts_as_hashes_only() {
        let pool = pool().await;
        let store = OAuthStore::open(pool.clone()).await.unwrap();
        let token = access_token("secret-access-token", "f1", "mcp-grant:1");
        assert!(store.put_token(token.clone()).await.unwrap().is_applied());
        let other = access_token("other-token", "f2", "mcp-grant:2");
        assert!(store.put_token(other).await.unwrap().is_applied());

        let dump: Vec<String> = sqlx::query("SELECT token_hash || record AS row FROM oauth_tokens")
            .fetch_all(&pool)
            .await
            .unwrap()
            .iter()
            .map(|r| r.get("row"))
            .collect();
        assert_eq!(dump.len(), 2);
        assert!(dump.iter().all(|row| !row.contains("secret-access-token")));

        // A new store (a restart) finds the token and hands back the presented value.
        let store = OAuthStore::open(pool.clone()).await.unwrap();
        let found = store
            .get_token("secret-access-token")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.access_token, "secret-access-token");
        assert_eq!(found.subject.as_deref(), Some("mcp-grant:1"));

        // Revoking a grant's tokens removes them from memory and from the database.
        assert!(store.revoke_subject("mcp-grant:1").await.unwrap() >= 1);
        assert!(
            store
                .get_token("secret-access-token")
                .await
                .unwrap()
                .is_none()
        );
        assert!(store.get_token("other-token").await.unwrap().is_some());
        let store = OAuthStore::open(pool).await.unwrap();
        assert!(
            store
                .get_token("secret-access-token")
                .await
                .unwrap()
                .is_none()
        );
        assert!(store.get_token("other-token").await.unwrap().is_some());
    }

    /// A deleted workspace takes its grants with it but not their tokens; a later grant must not
    /// get the same id, or those tokens would stand for it.
    #[tokio::test]
    async fn grant_ids_are_never_used_again() {
        use crate::workspace::{DiskSizes, IdleStop, MachineSize, RootMode, WorkspaceRef};
        let store = Store::new(pool().await);
        let create = |name: &'static str| {
            let store = &store;
            async move {
                store
                    .create(
                        &WorkspaceRef::parse(name, "alice").unwrap(),
                        RootMode::Ephemeral,
                        DiskSizes::default(),
                        MachineSize::default(),
                        IdleStop::Default,
                        "alice",
                    )
                    .await
                    .unwrap()
            }
        };
        let first = create("one").await;
        let grant = store
            .create_mcp_grant("alice", first.id, "c1", Some("Client"))
            .await
            .unwrap();
        store.delete(first.id).await.unwrap();
        assert!(store.use_mcp_grant(grant.id).await.unwrap().is_none());
        let second = create("two").await;
        let next = store
            .create_mcp_grant("bob", second.id, "c2", None)
            .await
            .unwrap();
        assert_ne!(next.id, grant.id);
        assert_eq!(
            store.mcp_grants("bob").await.unwrap(),
            std::slice::from_ref(&next)
        );
        assert!(!store.delete_mcp_grant("alice", next.id).await.unwrap());
        assert!(store.delete_mcp_grant("bob", next.id).await.unwrap());
    }

    #[test]
    fn grant_subjects() {
        assert_eq!(grant_of_subject(&grant_subject(7)), Some(7));
        assert_eq!(grant_of_subject("alice"), None);
        assert_eq!(grant_of_subject("mcp-grant:x"), None);
    }
}
