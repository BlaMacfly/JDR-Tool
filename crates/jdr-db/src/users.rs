//! Identités (MJ et joueurs) et sessions de connexion.

use chrono::{DateTime, Duration, Utc};
use jdr_core::{Role, User, UserId};

use crate::convert::{corrupt, format_timestamp, now, parse_id, parse_timestamp};
use crate::{Database, DbError, DbResult};

/// Nom donné au compte du MJ à sa création ; il peut le changer ensuite.
pub const DEFAULT_GM_NAME: &str = "Maître du jeu";

/// Une session n'est réécrite en base (dernière activité, expiration repoussée)
/// qu'à cet intervalle, pour ne pas transformer chaque lecture en écriture.
const SESSION_TOUCH_INTERVAL: Duration = Duration::minutes(5);

/// Durée de validité d'un code de reconnexion.
pub const LOGIN_CODE_LIFETIME: Duration = Duration::hours(24);

/// Colonnes lues pour construire un [`User`], préfixées par `u.`.
macro_rules! user_columns {
    () => {
        "u.id, u.display_name, u.role, u.created_at"
    };
}

#[derive(sqlx::FromRow)]
pub(crate) struct UserRow {
    id: String,
    display_name: String,
    role: String,
    created_at: String,
}

impl TryFrom<UserRow> for User {
    type Error = DbError;

