//! États personnalisés : catalogue de la campagne et états posés sur chaque
//! personnage.

use std::collections::HashMap;

use jdr_core::inventory::StatModifier;
use jdr_core::states::{
    CharacterState, DEFAULT_STATES, STATES_MAX, StateDefinition, StateDraft, StateKind,
};
use jdr_core::{CampaignId, CharacterId, StateId};
use sqlx::AnyConnection;

use crate::convert::{corrupt, now, parse_id};
use crate::sql;
use crate::stats::character_of_campaign;
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct StateRow {
    id: String,
    kind: String,
    name: String,
    icon: String,
    color: String,
    description: String,
    duration: String,
}

/// Les états de la campagne, par genre puis par nom, avec leurs effets.
pub(crate) async fn states_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<StateDefinition>> {
    let rows: Vec<StateRow> = sql::query_as(
        "SELECT id, kind, name, icon, color, description, duration FROM state_definitions \
         WHERE campaign_id = ? ORDER BY lower(name), id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let modifiers: Vec<(String, String, i32, i32)> = sql::query_as(
        "SELECT m.state_id, m.stat_id, m.ranks, m.value FROM state_modifiers m \
         JOIN state_definitions s ON s.id = m.state_id \
         WHERE s.campaign_id = ? ORDER BY m.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut by_state: HashMap<String, Vec<StatModifier>> = HashMap::new();
    for (state, stat, ranks, value) in modifiers {
        by_state.entry(state).or_default().push(StatModifier {
            stat: parse_id("state_modifiers.stat_id", &stat)?,
            ranks,
            value,
        });
    }
    let mut states = rows
        .into_iter()
        .map(|row| {
            Ok(StateDefinition {
                id: parse_id("state_definitions.id", &row.id)?,
                kind: StateKind::from_code(&row.kind)
                    .ok_or_else(|| corrupt("state_definitions.kind", &row.kind))?,
                modifiers: by_state.remove(&row.id).unwrap_or_default(),
                name: row.name,
                icon: row.icon,
                color: row.color,
                description: row.description,
                duration: row.duration,
            })
        })
        .collect::<DbResult<Vec<_>>>()?;
    states.sort_by_key(|s| s.kind);
    Ok(states)
}

/// Les états d'un personnage, dans l'ordre où ils ont été posés.
pub(crate) async fn character_states_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
) -> DbResult<Vec<CharacterState>> {
    let rows: Vec<(String, String)> = sql::query_as(
        "SELECT cs.state_id, cs.note FROM character_states cs \
         JOIN state_definitions s ON s.id = cs.state_id \
         WHERE cs.character_id = ? AND s.campaign_id = ? ORDER BY cs.position",
    )
    .bind(character.to_string())
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|(state, note)| {
            Ok(CharacterState {
                state: parse_id("character_states.state_id", &state)?,
                note,
            })
        })
        .collect()
}

