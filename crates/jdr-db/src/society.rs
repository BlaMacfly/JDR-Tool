//! Factions, relations entre factions et liens entre personnages.

use std::collections::{HashMap, HashSet};

use jdr_core::society::{BONDS_MAX, FACTIONS_MAX};
use jdr_core::{
    AssetId, Bond, BondDraft, BondId, BondKind, BondSecrecy, CampaignId, CharacterId, Faction,
    FactionDetails, FactionDraft, FactionId, FactionKind, FactionMember, FactionRelation,
    FactionRelationChange, LocationId, RelationTerms, Secrecy, Standing,
};
use sqlx::SqliteConnection;

use crate::assets::{NewImage, delete_image, insert_image, parse_asset_id};
use crate::convert::{corrupt, now, parse_id};
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct FactionRow {
    id: String,
    name: String,
    kind: String,
    emblem_id: Option<String>,
    details: String,
    leader_id: Option<String>,
    power: i64,
    stability: i64,
    revealed: bool,
}

#[derive(sqlx::FromRow)]
struct RelationRow {
    faction_a: String,
    faction_b: String,
    standing: String,
    official: Option<String>,
    value: Option<i64>,
    secrecy: String,
    note: String,
}

#[derive(sqlx::FromRow)]
struct BondRow {
    id: String,
    from_id: String,
    to_id: String,
    kind: String,
    intensity: i64,
    secrecy: String,
    note: String,
}

fn gauge(context: &'static str, value: i64) -> DbResult<u8> {
    u8::try_from(value).map_err(|_| corrupt(context, value.to_string()))
}

fn standing(context: &'static str, code: &str) -> DbResult<Standing> {
    Standing::from_code(code).ok_or_else(|| corrupt(context, code.to_owned()))
}

fn details_json(details: &FactionDetails) -> DbResult<String> {
    serde_json::to_string(details).map_err(|e| corrupt("factions.details", e.to_string()))
}