    fn try_from(row: UserRow) -> Result<Self, Self::Error> {
        Ok(User {
            id: parse_id("users.id", &row.id)?,
            display_name: row.display_name,
            role: Role::from_code(&row.role).ok_or_else(|| corrupt("users.role", row.role))?,
            created_at: parse_timestamp("users.created_at", &row.created_at)?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    #[sqlx(flatten)]
    user: UserRow,
    session_id: String,
    lifetime_secs: i64,
    last_seen_at: String,
    expires_at: String,
}

impl Database {
    /// Compte du maître du jeu, créé s'il n'existe pas encore.
    ///
    /// Les campagnes créées avant l'existence des comptes (phase 1) n'ont pas
    /// de MJ : elles sont rattachées à ce compte.
    pub async fn ensure_gm_account(&self) -> DbResult<User> {
        let now = now();
        let mut tx = self.pool.begin().await?;

        // Une seule instruction : deux serveurs démarrant ensemble sur la même
        // base ne créent pas deux comptes.
        sqlx::query(
            "INSERT INTO users (id, display_name, role, created_at) \
             SELECT ?, ?, 'gm', ? \
             WHERE NOT EXISTS (SELECT 1 FROM users WHERE role = 'gm')",
        )
        .bind(UserId::new().to_string())
        .bind(DEFAULT_GM_NAME)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        let row: UserRow = sqlx::query_as(concat!(
            "SELECT ",
            user_columns!(),
            " FROM users u WHERE u.role = 'gm' \
             ORDER BY u.created_at, u.id LIMIT 1"
        ))
        .fetch_one(&mut *tx)
        .await?;
        let gm = User::try_from(row)?;

        let attached = sqlx::query(
            "INSERT INTO campaign_members \
             (campaign_id, user_id, role, status, requested_at, decided_at) \
             SELECT c.id, ?, 'gm', 'approved', ?, ? FROM campaigns c \
             WHERE NOT EXISTS (SELECT 1 FROM campaign_members m \
                               WHERE m.campaign_id = c.id AND m.role = 'gm')",
        )
        .bind(gm.id.to_string())
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        if attached.rows_affected() > 0 {
            tracing::info!(
                count = attached.rows_affected(),
                "campagnes existantes rattachées au compte du MJ"
            );
        }
        Ok(gm)
    }

    /// Compte du maître du jeu (voir [`Database::ensure_gm_account`]).
    pub async fn gm_account(&self) -> DbResult<User> {
        let row: Option<UserRow> = sqlx::query_as(concat!(
            "SELECT ",
            user_columns!(),
            " FROM users u WHERE u.role = 'gm' \
             ORDER BY u.created_at, u.id LIMIT 1"
        ))
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Crée l'identité d'un joueur. Le nom doit être **déjà validé**.
    pub async fn create_player(&self, display_name: &str) -> DbResult<User> {
        let id = UserId::new();
        sqlx::query(
            "INSERT INTO users (id, display_name, role, created_at) VALUES (?, ?, 'player', ?)",
        )
        .bind(id.to_string())
        .bind(display_name)
        .bind(now())
        .execute(&self.pool)
        .await?;
        self.user(id).await
    }

    pub async fn user(&self, id: UserId) -> DbResult<User> {
        let row: Option<UserRow> = sqlx::query_as(concat!(
            "SELECT ",
            user_columns!(),
            " FROM users u WHERE u.id = ?"
        ))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Change le nom affiché. Le nom doit être **déjà validé**.
    pub async fn rename_user(&self, id: UserId, display_name: &str) -> DbResult<User> {
        let result = sqlx::query("UPDATE users SET display_name = ? WHERE id = ?")
            .bind(display_name)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.user(id).await
    }

    /// Empreinte du mot de passe, s'il y en a un.
    pub async fn password_hash(&self, id: UserId) -> DbResult<Option<String>> {
        let hash: Option<Option<String>> =
            sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
                .bind(id.to_string())
                .fetch_optional(&self.pool)
                .await?;
        hash.ok_or(DbError::NotFound)
    }

    /// Enregistre (ou efface, avec `None`) l'empreinte du mot de passe.
    pub async fn set_password_hash(&self, id: UserId, hash: Option<&str>) -> DbResult<()> {
        let result = sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
            .bind(hash)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// Ouvre une session pour `user`, identifiée par l'empreinte de son jeton.
    pub async fn create_auth_session(
        &self,
        user: UserId,
        token_hash: &str,
        lifetime: Duration,
    ) -> DbResult<()> {
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO auth_sessions \
             (id, user_id, token_hash, lifetime_secs, created_at, last_seen_at, expires_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        // Identifiant de la session : un UUID v7, comme pour toutes les entités.
        .bind(UserId::new().to_string())
        .bind(user.to_string())
        .bind(token_hash)
        .bind(lifetime.num_seconds())
        .bind(format_timestamp(now))
        .bind(format_timestamp(now))
        .bind(format_timestamp(now + lifetime))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Personne à qui appartient le jeton, si sa session est valide.
    ///
    /// Chaque utilisation repousse l'expiration : une session ne se perd que
    /// par une inactivité plus longue que sa durée de vie.
    pub async fn user_for_token(&self, token_hash: &str) -> DbResult<Option<User>> {
        let row: Option<SessionRow> = sqlx::query_as(concat!(
            "SELECT ",
            user_columns!(),
            ", s.id AS session_id, s.lifetime_secs, \
                    s.last_seen_at, s.expires_at \
             FROM auth_sessions s JOIN users u ON u.id = s.user_id \
             WHERE s.token_hash = ?"
        ))
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };

        let now = Utc::now();
        if parse_timestamp("auth_sessions.expires_at", &row.expires_at)? <= now {
            sqlx::query("DELETE FROM auth_sessions WHERE id = ?")
                .bind(&row.session_id)
                .execute(&self.pool)
                .await?;
            return Ok(None);
        }

        let last_seen = parse_timestamp("auth_sessions.last_seen_at", &row.last_seen_at)?;
        if now - last_seen >= SESSION_TOUCH_INTERVAL {
            sqlx::query("UPDATE auth_sessions SET last_seen_at = ?, expires_at = ? WHERE id = ?")
                .bind(format_timestamp(now))
                .bind(format_timestamp(now + Duration::seconds(row.lifetime_secs)))
                .bind(&row.session_id)
                .execute(&self.pool)
                .await?;
        }

        Ok(Some(row.user.try_into()?))
    }

    /// Ferme la session correspondant au jeton (déconnexion).
    pub async fn delete_auth_session(&self, token_hash: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM auth_sessions WHERE token_hash = ?")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Ferme toutes les sessions de `user`, sauf éventuellement celle du jeton
    /// donné (changement de mot de passe : les autres appareils sont déconnectés).
    pub async fn delete_user_sessions(
        &self,
        user: UserId,
        except_token_hash: Option<&str>,
    ) -> DbResult<u64> {
        let result =
            sqlx::query("DELETE FROM auth_sessions WHERE user_id = ? AND token_hash IS NOT ?")
                .bind(user.to_string())
                .bind(except_token_hash)
                .execute(&self.pool)
                .await?;
        Ok(result.rows_affected())
    }

    /// Supprime les sessions et les codes de reconnexion expirés.
    pub async fn purge_expired_sessions(&self) -> DbResult<u64> {
        let now = now();
        let sessions = sqlx::query("DELETE FROM auth_sessions WHERE expires_at <= ?")
            .bind(&now)
            .execute(&self.pool)
            .await?;
        let codes = sqlx::query("DELETE FROM login_codes WHERE expires_at <= ?")
            .bind(&now)
            .execute(&self.pool)
            .await?;
        Ok(sessions.rows_affected() + codes.rows_affected())
    }

    /// Enregistre un code de reconnexion pour `user`, identifié par son
    /// empreinte, et renvoie sa date d'expiration. Un seul code est valable à
    /// la fois par personne : le précédent est annulé.
    pub async fn create_login_code(
        &self,
        user: UserId,
        code_hash: &str,
    ) -> DbResult<DateTime<Utc>> {
        let now = Utc::now();
        let expires_at = now + LOGIN_CODE_LIFETIME;
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM login_codes WHERE user_id = ?")
            .bind(user.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO login_codes (code_hash, user_id, created_at, expires_at) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(code_hash)
        .bind(user.to_string())
        .bind(format_timestamp(now))
        .bind(format_timestamp(expires_at))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(expires_at)
    }

    /// Consomme un code de reconnexion : renvoie son titulaire s'il est
    /// valable. Le code est supprimé dans tous les cas, il ne sert qu'une fois.
    pub async fn consume_login_code(&self, code_hash: &str) -> DbResult<Option<User>> {
        let found: Option<(String, String)> = sqlx::query_as(
            "DELETE FROM login_codes WHERE code_hash = ? RETURNING user_id, expires_at",
        )
        .bind(code_hash)
        .fetch_optional(&self.pool)
        .await?;
        let Some((user_id, expires_at)) = found else {
            return Ok(None);
        };
        if parse_timestamp("login_codes.expires_at", &expires_at)? <= Utc::now() {
            return Ok(None);
        }
        let user = self
            .user(parse_id("login_codes.user_id", &user_id)?)
            .await?;
        Ok(Some(user))
    }
}