async fn write_modifiers(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    state: StateId,
    modifiers: &[StatModifier],
) -> DbResult<()> {
    sql::query("DELETE FROM state_modifiers WHERE state_id = ?")
        .bind(state.to_string())
        .execute(&mut *conn)
        .await?;
    for (position, modifier) in modifiers.iter().enumerate() {
        // Une statistique supprimée entre-temps : l'effet est abandonné.
        sql::query(
            "INSERT INTO state_modifiers (state_id, stat_id, position, ranks, value) \
             SELECT ?, id, ?, ?, ? FROM stat_definitions WHERE id = ? AND campaign_id = ?",
        )
        .bind(state.to_string())
        .bind(position as i64)
        .bind(modifier.ranks)
        .bind(modifier.value)
        .bind(modifier.stat.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Ajoute un état **déjà validé**, sous son identifiant.
pub(crate) async fn insert_state(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    state: &StateDefinition,
) -> DbResult<()> {
    let now = now();
    sql::query(
        "INSERT INTO state_definitions \
             (id, campaign_id, kind, name, icon, color, description, duration, created_at, \
              updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(state.id.to_string())
    .bind(campaign.to_string())
    .bind(state.kind.code())
    .bind(&state.name)
    .bind(&state.icon)
    .bind(&state.color)
    .bind(&state.description)
    .bind(&state.duration)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    write_modifiers(conn, campaign, state.id, &state.modifiers).await
}

/// Écrit les états d'un personnage (déjà validés), à la place des anciens.
pub(crate) async fn write_character_states(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
    states: &[CharacterState],
) -> DbResult<()> {
    let now = now();
    sql::query("DELETE FROM character_states WHERE character_id = ?")
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    for (position, entry) in states.iter().enumerate() {
        sql::query(
            "INSERT INTO character_states (character_id, state_id, position, note, updated_at) \
             SELECT ?, id, ?, ?, ? FROM state_definitions WHERE id = ? AND campaign_id = ?",
        )
        .bind(character.to_string())
        .bind(position as i64)
        .bind(&entry.note)
        .bind(&now)
        .bind(entry.state.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Les états proposés à la création d'une campagne, sans effets chiffrés
/// (le MJ les ajoute selon ses règles). Rien si la campagne en a déjà.
pub(crate) async fn seed_default_states(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<usize> {
    let count: i64 =
        sql::query_scalar("SELECT COUNT(*) FROM state_definitions WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_one(&mut *conn)
            .await?;
    if count > 0 {
        return Ok(0);
    }
    for (kind, name, icon, color, description) in DEFAULT_STATES {
        let state = StateDefinition {
            id: StateId::new(),
            kind,
            name: name.into(),
            icon: icon.into(),
            color: color.into(),
            description: description.into(),
            duration: String::new(),
            modifiers: Vec::new(),
        };
        insert_state(conn, campaign, &state).await?;
    }
    Ok(DEFAULT_STATES.len())
}

/// Reporte les états d'un personnage transféré vers ceux de même nom de la
/// campagne d'arrivée ; le reste est abandonné.
pub(crate) async fn carry_states_over(
    conn: &mut AnyConnection,
    character: CharacterId,
    from: CampaignId,
    to: CampaignId,
) -> DbResult<()> {
    sql::query(
        // Deux états d'origine peuvent mener au même état d'arrivée : le premier
        // de la liste du personnage l'emporte.
        "INSERT INTO character_states (character_id, state_id, position, note, updated_at) \
         SELECT character_id, state_id, position, note, ?1 FROM ( \
           SELECT cs.character_id AS character_id, target.id AS state_id, \
                  cs.position AS position, cs.note AS note, \
                  ROW_NUMBER() OVER (PARTITION BY target.id \
                                     ORDER BY cs.position, cs.state_id) AS rank_in_target \
           FROM character_states cs \
           JOIN state_definitions source ON source.id = cs.state_id AND source.campaign_id = ?2 \
           JOIN state_definitions target ON target.campaign_id = ?3 \
                                        AND lower(target.name) = lower(source.name) \
           WHERE cs.character_id = ?4 \
         ) found WHERE rank_in_target = 1",
    )
    .bind(now())
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(character.to_string())
    .execute(&mut *conn)
    .await?;
    sql::query(
        "DELETE FROM character_states WHERE character_id = ? \
         AND state_id IN (SELECT id FROM state_definitions WHERE campaign_id = ?)",
    )
    .bind(character.to_string())
    .bind(from.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

impl Database {
    /// Les états de la campagne, par genre puis par nom.
    pub async fn states(&self, campaign: CampaignId) -> DbResult<Vec<StateDefinition>> {
        let mut conn = self.pool.acquire().await?;
        states_of(&mut conn, campaign).await
    }

    /// Nombre de personnages qui portent chaque état.
    pub async fn state_usage(&self, campaign: CampaignId) -> DbResult<HashMap<StateId, u32>> {
        let rows: Vec<(String, i64)> = sql::query_as(
            "SELECT cs.state_id, COUNT(*) FROM character_states cs \
             JOIN state_definitions s ON s.id = cs.state_id \
             WHERE s.campaign_id = ? GROUP BY cs.state_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, n)| {
                Ok((
                    parse_id("character_states.state_id", &id)?,
                    u32::try_from(n).unwrap_or(u32::MAX),
                ))
            })
            .collect()
    }

    async fn state(&self, campaign: CampaignId, id: StateId) -> DbResult<StateDefinition> {
        self.states(campaign)
            .await?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or(DbError::NotFound)
    }

    /// Ajoute un état **déjà validé**. `Conflict` si la campagne en a déjà
    /// [`STATES_MAX`].
    pub async fn create_state(
        &self,
        campaign: CampaignId,
        state: &StateDefinition,
    ) -> DbResult<StateDefinition> {
        let mut tx = self.pool.begin().await?;
        let count: i64 =
            sql::query_scalar("SELECT COUNT(*) FROM state_definitions WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_one(&mut *tx)
                .await?;
        if count >= STATES_MAX as i64 {
            return Err(DbError::Conflict);
        }
        insert_state(&mut tx, campaign, state).await?;
        tx.commit().await?;
        self.state(campaign, state.id).await
    }

    /// Modifie un état par une saisie **déjà validée**. `NotFound` s'il
    /// n'est pas de la campagne.
    pub async fn update_state(
        &self,
        campaign: CampaignId,
        id: StateId,
        draft: &StateDraft,
    ) -> DbResult<StateDefinition> {
        let mut tx = self.pool.begin().await?;
        let done = sql::query(
            "UPDATE state_definitions SET kind = ?, name = ?, icon = ?, color = ?, \
                 description = ?, duration = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(draft.kind.code())
        .bind(&draft.name)
        .bind(&draft.icon)
        .bind(&draft.color)
        .bind(&draft.description)
        .bind(&draft.duration)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        write_modifiers(&mut tx, campaign, id, &draft.modifiers).await?;
        tx.commit().await?;
        self.state(campaign, id).await
    }

    /// Supprime un état et le retire des personnages. Renvoie ce qu'il
    /// était.
    pub async fn delete_state(
        &self,
        campaign: CampaignId,
        id: StateId,
    ) -> DbResult<StateDefinition> {
        let state = self.state(campaign, id).await?;
        sql::query("DELETE FROM state_definitions WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&self.pool)
            .await?;
        Ok(state)
    }

    /// Ajoute les états de départ à une campagne qui n'en a aucun.
    pub async fn seed_states(&self, campaign: CampaignId) -> DbResult<usize> {
        let mut tx = self.pool.begin().await?;
        let added = seed_default_states(&mut tx, campaign).await?;
        tx.commit().await?;
        Ok(added)
    }

    /// Les états d'un personnage. `NotFound` s'il n'est pas de la campagne.
    pub async fn character_states(
        &self,
        campaign: CampaignId,
        character: CharacterId,
    ) -> DbResult<Vec<CharacterState>> {
        let mut conn = self.pool.acquire().await?;
        character_of_campaign(&mut conn, campaign, character).await?;
        character_states_of(&mut conn, campaign, character).await
    }

    /// Remplace les états d'un personnage par une saisie **déjà validée**.
    pub async fn set_character_states(
        &self,
        campaign: CampaignId,
        character: CharacterId,
        states: &[CharacterState],
    ) -> DbResult<Vec<CharacterState>> {
        let mut tx = self.pool.begin().await?;
        character_of_campaign(&mut tx, campaign, character).await?;
        write_character_states(&mut tx, campaign, character, states).await?;
        sql::query("UPDATE characters SET updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.character_states(campaign, character).await
    }
}
