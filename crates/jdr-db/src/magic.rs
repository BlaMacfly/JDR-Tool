//! Magie : écoles et sorts de la campagne, écoles pratiquées et sorts connus
//! de chaque personnage.

use std::collections::HashMap;

use jdr_core::magic::{
    CharacterMagic, CharacterSchool, CharacterSpell, DEFAULT_SCHOOLS, MagicSchool, SCHOOLS_MAX,
    SPELLS_MAX, SchoolDraft, Spell,
};
use jdr_core::{CampaignId, CharacterId, SchoolId, SpellId};
use sqlx::AnyConnection;

use crate::assets::{NewImage, delete_image, insert_image, parse_asset_id};
use crate::convert::{load_rule, now, parse_id, store_rule};
use crate::sql;
use crate::stats::character_of_campaign;
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct SchoolRow {
    id: String,
    name: String,
    family: String,
    description: String,
    origin: String,
    rules: String,
    image_id: Option<String>,
    scale_id: Option<String>,
    stat_id: Option<String>,
    access: Option<String>,
    access_note: String,
}

impl TryFrom<SchoolRow> for MagicSchool {
    type Error = DbError;

    fn try_from(row: SchoolRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("magic_schools.id", &row.id)?,
            name: row.name,
            family: row.family,
            description: row.description,
            origin: row.origin,
            rules: row.rules,
            image: parse_asset_id("magic_schools.image_id", row.image_id.as_deref())?,
            scale: row
                .scale_id
                .as_deref()
                .map(|id| parse_id("magic_schools.scale_id", id))
                .transpose()?,
            stat: row
                .stat_id
                .as_deref()
                .map(|id| parse_id("magic_schools.stat_id", id))
                .transpose()?,
            access: load_rule("magic_schools.access", row.access.as_deref())?,
            access_note: row.access_note,
        })
    }
}

#[derive(sqlx::FromRow)]
struct SpellRow {
    id: String,
    school_id: String,
    name: String,
    icon: String,
    description: String,
    rank_id: Option<String>,
    cost: String,
    range_text: String,
    duration: String,
    casting_time: String,
    effect: String,
    roll: Option<String>,
    conditions: Option<String>,
    restrictions: String,
}

impl TryFrom<SpellRow> for Spell {
    type Error = DbError;

    fn try_from(row: SpellRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("spells.id", &row.id)?,
            school: parse_id("spells.school_id", &row.school_id)?,
            name: row.name,
            icon: row.icon,
            description: row.description,
            rank: row
                .rank_id
                .as_deref()
                .map(|id| parse_id("spells.rank_id", id))
                .transpose()?,
            cost: row.cost,
            range: row.range_text,
            duration: row.duration,
            casting_time: row.casting_time,
            effect: row.effect,
            roll: load_rule("spells.roll", row.roll.as_deref())?,
            conditions: load_rule("spells.conditions", row.conditions.as_deref())?,
            restrictions: row.restrictions,
        })
    }
}

macro_rules! school_columns {
    () => {
        "id, name, family, description, origin, rules, image_id, scale_id, stat_id, access, \
         access_note"
    };
}

macro_rules! spell_columns {
    () => {
        "s.id, s.school_id, s.name, s.icon, s.description, s.rank_id, s.cost, s.range_text, \
         s.duration, s.casting_time, s.effect, s.roll, s.conditions, s.restrictions"
    };
}

/// Les écoles de la campagne, par famille puis par nom.
pub(crate) async fn schools_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<MagicSchool>> {
    let rows: Vec<SchoolRow> = sql::query_as(concat!(
        "SELECT ",
        school_columns!(),
        " FROM magic_schools WHERE campaign_id = ? ORDER BY lower(family), lower(name), id"
    ))
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(MagicSchool::try_from).collect()
}

/// Les sorts de la campagne, par école, rang requis puis nom.
pub(crate) async fn spells_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<Spell>> {
    let rows: Vec<SpellRow> = sql::query_as(concat!(
        "SELECT ",
        spell_columns!(),
        " FROM spells s JOIN magic_schools m ON m.id = s.school_id \
          LEFT JOIN ranks r ON r.id = s.rank_id \
          WHERE s.campaign_id = ? \
          ORDER BY lower(m.family), lower(m.name), m.id, COALESCE(r.position, -1), \
                   lower(s.name), s.id"
    ))
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(Spell::try_from).collect()
}

