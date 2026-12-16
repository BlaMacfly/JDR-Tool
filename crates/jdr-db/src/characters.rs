//! Personnages d'une campagne.

use jdr_core::{
    AssetId, CampaignId, Character, CharacterDraft, CharacterId, CharacterKind, CharacterProfile,
    CharacterRole, CharacterSheet, InventoryEntryId, NpcDetails, TemplateCopies, UserId,
};
use sqlx::AnyConnection;

use crate::abilities::carry_abilities_over;
use crate::assets::{NewImage, delete_image, insert_image, parse_asset_id};
use crate::convert::{corrupt, now, parse_id, parse_timestamp};
use crate::inventory::carry_inventory_over;
use crate::journal::carry_journal_over;
use crate::magic::carry_magic_over;
use crate::sql::{self, Backend, Flag};
use crate::states::carry_states_over;
use crate::stats::carry_stats_over;
use crate::trade::{carry_purse_over, copy_trade, remove_stall};
use crate::{Database, DbError, DbResult};

/// Colonnes lues pour construire un [`Character`], préfixées par `ch.`.
macro_rules! character_columns {
    () => {
        "ch.id, ch.campaign_id, ch.name, ch.concept, ch.description, ch.gm_notes, \
         ch.portrait_id, ch.owner_id, ch.sheet, ch.kind, ch.template, ch.revealed, \
         ch.location_id, ch.npc, ch.created_at, ch.updated_at"
    };
}

/// Condition SQL : l'utilisateur lié au premier paramètre `?` suivant est un
/// joueur accepté de la campagne liée au second.
macro_rules! approved_player {
    () => {
        "EXISTS (SELECT 1 FROM campaign_members m \
                 WHERE m.user_id = ? AND m.campaign_id = ? \
                   AND m.role = 'player' AND m.status = 'approved')"
    };
}

/// Un personnage et le nom du joueur à qui il est confié.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedCharacter {
    pub character: Character,
    pub owner_name: Option<String>,
}

#[derive(sqlx::FromRow)]
struct CharacterRow {
    id: String,
    campaign_id: String,
    name: String,
    concept: String,
    description: String,
    gm_notes: String,
    portrait_id: Option<String>,
    owner_id: Option<String>,
    sheet: String,
    kind: String,
    #[sqlx(try_from = "Flag")]
    template: bool,
    #[sqlx(try_from = "Flag")]
    revealed: bool,
    location_id: Option<String>,
    npc: String,
    created_at: String,
    updated_at: String,
}

impl TryFrom<CharacterRow> for Character {
    type Error = DbError;

    fn try_from(row: CharacterRow) -> Result<Self, Self::Error> {
        Ok(Character {
            id: parse_id("characters.id", &row.id)?,
            campaign_id: parse_id("characters.campaign_id", &row.campaign_id)?,
            name: row.name,
            concept: row.concept,
            description: row.description,
            gm_notes: row.gm_notes,
            portrait: parse_asset_id("characters.portrait_id", row.portrait_id.as_deref())?,
            owner: row
                .owner_id
                .as_deref()
                .map(|id| parse_id("characters.owner_id", id))
                .transpose()?,
            sheet: serde_json::from_str(&row.sheet)
                .map_err(|e| corrupt("characters.sheet", e.to_string()))?,
            role: CharacterRole {
                kind: CharacterKind::from_code(&row.kind)
                    .ok_or_else(|| corrupt("characters.kind", row.kind.clone()))?,
                template: row.template,
                revealed: row.revealed,
                location: row
                    .location_id
                    .as_deref()
                    .map(|id| parse_id("characters.location_id", id))
                    .transpose()?,
                details: serde_json::from_str(&row.npc)
                    .map_err(|e| corrupt("characters.npc", e.to_string()))?,
            },
            created_at: parse_timestamp("characters.created_at", &row.created_at)?,
            updated_at: parse_timestamp("characters.updated_at", &row.updated_at)?,
        })
    }
}