/// Les factions d'une campagne, par nom, avec membres et territoire.
pub(crate) async fn factions_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
) -> DbResult<Vec<Faction>> {
    let rows: Vec<FactionRow> = sqlx::query_as(
        "SELECT id, name, kind, emblem_id, details, leader_id, power, stability, revealed \
         FROM factions WHERE campaign_id = ? ORDER BY name, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let members: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT fm.faction_id, fm.character_id, fm.role FROM faction_members fm \
         JOIN factions f ON f.id = fm.faction_id \
         WHERE f.campaign_id = ? ORDER BY fm.faction_id, fm.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut members_of: HashMap<String, Vec<FactionMember>> = HashMap::new();
    for (faction, character, role) in members {
        members_of.entry(faction).or_default().push(FactionMember {
            character: parse_id("faction_members.character_id", &character)?,
            role,
        });
    }
    let lands: Vec<(String, String)> = sqlx::query_as(
        "SELECT ft.faction_id, ft.location_id FROM faction_territories ft \
         JOIN factions f ON f.id = ft.faction_id \
         JOIN locations l ON l.id = ft.location_id \
         WHERE f.campaign_id = ? ORDER BY l.name, l.id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut lands_of: HashMap<String, Vec<LocationId>> = HashMap::new();
    for (faction, location) in lands {
        lands_of
            .entry(faction)
            .or_default()
            .push(parse_id("faction_territories.location_id", &location)?);
    }
    rows.into_iter()
        .map(|row| {
            Ok(Faction {
                id: parse_id("factions.id", &row.id)?,
                kind: FactionKind::from_code(&row.kind)
                    .ok_or_else(|| corrupt("factions.kind", row.kind.clone()))?,
                emblem: parse_asset_id("factions.emblem_id", row.emblem_id.as_deref())?,
                details: serde_json::from_str(&row.details)
                    .map_err(|e| corrupt("factions.details", e.to_string()))?,
                leader: row
                    .leader_id
                    .as_deref()
                    .map(|id| parse_id("factions.leader_id", id))
                    .transpose()?,
                power: gauge("factions.power", row.power)?,
                stability: gauge("factions.stability", row.stability)?,
                revealed: row.revealed,
                members: members_of.remove(&row.id).unwrap_or_default(),
                territory: lands_of.remove(&row.id).unwrap_or_default(),
                name: row.name,
            })
        })
        .collect()
}

/// Les relations entre factions d'une campagne, avec qui en connaît la vérité.
pub(crate) async fn relations_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
) -> DbResult<Vec<FactionRelation>> {
    let rows: Vec<RelationRow> = sqlx::query_as(
        "SELECT r.faction_a, r.faction_b, r.standing, r.official, r.value, r.secrecy, r.note \
         FROM faction_relations r JOIN factions f ON f.id = r.faction_a \
         WHERE f.campaign_id = ? ORDER BY r.faction_a, r.faction_b",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let witnesses: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT w.faction_a, w.faction_b, w.character_id \
         FROM faction_relation_witnesses w JOIN factions f ON f.id = w.faction_a \
         WHERE f.campaign_id = ? ORDER BY w.character_id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut known: HashMap<(String, String), Vec<CharacterId>> = HashMap::new();
    for (a, b, character) in witnesses {
        known.entry((a, b)).or_default().push(parse_id(
            "faction_relation_witnesses.character_id",
            &character,
        )?);
    }
    rows.into_iter()
        .map(|row| {
            let known_by = known
                .remove(&(row.faction_a.clone(), row.faction_b.clone()))
                .unwrap_or_default();
            Ok(FactionRelation {
                a: parse_id("faction_relations.faction_a", &row.faction_a)?,
                b: parse_id("faction_relations.faction_b", &row.faction_b)?,
                terms: RelationTerms {
                    standing: standing("faction_relations.standing", &row.standing)?,
                    official: row
                        .official
                        .as_deref()
                        .map(|code| standing("faction_relations.official", code))
                        .transpose()?,
                    value: row
                        .value
                        .map(|v| {
                            i32::try_from(v)
                                .map_err(|_| corrupt("faction_relations.value", v.to_string()))
                        })
                        .transpose()?,
                    secrecy: Secrecy::from_code(&row.secrecy)
                        .ok_or_else(|| corrupt("faction_relations.secrecy", row.secrecy.clone()))?,
                    known_by,
                    note: row.note,
                },
            })
        })
        .collect()
}

/// Les liens entre personnages d'une campagne.
pub(crate) async fn bonds_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
) -> DbResult<Vec<Bond>> {
    let rows: Vec<BondRow> = sqlx::query_as(
        "SELECT id, from_id, to_id, kind, intensity, secrecy, note FROM character_bonds \
         WHERE campaign_id = ? ORDER BY created_at, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Bond {
                id: parse_id("character_bonds.id", &row.id)?,
                draft: BondDraft {
                    from: parse_id("character_bonds.from_id", &row.from_id)?,
                    to: parse_id("character_bonds.to_id", &row.to_id)?,
                    kind: BondKind::from_code(&row.kind)
                        .ok_or_else(|| corrupt("character_bonds.kind", row.kind.clone()))?,
                    intensity: gauge("character_bonds.intensity", row.intensity)?,
                    secrecy: BondSecrecy::from_code(&row.secrecy)
                        .ok_or_else(|| corrupt("character_bonds.secrecy", row.secrecy.clone()))?,
                    note: row.note,
                },
            })
        })
        .collect()
}