/// La magie d'un personnage, lue sur `conn`.
pub(crate) async fn character_magic_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
) -> DbResult<CharacterMagic> {
    let schools: Vec<(String, Option<String>, Option<i32>)> = sql::query_as(
        "SELECT cs.school_id, cs.rank_id, cs.value FROM character_schools cs \
         JOIN magic_schools m ON m.id = cs.school_id \
         WHERE cs.character_id = ? AND m.campaign_id = ? \
         ORDER BY lower(m.family), lower(m.name), m.id",
    )
    .bind(character.to_string())
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let spells: Vec<(String, String)> = sql::query_as(
        "SELECT cs.spell_id, cs.note FROM character_spells cs \
         JOIN spells s ON s.id = cs.spell_id \
         WHERE cs.character_id = ? AND s.campaign_id = ? ORDER BY cs.position",
    )
    .bind(character.to_string())
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    Ok(CharacterMagic {
        schools: schools
            .into_iter()
            .map(|(school, rank, value)| {
                Ok(CharacterSchool {
                    school: parse_id("character_schools.school_id", &school)?,
                    rank: rank
                        .as_deref()
                        .map(|id| parse_id("character_schools.rank_id", id))
                        .transpose()?,
                    value,
                })
            })
            .collect::<DbResult<_>>()?,
        spells: spells
            .into_iter()
            .map(|(spell, note)| {
                Ok(CharacterSpell {
                    spell: parse_id("character_spells.spell_id", &spell)?,
                    note,
                })
            })
            .collect::<DbResult<_>>()?,
    })
}

/// L'échelle et la statistique désignées sont de la campagne (`Conflict`
/// sinon : elles ont pu être supprimées entre la vérification et
/// l'écriture).
async fn check_school_refs(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    draft: &SchoolDraft,
) -> DbResult<()> {
    if let Some(scale) = draft.scale {
        let found: Option<i64> =
            sql::query_scalar("SELECT 1 FROM rank_scales WHERE id = ? AND campaign_id = ?")
                .bind(scale.to_string())
                .bind(campaign.to_string())
                .fetch_optional(&mut *conn)
                .await?;
        found.ok_or(DbError::Conflict)?;
    }
    if let Some(stat) = draft.stat {
        let found: Option<i64> =
            sql::query_scalar("SELECT 1 FROM stat_definitions WHERE id = ? AND campaign_id = ?")
                .bind(stat.to_string())
                .bind(campaign.to_string())
                .fetch_optional(&mut *conn)
                .await?;
        found.ok_or(DbError::Conflict)?;
    }
    Ok(())
}