/// Reprend les personnages confiés à un joueur qui quitte la campagne (retrait,
/// exclusion, départ) : ils redeviennent libres.
pub(crate) async fn release_characters_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    player: UserId,
) -> DbResult<()> {
    sql::query(
        "UPDATE characters SET owner_id = NULL, updated_at = ? \
         WHERE campaign_id = ? AND owner_id = ?",
    )
    .bind(now())
    .bind(campaign.to_string())
    .bind(player.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct OwnedCharacterRow {
    #[sqlx(flatten)]
    character: CharacterRow,
    owner_name: Option<String>,
}

impl Database {
    /// Crée un personnage joueur à partir d'une saisie **déjà validée** (voir
    /// [`CharacterDraft::normalized`]).
    pub async fn create_character(
        &self,
        campaign: CampaignId,
        draft: &CharacterDraft,
    ) -> DbResult<Character> {
        self.create_character_with_role(campaign, draft, &CharacterRole::default())
            .await
    }

    /// Crée un personnage de n'importe quel genre ; rôle **déjà validé** et
    /// lieu de la campagne.
    pub async fn create_character_with_role(
        &self,
        campaign: CampaignId,
        draft: &CharacterDraft,
        role: &CharacterRole,
    ) -> DbResult<Character> {
        let id = CharacterId::new();
        let now = now();
        sql::query(
            "INSERT INTO characters \
             (id, campaign_id, name, concept, description, gm_notes, sheet, kind, template, \
              revealed, location_id, npc, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(&draft.profile.name)
        .bind(&draft.profile.concept)
        .bind(&draft.profile.description)
        .bind(&draft.gm_notes)
        .bind(sheet_json(&draft.profile.sheet)?)
        .bind(role.kind.code())
        .bind(role.template)
        .bind(role.revealed)
        .bind(role.location.map(|l| l.to_string()))
        .bind(npc_json(&role.details)?)
        .bind(&now)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        self.character(campaign, id).await
    }

    /// Change le rôle d'un personnage ; rôle **déjà validé** et lieu de la
    /// campagne. Un personnage qui ne peut plus être joué redevient libre ;
    /// un modèle quitte ses factions et perd ses liens.
    pub async fn set_character_role(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        role: &CharacterRole,
    ) -> DbResult<Character> {
        let mut tx = self.pool.begin().await?;
        let result = sql::query(
            "UPDATE characters \
             SET kind = ?, template = ?, revealed = ?, location_id = ?, npc = ?, \
                 owner_id = CASE WHEN ? THEN owner_id ELSE NULL END, updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(role.kind.code())
        .bind(role.template)
        .bind(role.revealed)
        .bind(role.location.map(|l| l.to_string()))
        .bind(npc_json(&role.details)?)
        .bind(role.playable())
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        if role.template {
            detach_from_society(&mut tx, id).await?;
        }
        // Un personnage joueur ne tient pas d'étal.
        if role.kind == CharacterKind::Player {
            remove_stall(&mut tx, campaign, id).await?;
        }
        tx.commit().await?;
        self.character(campaign, id).await
    }

    /// Crée des personnages à partir d'un modèle : fiche, portrait,
    /// statistiques, compétences, inventaire, bourse, étal et rôle (sauf le genre, choisi,
    /// et « connu des joueurs », à décider pour chacun).
    pub async fn copy_template(
        &self,
        campaign: CampaignId,
        template: CharacterId,
        copies: &TemplateCopies,
    ) -> DbResult<Vec<Character>> {
        let model = self.character(campaign, template).await?;
        let mut tx = self.pool.begin().await?;
        let mut created = Vec::new();
        for name in copies.names() {
            let id = CharacterId::new();
            let now = now();
            let portrait = match model.portrait {
                Some(portrait) => {
                    let copy = AssetId::new();
                    sql::query(
                        "INSERT INTO assets \
                         (id, campaign_id, sha256, format, byte_size, width, height, created_at) \
                         SELECT ?, campaign_id, sha256, format, byte_size, width, height, ? \
                         FROM assets WHERE id = ?",
                    )
                    .bind(copy.to_string())
                    .bind(&now)
                    .bind(portrait.to_string())
                    .execute(&mut *tx)
                    .await?;
                    Some(copy)
                }
                None => None,
            };
            sql::query(
                "INSERT INTO characters \
                 (id, campaign_id, name, concept, description, gm_notes, portrait_id, sheet, \
                  kind, template, revealed, location_id, npc, created_at, updated_at) \
                 SELECT ?, campaign_id, ?, concept, description, gm_notes, ?, sheet, ?, FALSE, FALSE, \
                        location_id, npc, ?, ? \
                 FROM characters WHERE id = ?",
            )
            .bind(id.to_string())
            .bind(&name)
            .bind(portrait.map(|p| p.to_string()))
            .bind(copies.kind.code())
            .bind(&now)
            .bind(&now)
            .bind(template.to_string())
            .execute(&mut *tx)
            .await?;
            sql::query(
                "INSERT INTO character_stats (character_id, stat_id, rank_id, value, updated_at) \
                 SELECT ?, stat_id, rank_id, value, ? FROM character_stats \
                 WHERE character_id = ?",
            )
            .bind(id.to_string())
            .bind(&now)
            .bind(template.to_string())
            .execute(&mut *tx)
            .await?;
            sql::query(
                "INSERT INTO character_abilities \
                 (character_id, ability_id, rank_id, value, note, updated_at) \
                 SELECT ?, ability_id, rank_id, value, note, ? FROM character_abilities \
                 WHERE character_id = ?",
            )
            .bind(id.to_string())
            .bind(&now)
            .bind(template.to_string())
            .execute(&mut *tx)
            .await?;
            let entries: Vec<String> = sql::query_scalar(
                "SELECT id FROM inventory_entries WHERE character_id = ? ORDER BY position",
            )
            .bind(template.to_string())
            .fetch_all(&mut *tx)
            .await?;
            for entry in entries {
                sql::query(
                    "INSERT INTO inventory_entries \
                         (id, character_id, item_id, rarity_id, quality_id, used, position, \
                          quantity, note, slot_id, updated_at) \
                     SELECT ?, ?, item_id, rarity_id, quality_id, used, position, quantity, note, \
                            slot_id, ? \
                     FROM inventory_entries WHERE id = ?",
                )
                .bind(InventoryEntryId::new().to_string())
                .bind(id.to_string())
                .bind(&now)
                .bind(entry)
                .execute(&mut *tx)
                .await?;
            }
            let with_stall = copies.kind != CharacterKind::Player;
            copy_trade(&mut tx, campaign, template, id, with_stall).await?;
            created.push(id);
        }
        tx.commit().await?;
        let mut characters = Vec::with_capacity(created.len());
        for id in created {
            characters.push(self.character(campaign, id).await?);
        }
        Ok(characters)
    }

    /// Les personnages d'une campagne, par ordre alphabétique, avec le nom du
    /// joueur à qui chacun est confié.
    pub async fn characters(&self, campaign: CampaignId) -> DbResult<Vec<OwnedCharacter>> {
        let rows: Vec<OwnedCharacterRow> = sql::query_as(concat!(
            "SELECT ",
            character_columns!(),
            ", u.display_name AS owner_name \
             FROM characters ch LEFT JOIN users u ON u.id = ch.owner_id \
             WHERE ch.campaign_id = ? ORDER BY ch.name, ch.id"
        ))
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(OwnedCharacter {
                    character: row.character.try_into()?,
                    owner_name: row.owner_name,
                })
            })
            .collect()
    }

    /// Un personnage de la campagne.
    pub async fn character(&self, campaign: CampaignId, id: CharacterId) -> DbResult<Character> {
        let row: Option<CharacterRow> = sql::query_as(concat!(
            "SELECT ",
            character_columns!(),
            " FROM characters ch WHERE ch.id = ? AND ch.campaign_id = ?"
        ))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Les personnages confiés à un joueur dans la campagne.
    pub async fn characters_of_player(
        &self,
        campaign: CampaignId,
        player: UserId,
    ) -> DbResult<Vec<Character>> {
        let rows: Vec<CharacterRow> = sql::query_as(concat!(
            "SELECT ",
            character_columns!(),
            " FROM characters ch WHERE ch.campaign_id = ? AND ch.owner_id = ? \
             ORDER BY ch.name, ch.id"
        ))
        .bind(campaign.to_string())
        .bind(player.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(Character::try_from).collect()
    }

    /// Les personnages que le MJ n'a confiés à personne.
    pub async fn unassigned_characters(&self, campaign: CampaignId) -> DbResult<Vec<Character>> {
        let rows: Vec<CharacterRow> = sql::query_as(concat!(
            "SELECT ",
            character_columns!(),
            " FROM characters ch WHERE ch.campaign_id = ? AND ch.owner_id IS NULL \
               AND ch.kind = 'player' AND ch.template = FALSE \
             ORDER BY ch.name, ch.id"
        ))
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(Character::try_from).collect()
    }

    /// Modification par le MJ, **déjà validée**.
    pub async fn update_character(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        draft: &CharacterDraft,
    ) -> DbResult<Character> {
        self.update_character_with(campaign, id, None, |_| Ok::<_, DbError>(draft.clone()))
            .await
    }

    /// Modification de sa présentation par le joueur à qui le personnage est
    /// confié (`NotFound` s'il ne l'est pas, ou plus).
    pub async fn update_character_profile(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        owner: UserId,
        profile: &CharacterProfile,
    ) -> DbResult<Character> {
        self.update_character_with(campaign, id, Some(owner), |current| {
            Ok::<_, DbError>(CharacterDraft {
                profile: profile.clone(),
                gm_notes: current.gm_notes.clone(),
            })
        })
        .await
    }

    /// Modifie la fiche d'après sa version enregistrée : `change` reçoit
    /// cette version et rend la nouvelle (**déjà validée**). Lecture et
    /// écriture se font dans une même transaction exclusive : deux
    /// enregistrements simultanés ne peuvent pas partir de la même version.
    ///
    /// `owner` : le joueur à qui le personnage doit être confié (`NotFound`
    /// sinon).
    pub async fn update_character_with<E: From<DbError>>(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        owner: Option<UserId>,
        change: impl FnOnce(&Character) -> Result<CharacterDraft, E>,
    ) -> Result<Character, E> {
        // Lecture et écriture forment un tout : sous SQLite, la transaction
        // prend d'emblée le verrou d'écriture ; sous PostgreSQL, la ligne lue
        // reste verrouillée jusqu'à la fin.
        let mut tx = self.begin_write().await.map_err(DbError::from)?;
        let read = concat!(
            "SELECT ",
            character_columns!(),
            " FROM characters ch WHERE ch.id = ?1 AND ch.campaign_id = ?2 \
             AND (?3 IS NULL OR ch.owner_id = ?3)"
        );
        let locked;
        let read = match self.backend {
            Backend::Sqlite => read,
            Backend::Postgres => {
                locked = format!("{read} FOR UPDATE");
                locked.as_str()
            }
        };
        let row: Option<CharacterRow> = sql::query_as(read)
            .bind(id.to_string())
            .bind(campaign.to_string())
            .bind(owner.map(|owner| owner.to_string()))
            .fetch_optional(&mut *tx)
            .await
            .map_err(DbError::from)?;
        let current = Character::try_from(row.ok_or(DbError::NotFound)?)?;
        let draft = change(&current)?;
        sql::query(
            "UPDATE characters \
             SET name = ?, concept = ?, description = ?, gm_notes = ?, sheet = ?, \
                 updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(&draft.profile.name)
        .bind(&draft.profile.concept)
        .bind(&draft.profile.description)
        .bind(&draft.gm_notes)
        .bind(sheet_json(&draft.profile.sheet)?)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
        tx.commit().await.map_err(DbError::from)?;
        Ok(self.character(campaign, id).await?)
    }

    /// Supprime un personnage et son portrait.
    pub async fn delete_character(&self, campaign: CampaignId, id: CharacterId) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let portrait: Option<Option<String>> = sql::query_scalar(
            "SELECT portrait_id FROM characters WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(portrait) = portrait else {
            return Err(DbError::NotFound);
        };
        remove_stall(&mut tx, campaign, id).await?;
        sql::query("DELETE FROM characters WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(portrait) = parse_asset_id("characters.portrait_id", portrait.as_deref())? {
            delete_image(&mut tx, portrait).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Confie le personnage à un joueur accepté de la campagne, ou le reprend
    /// (`None`). `NotFound` si le personnage n'existe pas ou si le joueur n'est
    /// pas (ou plus) accepté.
    pub async fn set_character_owner(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        owner: Option<UserId>,
    ) -> DbResult<Character> {
        let result = match owner {
            Some(owner) => {
                sql::query(concat!(
                    "UPDATE characters SET owner_id = ?, updated_at = ? \
                     WHERE id = ? AND campaign_id = ? AND kind = 'player' AND template = FALSE \
                       AND ",
                    approved_player!()
                ))
                .bind(owner.to_string())
                .bind(now())
                .bind(id.to_string())
                .bind(campaign.to_string())
                .bind(owner.to_string())
                .bind(campaign.to_string())
                .execute(&self.pool)
                .await?
            }
            None => {
                sql::query(
                    "UPDATE characters SET owner_id = NULL, updated_at = ? \
                     WHERE id = ? AND campaign_id = ?",
                )
                .bind(now())
                .bind(id.to_string())
                .bind(campaign.to_string())
                .execute(&self.pool)
                .await?
            }
        };
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.character(campaign, id).await
    }

    /// Un joueur accepté qui n'a pas encore de personnage choisit l'un de ceux
    /// que le MJ n'a confiés à personne. Faux si ce n'est plus possible (pris
    /// entre-temps, joueur déjà pourvu…).
    pub async fn claim_character(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        player: UserId,
    ) -> DbResult<bool> {
        let result = sql::query(concat!(
            "UPDATE characters SET owner_id = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ? AND owner_id IS NULL \
               AND kind = 'player' AND template = FALSE \
               AND NOT EXISTS (SELECT 1 FROM characters other \
                               WHERE other.campaign_id = ? AND other.owner_id = ?) \
               AND ",
            approved_player!()
        ))
        .bind(player.to_string())
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(campaign.to_string())
        .bind(player.to_string())
        .bind(player.to_string())
        .bind(campaign.to_string())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Le joueur rend un personnage qui lui était confié. Faux s'il ne l'était
    /// pas.
    pub async fn release_character(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        player: UserId,
    ) -> DbResult<bool> {
        let result = sql::query(
            "UPDATE characters SET owner_id = NULL, updated_at = ? \
             WHERE id = ? AND campaign_id = ? AND owner_id = ?",
        )
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(player.to_string())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Transfère un personnage (et son portrait) vers une autre campagne. Il
    /// reste confié à son joueur si celui-ci est accepté dans la nouvelle
    /// campagne ; sinon il redevient libre.
    pub async fn transfer_character(
        &self,
        from: CampaignId,
        id: CharacterId,
        to: CampaignId,
    ) -> DbResult<Character> {
        let mut tx = self.pool.begin().await?;
        // Les expressions de `SET` lisent la ligne avant modification :
        // `characters.owner_id` est le joueur actuel.
        let result = sql::query(
            "UPDATE characters \
             SET campaign_id = ?, updated_at = ?, \
                 owner_id = CASE WHEN EXISTS ( \
                     SELECT 1 FROM campaign_members m \
                     WHERE m.user_id = characters.owner_id AND m.campaign_id = ? \
                       AND m.role = 'player' AND m.status = 'approved' \
                 ) THEN owner_id ELSE NULL END \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(to.to_string())
        .bind(now())
        .bind(to.to_string())
        .bind(id.to_string())
        .bind(from.to_string())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        sql::query(
            "UPDATE assets SET campaign_id = ? \
             WHERE id = (SELECT portrait_id FROM characters WHERE id = ?)",
        )
        .bind(to.to_string())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        carry_stats_over(&mut tx, id, from, to).await?;
        carry_abilities_over(&mut tx, id, from, to).await?;
        carry_magic_over(&mut tx, id, from, to).await?;
        carry_states_over(&mut tx, id, from, to).await?;
        carry_inventory_over(&mut tx, id, from, to).await?;
        carry_purse_over(&mut tx, id, from, to).await?;
        carry_journal_over(&mut tx, id, to).await?;
        // Factions, liens, lieu et événements restent dans l'ancienne campagne.
        detach_from_society(&mut tx, id).await?;
        sql::query("UPDATE characters SET location_id = NULL WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        sql::query("DELETE FROM world_event_links WHERE character_id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.character(to, id).await
    }

    /// Remplace (ou retire, avec `None`) le portrait d'un personnage.
    pub async fn set_character_portrait(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        image: Option<&NewImage>,
    ) -> DbResult<Character> {
        let mut tx = self.pool.begin().await?;
        let previous: Option<Option<String>> = sql::query_scalar(
            "SELECT portrait_id FROM characters WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(previous) = previous else {
            return Err(DbError::NotFound);
        };
        let portrait = match image {
            Some(image) => Some(insert_image(&mut tx, campaign, image).await?),
            None => None,
        };
        sql::query("UPDATE characters SET portrait_id = ?, updated_at = ? WHERE id = ?")
            .bind(portrait.map(|id| id.to_string()))
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(previous) = parse_asset_id("characters.portrait_id", previous.as_deref())? {
            delete_image(&mut tx, previous).await?;
        }
        tx.commit().await?;
        self.character(campaign, id).await
    }
}

/// Détails de PNJ, tels qu'ils sont rangés dans la base.
pub(crate) fn npc_json(details: &NpcDetails) -> DbResult<String> {
    serde_json::to_string(details).map_err(|e| corrupt("characters.npc", e.to_string()))
}

/// Retire un personnage de ses factions (membre, dirigeant), des secrets de
/// relations qu'il connaissait et de ses liens avec d'autres personnages.
pub(crate) async fn detach_from_society(conn: &mut AnyConnection, id: CharacterId) -> DbResult<()> {
    let id = id.to_string();
    for statement in [
        "DELETE FROM faction_members WHERE character_id = ?1",
        "UPDATE factions SET leader_id = NULL WHERE leader_id = ?1",
        "DELETE FROM faction_relation_witnesses WHERE character_id = ?1",
        "DELETE FROM character_bonds WHERE from_id = ?1 OR to_id = ?1",
    ] {
        sql::query(statement).bind(&id).execute(&mut *conn).await?;
    }
    Ok(())
}

/// Fiche complète, telle qu'elle est rangée dans la base.
pub(crate) fn sheet_json(sheet: &CharacterSheet) -> DbResult<String> {
    serde_json::to_string(sheet).map_err(|e| corrupt("characters.sheet", e.to_string()))
}