/// Inscrit une faction ; saisie **déjà validée**, références vérifiées.
pub(crate) async fn insert_faction(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    draft: &FactionDraft,
) -> DbResult<FactionId> {
    let id = FactionId::new();
    let now = now();
    sqlx::query(
        "INSERT INTO factions \
         (id, campaign_id, name, kind, details, leader_id, power, stability, revealed, \
          created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(&draft.name)
    .bind(draft.kind.code())
    .bind(details_json(&draft.details)?)
    .bind(draft.leader.map(|l| l.to_string()))
    .bind(i64::from(draft.power))
    .bind(i64::from(draft.stability))
    .bind(draft.revealed)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    replace_members_and_lands(conn, id, draft).await?;
    Ok(id)
}

/// Remplace membres et territoire. Un lieu pris à une autre faction change de
/// maître.
async fn replace_members_and_lands(
    conn: &mut SqliteConnection,
    id: FactionId,
    draft: &FactionDraft,
) -> DbResult<()> {
    sqlx::query("DELETE FROM faction_members WHERE faction_id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    for (position, member) in draft.members.iter().enumerate() {
        sqlx::query(
            "INSERT INTO faction_members (faction_id, character_id, position, role) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(member.character.to_string())
        .bind(position as i64)
        .bind(&member.role)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("DELETE FROM faction_territories WHERE faction_id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    for location in &draft.territory {
        set_territory(conn, *location, Some(id)).await?;
    }
    Ok(())
}

/// Donne un lieu à une faction, ou le rend indépendant.
pub(crate) async fn set_territory(
    conn: &mut SqliteConnection,
    location: LocationId,
    faction: Option<FactionId>,
) -> DbResult<()> {
    match faction {
        Some(faction) => {
            sqlx::query(
                "INSERT INTO faction_territories (location_id, faction_id) VALUES (?, ?) \
                 ON CONFLICT (location_id) DO UPDATE SET faction_id = excluded.faction_id",
            )
            .bind(location.to_string())
            .bind(faction.to_string())
            .execute(&mut *conn)
            .await?;
        }
        None => {
            sqlx::query("DELETE FROM faction_territories WHERE location_id = ?")
                .bind(location.to_string())
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

/// Fixe (ou retire) une relation ; changement **déjà validé**, paire
/// rangée, personnages de la campagne.
pub(crate) async fn write_relation(
    conn: &mut SqliteConnection,
    change: &FactionRelationChange,
) -> DbResult<()> {
    let (a, b) = (change.a.to_string(), change.b.to_string());
    let Some(terms) = &change.terms else {
        sqlx::query("DELETE FROM faction_relations WHERE faction_a = ? AND faction_b = ?")
            .bind(&a)
            .bind(&b)
            .execute(&mut *conn)
            .await?;
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO faction_relations \
         (faction_a, faction_b, standing, official, value, secrecy, note, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (faction_a, faction_b) DO UPDATE SET \
           standing = excluded.standing, official = excluded.official, \
           value = excluded.value, secrecy = excluded.secrecy, note = excluded.note, \
           updated_at = excluded.updated_at",
    )
    .bind(&a)
    .bind(&b)
    .bind(terms.standing.code())
    .bind(terms.official.map(Standing::code))
    .bind(terms.value.map(i64::from))
    .bind(terms.secrecy.code())
    .bind(&terms.note)
    .bind(now())
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM faction_relation_witnesses WHERE faction_a = ? AND faction_b = ?")
        .bind(&a)
        .bind(&b)
        .execute(&mut *conn)
        .await?;
    for character in &terms.known_by {
        sqlx::query(
            "INSERT INTO faction_relation_witnesses (faction_a, faction_b, character_id) \
             VALUES (?, ?, ?)",
        )
        .bind(&a)
        .bind(&b)
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Inscrit un lien ; saisie **déjà validée**. `Conflict` si la paire a déjà
/// un lien de ce genre.
pub(crate) async fn insert_bond(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    draft: &BondDraft,
) -> DbResult<BondId> {
    let id = BondId::new();
    let now = now();
    let result = sqlx::query(
        "INSERT INTO character_bonds \
         (id, campaign_id, from_id, to_id, kind, intensity, secrecy, note, created_at, \
          updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (from_id, to_id, kind) DO NOTHING",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(draft.from.to_string())
    .bind(draft.to.to_string())
    .bind(draft.kind.code())
    .bind(i64::from(draft.intensity))
    .bind(draft.secrecy.code())
    .bind(&draft.note)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    if result.rows_affected() == 0 {
        return Err(DbError::Conflict);
    }
    Ok(id)
}

impl Database {
    pub async fn factions(&self, campaign: CampaignId) -> DbResult<Vec<Faction>> {
        let mut conn = self.pool.acquire().await?;
        factions_of(&mut conn, campaign).await
    }

    pub async fn faction(&self, campaign: CampaignId, id: FactionId) -> DbResult<Faction> {
        self.factions(campaign)
            .await?
            .into_iter()
            .find(|f| f.id == id)
            .ok_or(DbError::NotFound)
    }

    pub async fn faction_ids(&self, campaign: CampaignId) -> DbResult<HashSet<FactionId>> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM factions WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_all(&self.pool)
            .await?;
        ids.iter().map(|id| parse_id("factions.id", id)).collect()
    }

    /// Les personnages de la campagne qui peuvent appartenir à une faction ou
    /// avoir des liens : tous, sauf les modèles.
    pub async fn living_character_ids(
        &self,
        campaign: CampaignId,
    ) -> DbResult<HashSet<CharacterId>> {
        let ids: Vec<String> =
            sqlx::query_scalar("SELECT id FROM characters WHERE campaign_id = ? AND template = 0")
                .bind(campaign.to_string())
                .fetch_all(&self.pool)
                .await?;
        ids.iter().map(|id| parse_id("characters.id", id)).collect()
    }

    /// Crée une faction ; saisie **déjà validée**, références vérifiées.
    /// `Conflict` au-delà de [`FACTIONS_MAX`].
    pub async fn create_faction(
        &self,
        campaign: CampaignId,
        draft: &FactionDraft,
    ) -> DbResult<Faction> {
        let mut tx = self.pool.begin().await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM factions WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if count as usize >= FACTIONS_MAX {
            return Err(DbError::Conflict);
        }
        let id = insert_faction(&mut tx, campaign, draft).await?;
        tx.commit().await?;
        self.faction(campaign, id).await
    }

    /// Modifie une faction ; saisie **déjà validée**, références vérifiées.
    pub async fn update_faction(
        &self,
        campaign: CampaignId,
        id: FactionId,
        draft: &FactionDraft,
    ) -> DbResult<Faction> {
        let mut tx = self.pool.begin().await?;
        let result = sqlx::query(
            "UPDATE factions SET name = ?, kind = ?, details = ?, leader_id = ?, power = ?, \
                 stability = ?, revealed = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(&draft.name)
        .bind(draft.kind.code())
        .bind(details_json(&draft.details)?)
        .bind(draft.leader.map(|l| l.to_string()))
        .bind(i64::from(draft.power))
        .bind(i64::from(draft.stability))
        .bind(draft.revealed)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        replace_members_and_lands(&mut tx, id, draft).await?;
        tx.commit().await?;
        self.faction(campaign, id).await
    }

    /// Supprime une faction et son emblème ; rend son nom.
    pub async fn delete_faction(&self, campaign: CampaignId, id: FactionId) -> DbResult<String> {
        let mut tx = self.pool.begin().await?;
        let row: Option<(String, Option<String>)> =
            sqlx::query_as("SELECT name, emblem_id FROM factions WHERE id = ? AND campaign_id = ?")
                .bind(id.to_string())
                .bind(campaign.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        let (name, emblem) = row.ok_or(DbError::NotFound)?;
        sqlx::query("DELETE FROM factions WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(emblem) = parse_asset_id("factions.emblem_id", emblem.as_deref())? {
            delete_image(&mut tx, emblem).await?;
        }
        tx.commit().await?;
        Ok(name)
    }

    /// Pose ou retire l'emblème d'une faction.
    pub async fn set_faction_emblem(
        &self,
        campaign: CampaignId,
        id: FactionId,
        image: Option<&NewImage>,
    ) -> DbResult<Faction> {
        let mut tx = self.pool.begin().await?;
        let old: Option<Option<String>> =
            sqlx::query_scalar("SELECT emblem_id FROM factions WHERE id = ? AND campaign_id = ?")
                .bind(id.to_string())
                .bind(campaign.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        let old = old.ok_or(DbError::NotFound)?;
        let new: Option<AssetId> = match image {
            Some(image) => Some(insert_image(&mut tx, campaign, image).await?),
            None => None,
        };
        sqlx::query("UPDATE factions SET emblem_id = ?, updated_at = ? WHERE id = ?")
            .bind(new.map(|asset| asset.to_string()))
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(old) = parse_asset_id("factions.emblem_id", old.as_deref())? {
            delete_image(&mut tx, old).await?;
        }
        tx.commit().await?;
        self.faction(campaign, id).await
    }

    pub async fn faction_relations(&self, campaign: CampaignId) -> DbResult<Vec<FactionRelation>> {
        let mut conn = self.pool.acquire().await?;
        relations_of(&mut conn, campaign).await
    }

    /// Fixe ou retire une relation ; changement **déjà validé**, personnages
    /// vérifiés. `NotFound` si l'une des factions n'est pas de la campagne.
    pub async fn set_faction_relation(
        &self,
        campaign: CampaignId,
        change: &FactionRelationChange,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let found: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM factions WHERE campaign_id = ? AND id IN (?, ?)",
        )
        .bind(campaign.to_string())
        .bind(change.a.to_string())
        .bind(change.b.to_string())
        .fetch_one(&mut *tx)
        .await?;
        if found != 2 {
            return Err(DbError::NotFound);
        }
        write_relation(&mut tx, change).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn bonds(&self, campaign: CampaignId) -> DbResult<Vec<Bond>> {
        let mut conn = self.pool.acquire().await?;
        bonds_of(&mut conn, campaign).await
    }

    /// Crée un lien ; saisie **déjà validée**, personnages vérifiés.
    /// `Conflict` si la paire a déjà un lien de ce genre, ou au-delà de
    /// [`BONDS_MAX`].
    pub async fn create_bond(&self, campaign: CampaignId, draft: &BondDraft) -> DbResult<Bond> {
        let mut tx = self.pool.begin().await?;
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM character_bonds WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_one(&mut *tx)
                .await?;
        if count as usize >= BONDS_MAX {
            return Err(DbError::Conflict);
        }
        let id = insert_bond(&mut tx, campaign, draft).await?;
        tx.commit().await?;
        Ok(Bond {
            id,
            draft: draft.clone(),
        })
    }

    /// Modifie un lien. `Conflict` si la paire a déjà un autre lien de ce
    /// genre.
    pub async fn update_bond(
        &self,
        campaign: CampaignId,
        id: BondId,
        draft: &BondDraft,
    ) -> DbResult<Bond> {
        let clash: Option<String> = sqlx::query_scalar(
            "SELECT id FROM character_bonds WHERE from_id = ? AND to_id = ? AND kind = ? \
               AND id <> ?",
        )
        .bind(draft.from.to_string())
        .bind(draft.to.to_string())
        .bind(draft.kind.code())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        if clash.is_some() {
            return Err(DbError::Conflict);
        }
        let result = sqlx::query(
            "UPDATE character_bonds SET from_id = ?, to_id = ?, kind = ?, intensity = ?, \
                 secrecy = ?, note = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(draft.from.to_string())
        .bind(draft.to.to_string())
        .bind(draft.kind.code())
        .bind(i64::from(draft.intensity))
        .bind(draft.secrecy.code())
        .bind(&draft.note)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(Bond {
            id,
            draft: draft.clone(),
        })
    }

    pub async fn delete_bond(&self, campaign: CampaignId, id: BondId) -> DbResult<()> {
        let result = sqlx::query("DELETE FROM character_bonds WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }
}