/// Ajoute une école **déjà validée** ; renvoie son identifiant.
pub(crate) async fn insert_school(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    draft: &SchoolDraft,
    image: Option<jdr_core::AssetId>,
) -> DbResult<SchoolId> {
    let id = SchoolId::new();
    let now = now();
    sql::query(
        "INSERT INTO magic_schools \
             (id, campaign_id, name, family, description, origin, rules, image_id, scale_id, \
              stat_id, access, access_note, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(&draft.name)
    .bind(&draft.family)
    .bind(&draft.description)
    .bind(&draft.origin)
    .bind(&draft.rules)
    .bind(image.map(|id| id.to_string()))
    .bind(draft.scale.map(|id| id.to_string()))
    .bind(draft.stat.map(|id| id.to_string()))
    .bind(store_rule(draft.access.as_ref()))
    .bind(&draft.access_note)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Ajoute un sort **déjà validé**, sous son identifiant.
pub(crate) async fn insert_spell(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    spell: &Spell,
) -> DbResult<()> {
    let now = now();
    sql::query(
        "INSERT INTO spells \
             (id, campaign_id, school_id, name, icon, description, rank_id, cost, range_text, \
              duration, casting_time, effect, roll, conditions, restrictions, created_at, \
              updated_at) \
         SELECT ?, ?, id, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ? FROM magic_schools \
         WHERE id = ? AND campaign_id = ?",
    )
    .bind(spell.id.to_string())
    .bind(campaign.to_string())
    .bind(&spell.name)
    .bind(&spell.icon)
    .bind(&spell.description)
    .bind(spell.rank.map(|id| id.to_string()))
    .bind(&spell.cost)
    .bind(&spell.range)
    .bind(&spell.duration)
    .bind(&spell.casting_time)
    .bind(&spell.effect)
    .bind(store_rule(spell.roll.as_ref()))
    .bind(store_rule(spell.conditions.as_ref()))
    .bind(&spell.restrictions)
    .bind(&now)
    .bind(&now)
    .bind(spell.school.to_string())
    .bind(campaign.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Écrit la magie d'un personnage (déjà validée), à la place de l'ancienne.
pub(crate) async fn write_character_magic(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
    magic: &CharacterMagic,
) -> DbResult<()> {
    let now = now();
    sql::query("DELETE FROM character_schools WHERE character_id = ?")
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    sql::query("DELETE FROM character_spells WHERE character_id = ?")
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    for entry in &magic.schools {
        sql::query(
            "INSERT INTO character_schools (character_id, school_id, rank_id, value, updated_at) \
             SELECT ?, id, ?, ?, ? FROM magic_schools WHERE id = ? AND campaign_id = ?",
        )
        .bind(character.to_string())
        .bind(entry.rank.map(|id| id.to_string()))
        .bind(entry.value)
        .bind(&now)
        .bind(entry.school.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    for (position, entry) in magic.spells.iter().enumerate() {
        sql::query(
            "INSERT INTO character_spells (character_id, spell_id, position, note, updated_at) \
             SELECT ?, id, ?, ?, ? FROM spells WHERE id = ? AND campaign_id = ?",
        )
        .bind(character.to_string())
        .bind(position as i64)
        .bind(&entry.note)
        .bind(&now)
        .bind(entry.spell.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Les écoles proposées par le cahier des charges, chacune liée à la
/// statistique de même nom si la campagne en a une. Rien n'est ajouté si la
/// campagne a déjà des écoles. Renvoie le nombre d'écoles ajoutées.
pub(crate) async fn seed_default_schools(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<usize> {
    let count: i64 = sql::query_scalar("SELECT COUNT(*) FROM magic_schools WHERE campaign_id = ?")
        .bind(campaign.to_string())
        .fetch_one(&mut *conn)
        .await?;
    if count > 0 {
        return Ok(0);
    }
    let stats: Vec<(String, String)> =
        sql::query_as("SELECT id, name FROM stat_definitions WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_all(&mut *conn)
            .await?;
    let stat_of = |name: &str| {
        stats
            .iter()
            .find(|(_, n)| n.to_lowercase() == name.to_lowercase())
            .map(|(id, _)| parse_id::<jdr_core::StatId>("stat_definitions.id", id))
            .transpose()
    };
    // L'échelle de maîtrise : la première de la campagne (« Rangs »).
    let scale: Option<String> = sql::query_scalar(
        "SELECT id FROM rank_scales WHERE campaign_id = ? ORDER BY position LIMIT 1",
    )
    .bind(campaign.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    let scale = scale
        .as_deref()
        .map(|id| parse_id("rank_scales.id", id))
        .transpose()?;
    for school in DEFAULT_SCHOOLS.iter() {
        let draft = SchoolDraft {
            name: school.name.into(),
            family: school.family.into(),
            description: school.description.into(),
            scale,
            stat: stat_of(school.stat)?,
            ..SchoolDraft::default()
        };
        insert_school(conn, campaign, &draft, None).await?;
    }
    Ok(DEFAULT_SCHOOLS.len())
}

/// Reporte la magie d'un personnage transféré vers les écoles et sorts de
/// même nom de la campagne d'arrivée (maîtrise vers le rang de même nom) ;
/// le reste est abandonné.
pub(crate) async fn carry_magic_over(
    conn: &mut AnyConnection,
    character: CharacterId,
    from: CampaignId,
    to: CampaignId,
) -> DbResult<()> {
    sql::query(
        "INSERT INTO character_schools (character_id, school_id, rank_id, value, updated_at) \
         SELECT cs.character_id, target.id, \
                (SELECT r.id FROM ranks r JOIN ranks old ON old.id = cs.rank_id \
                 WHERE r.scale_id = target.scale_id AND lower(r.name) = lower(old.name) \
                 LIMIT 1), \
                cs.value, ?1 \
         FROM character_schools cs \
         JOIN magic_schools source ON source.id = cs.school_id AND source.campaign_id = ?2 \
         JOIN magic_schools target ON target.campaign_id = ?3 \
                                  AND lower(target.name) = lower(source.name) \
         WHERE cs.character_id = ?4",
    )
    .bind(now())
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(character.to_string())
    .execute(&mut *conn)
    .await?;
    sql::query(
        // Deux sorts d'origine peuvent mener au même sort d'arrivée : le premier
        // de la liste du personnage l'emporte.
        "INSERT INTO character_spells (character_id, spell_id, position, note, updated_at) \
         SELECT character_id, spell_id, position, note, ?1 FROM ( \
           SELECT cs.character_id AS character_id, target.id AS spell_id, \
                  cs.position AS position, cs.note AS note, \
                  ROW_NUMBER() OVER (PARTITION BY target.id \
                                     ORDER BY cs.position, cs.spell_id) AS rank_in_target \
           FROM character_spells cs \
           JOIN spells source ON source.id = cs.spell_id AND source.campaign_id = ?2 \
           JOIN magic_schools source_school ON source_school.id = source.school_id \
           JOIN magic_schools target_school ON target_school.campaign_id = ?3 \
                                       AND lower(target_school.name) = lower(source_school.name) \
           JOIN spells target ON target.school_id = target_school.id \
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
    for query in [
        "DELETE FROM character_schools WHERE character_id = ?          AND school_id IN (SELECT id FROM magic_schools WHERE campaign_id = ?)",
        "DELETE FROM character_spells WHERE character_id = ?          AND spell_id IN (SELECT id FROM spells WHERE campaign_id = ?)",
    ] {
        sql::query(query)
            .bind(character.to_string())
            .bind(from.to_string())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

impl Database {
    /// Les écoles de magie de la campagne, par famille puis par nom.
    pub async fn schools(&self, campaign: CampaignId) -> DbResult<Vec<MagicSchool>> {
        let mut conn = self.pool.acquire().await?;
        schools_of(&mut conn, campaign).await
    }

    /// Les sorts de la campagne, par école, rang puis nom.
    pub async fn spells(&self, campaign: CampaignId) -> DbResult<Vec<Spell>> {
        let mut conn = self.pool.acquire().await?;
        spells_of(&mut conn, campaign).await
    }

    /// Nombre de personnages qui pratiquent chaque école, et qui connaissent
    /// chaque sort.
    pub async fn magic_usage(
        &self,
        campaign: CampaignId,
    ) -> DbResult<(HashMap<SchoolId, u32>, HashMap<SpellId, u32>)> {
        let schools: Vec<(String, i64)> = sql::query_as(
            "SELECT cs.school_id, COUNT(*) FROM character_schools cs \
             JOIN magic_schools m ON m.id = cs.school_id \
             WHERE m.campaign_id = ? GROUP BY cs.school_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        let spells: Vec<(String, i64)> = sql::query_as(
            "SELECT cs.spell_id, COUNT(*) FROM character_spells cs \
             JOIN spells s ON s.id = cs.spell_id \
             WHERE s.campaign_id = ? GROUP BY cs.spell_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        let count = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
        Ok((
            schools
                .into_iter()
                .map(|(id, n)| Ok((parse_id("character_schools.school_id", &id)?, count(n))))
                .collect::<DbResult<_>>()?,
            spells
                .into_iter()
                .map(|(id, n)| Ok((parse_id("character_spells.spell_id", &id)?, count(n))))
                .collect::<DbResult<_>>()?,
        ))
    }

    async fn school(&self, campaign: CampaignId, id: SchoolId) -> DbResult<MagicSchool> {
        let row: SchoolRow = sql::query_as(concat!(
            "SELECT ",
            school_columns!(),
            " FROM magic_schools WHERE id = ? AND campaign_id = ?"
        ))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)?;
        row.try_into()
    }

    /// Ajoute une école **déjà validée**. `Conflict` si la campagne en a
    /// déjà [`SCHOOLS_MAX`], ou si l'échelle ou la statistique n'est pas (ou
    /// plus) de la campagne.
    pub async fn create_school(
        &self,
        campaign: CampaignId,
        draft: &SchoolDraft,
    ) -> DbResult<MagicSchool> {
        let mut tx = self.pool.begin().await?;
        let count: i64 =
            sql::query_scalar("SELECT COUNT(*) FROM magic_schools WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_one(&mut *tx)
                .await?;
        if count >= SCHOOLS_MAX as i64 {
            return Err(DbError::Conflict);
        }
        check_school_refs(&mut tx, campaign, draft).await?;
        let id = insert_school(&mut tx, campaign, draft, None).await?;
        tx.commit().await?;
        self.school(campaign, id).await
    }

    /// Modifie une école **déjà validée**. Si elle change d'échelle, les
    /// maîtrises des personnages et les rangs requis de ses sorts sont
    /// effacés (ils ne veulent plus rien dire). `NotFound` si elle n'est pas
    /// de la campagne, `Conflict` si l'échelle ou la statistique n'en est pas
    /// (ou plus).
    pub async fn update_school(
        &self,
        campaign: CampaignId,
        id: SchoolId,
        draft: &SchoolDraft,
    ) -> DbResult<MagicSchool> {
        let mut tx = self.pool.begin().await?;
        let previous: Option<Option<String>> = sql::query_scalar(
            "SELECT scale_id FROM magic_schools WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let previous = previous.ok_or(DbError::NotFound)?;
        check_school_refs(&mut tx, campaign, draft).await?;
        sql::query(
            "UPDATE magic_schools SET name = ?, family = ?, description = ?, origin = ?, \
                 rules = ?, scale_id = ?, stat_id = ?, access = ?, access_note = ?, \
                 updated_at = ? \
             WHERE id = ?",
        )
        .bind(&draft.name)
        .bind(&draft.family)
        .bind(&draft.description)
        .bind(&draft.origin)
        .bind(&draft.rules)
        .bind(draft.scale.map(|id| id.to_string()))
        .bind(draft.stat.map(|id| id.to_string()))
        .bind(store_rule(draft.access.as_ref()))
        .bind(&draft.access_note)
        .bind(now())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        if previous != draft.scale.map(|scale| scale.to_string()) {
            sql::query("UPDATE character_schools SET rank_id = NULL WHERE school_id = ?")
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
            sql::query("UPDATE spells SET rank_id = NULL WHERE school_id = ?")
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.school(campaign, id).await
    }

    /// Supprime une école, ses sorts, et les retire des personnages.
    /// Renvoie ce qu'elle était ; `NotFound` si elle n'est pas de la
    /// campagne.
    pub async fn delete_school(&self, campaign: CampaignId, id: SchoolId) -> DbResult<MagicSchool> {
        let school = self.school(campaign, id).await?;
        let mut tx = self.pool.begin().await?;
        sql::query("DELETE FROM magic_schools WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(image) = school.image {
            delete_image(&mut tx, image).await?;
        }
        tx.commit().await?;
        Ok(school)
    }

    /// Remplace (ou retire, avec `None`) l'illustration d'une école.
    pub async fn set_school_image(
        &self,
        campaign: CampaignId,
        id: SchoolId,
        image: Option<&NewImage>,
    ) -> DbResult<MagicSchool> {
        let mut tx = self.pool.begin().await?;
        let previous: Option<Option<String>> = sql::query_scalar(
            "SELECT image_id FROM magic_schools WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(previous) = previous else {
            return Err(DbError::NotFound);
        };
        let stored = match image {
            Some(image) => Some(insert_image(&mut tx, campaign, image).await?),
            None => None,
        };
        sql::query("UPDATE magic_schools SET image_id = ?, updated_at = ? WHERE id = ?")
            .bind(stored.map(|id| id.to_string()))
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(previous) = parse_asset_id("magic_schools.image_id", previous.as_deref())? {
            delete_image(&mut tx, previous).await?;
        }
        tx.commit().await?;
        self.school(campaign, id).await
    }

    /// Ajoute les écoles de départ à une campagne qui n'en a aucune ;
    /// renvoie le nombre d'écoles ajoutées (0 si elle en avait).
    pub async fn seed_schools(&self, campaign: CampaignId) -> DbResult<usize> {
        let mut tx = self.pool.begin().await?;
        let added = seed_default_schools(&mut tx, campaign).await?;
        tx.commit().await?;
        Ok(added)
    }

    async fn spell(&self, campaign: CampaignId, id: SpellId) -> DbResult<Spell> {
        let row: SpellRow = sql::query_as(concat!(
            "SELECT ",
            spell_columns!(),
            " FROM spells s WHERE s.id = ? AND s.campaign_id = ?"
        ))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)?;
        row.try_into()
    }

    /// Ajoute un sort **déjà validé** (son identifiant est le sien).
    /// `Conflict` si la campagne en a déjà [`SPELLS_MAX`] ou si son école a
    /// été supprimée entre-temps.
    pub async fn create_spell(&self, campaign: CampaignId, spell: &Spell) -> DbResult<Spell> {
        let mut tx = self.pool.begin().await?;
        let count: i64 = sql::query_scalar("SELECT COUNT(*) FROM spells WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if count >= SPELLS_MAX as i64 {
            return Err(DbError::Conflict);
        }
        insert_spell(&mut tx, campaign, spell).await?;
        let written: Option<i64> = sql::query_scalar("SELECT 1 FROM spells WHERE id = ?")
            .bind(spell.id.to_string())
            .fetch_optional(&mut *tx)
            .await?;
        written.ok_or(DbError::Conflict)?;
        tx.commit().await?;
        self.spell(campaign, spell.id).await
    }

    /// Remplace un sort par sa version **déjà validée**. `NotFound` s'il
    /// n'est pas de la campagne, `Conflict` si sa nouvelle école a été
    /// supprimée entre-temps.
    pub async fn update_spell(&self, campaign: CampaignId, spell: &Spell) -> DbResult<Spell> {
        let mut tx = self.pool.begin().await?;
        let exists: Option<i64> =
            sql::query_scalar("SELECT 1 FROM spells WHERE id = ? AND campaign_id = ?")
                .bind(spell.id.to_string())
                .bind(campaign.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        exists.ok_or(DbError::NotFound)?;
        let done = sql::query(
            "UPDATE spells SET school_id = (SELECT id FROM magic_schools \
                                            WHERE id = ? AND campaign_id = ?), \
                 name = ?, icon = ?, description = ?, rank_id = ?, cost = ?, range_text = ?, \
                 duration = ?, casting_time = ?, effect = ?, roll = ?, conditions = ?, \
                 restrictions = ?, updated_at = ? \
             WHERE id = ? AND EXISTS (SELECT 1 FROM magic_schools \
                                      WHERE id = ? AND campaign_id = ?)",
        )
        .bind(spell.school.to_string())
        .bind(campaign.to_string())
        .bind(&spell.name)
        .bind(&spell.icon)
        .bind(&spell.description)
        .bind(spell.rank.map(|id| id.to_string()))
        .bind(&spell.cost)
        .bind(&spell.range)
        .bind(&spell.duration)
        .bind(&spell.casting_time)
        .bind(&spell.effect)
        .bind(store_rule(spell.roll.as_ref()))
        .bind(store_rule(spell.conditions.as_ref()))
        .bind(&spell.restrictions)
        .bind(now())
        .bind(spell.id.to_string())
        .bind(spell.school.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::Conflict);
        }
        tx.commit().await?;
        self.spell(campaign, spell.id).await
    }

    /// Supprime un sort, et l'efface des personnages qui le connaissaient.
    pub async fn delete_spell(&self, campaign: CampaignId, id: SpellId) -> DbResult<Spell> {
        let spell = self.spell(campaign, id).await?;
        sql::query("DELETE FROM spells WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&self.pool)
            .await?;
        Ok(spell)
    }

    /// La magie d'un personnage. `NotFound` s'il n'est pas de la campagne.
    pub async fn character_magic(
        &self,
        campaign: CampaignId,
        character: CharacterId,
    ) -> DbResult<CharacterMagic> {
        let mut conn = self.pool.acquire().await?;
        character_of_campaign(&mut conn, campaign, character).await?;
        character_magic_of(&mut conn, campaign, character).await
    }

    /// Remplace la magie d'un personnage par une saisie **déjà validée**.
    /// Une école ou un sort supprimé entre-temps est ignoré.
    pub async fn set_character_magic(
        &self,
        campaign: CampaignId,
        character: CharacterId,
        magic: &CharacterMagic,
    ) -> DbResult<CharacterMagic> {
        let mut tx = self.pool.begin().await?;
        character_of_campaign(&mut tx, campaign, character).await?;
        write_character_magic(&mut tx, campaign, character, magic).await?;
        sql::query("UPDATE characters SET updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.character_magic(campaign, character).await
    }
}
