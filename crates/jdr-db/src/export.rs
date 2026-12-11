//! Export et import d'une campagne (format décrit dans `jdr_core::export`).

use std::collections::HashMap;
use std::fmt::Display;
use std::hash::Hash;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use jdr_core::export::{
    EXPORT_FORMAT, EXPORT_VERSION, ExportedAbility, ExportedCampaign, ExportedChange,
    ExportedCharacter, ExportedCharacterAbility, ExportedCharacterSchool, ExportedCharacterSpell,
    ExportedCharacterStat, ExportedCharacterState, ExportedElement, ExportedImage,
    ExportedInventoryEntry, ExportedItem, ExportedJournalEntry, ExportedLayer, ExportedLocation,
    ExportedLocationType, ExportedMap, ExportedModifier, ExportedNeighbor, ExportedRank,
    ExportedRules, ExportedScale, ExportedSchool, ExportedSession, ExportedSlot, ExportedSpell,
    ExportedStat, ExportedState, ExportedTile, ExportedWorld,
};
use jdr_core::magic::{
    CharacterMagic, CharacterSchool, CharacterSpell, MagicSchool, SchoolDraft, Spell,
};
use jdr_core::rules::{PlacedCondition, RuleCatalog};
use jdr_core::states::{CharacterState, StateDefinition};
use jdr_core::{
    AbilityId, BackgroundState, Campaign, CampaignExport, CampaignId, ChangeAction, CharacterId,
    ElementDraft, EquipmentSlotId, GameSessionId, GameSessionStatus, InventoryEntryId, ItemDraft,
    ItemId, JournalEntryId, LayerDraft, LayersDraft, LocationDraft, LocationId, MapDraft,
    MapElementId, MapId, RankDraft, RankId, RankScaleDraft, RankScaleId, StatId, StatModifier,
    StatSheet, User,
};
use jdr_core::{SchoolId, SpellId, StateId};
use sqlx::AnyConnection;

use crate::abilities::{abilities_of, character_abilities_of};
use crate::assets::{NewImage, insert_image, parse_format};
use crate::campaigns::{
    CampaignRow, campaign_columns, fields_json, is_unique_violation_on, random_access_code,
};
use crate::characters::sheet_json;
use crate::convert::{
    corrupt, format_timestamp, now, parse_optional_timestamp, parse_timestamp, store_rule,
};
use crate::dice::dice_rules_of;
use crate::export_society::{exported_role, import_roles, import_society, society_of};
use crate::history::{NewChange, insert_change, known_actions};
use crate::inventory::{
    insert_item, insert_slot, inventory_of, items_of, seed_default_slots, slots_of,
};
use crate::journal::{JournalReader, journal_of};
use crate::magic::{
    character_magic_of, insert_school, insert_spell, schools_of, seed_default_schools, spells_of,
    write_character_magic,
};
use crate::maps::{
    elements_of, fog_of, insert_element, insert_map, insert_tile, layers_of, maps_of, tiles_of,
};
use crate::sql::{self, Flag};
use crate::states::{
    character_states_of, insert_state, seed_default_states, states_of, write_character_states,
};
use crate::stats::{character_stats_of, insert_scale, seed_default_sheet, stat_sheet_of};
use crate::world::{
    insert_location, insert_location_type, insert_neighbor, location_types_of, locations_of,
    seed_default_location_types,
};
use crate::{Database, DbError, DbResult};

/// Tentatives de tirage d'un code d'accès libre.
const ACCESS_CODE_ATTEMPTS: usize = 8;

#[derive(sqlx::FromRow)]
struct CharacterExportRow {
    id: String,
    name: String,
    concept: String,
    description: String,
    gm_notes: String,
    portrait_id: Option<String>,
    owner_name: Option<String>,
    sheet: String,
    created_at: String,
    kind: String,
    #[sqlx(try_from = "Flag")]
    template: bool,
    #[sqlx(try_from = "Flag")]
    revealed: bool,
    location_id: Option<String>,
    npc: String,
}

#[derive(sqlx::FromRow)]
struct SessionExportRow {
    number: i64,
    title: String,
    status: String,
    scheduled_for: Option<String>,
    opened_at: Option<String>,
    closed_at: Option<String>,
    created_at: String,
}

#[derive(sqlx::FromRow)]
struct ChangeExportRow {
    actor_name: Option<String>,
    action: String,
    subject: String,
    detail: String,
    created_at: String,
}

#[derive(sqlx::FromRow)]
struct ImageExportRow {
    id: String,
    sha256: String,
    format: String,
    data: Vec<u8>,
}

/// Images d'une campagne, indexées par identifiant : (empreinte, format, contenu).
pub(crate) struct CampaignImages {
    by_id: HashMap<String, (String, String, Vec<u8>)>,
    exported: Vec<ExportedImage>,
}

impl CampaignImages {
    /// Empreinte de l'image `id`, ajoutée à la liste exportée si besoin.
    pub(crate) fn reference(&mut self, id: Option<&str>) -> DbResult<Option<String>> {
        let Some(id) = id else { return Ok(None) };
        let (sha256, format, data) = self
            .by_id
            .get(id)
            .ok_or_else(|| corrupt("assets.id", id.to_owned()))?;
        if !self.exported.iter().any(|image| &image.sha256 == sha256) {
            self.exported.push(ExportedImage {
                sha256: sha256.clone(),
                format: parse_format(format).ok_or_else(|| corrupt("assets.format", format))?,
                data: BASE64.encode(data),
            });
        }
        Ok(Some(sha256.clone()))
    }
}

/// Place de chaque élément dans sa liste exportée.
fn places<K: Hash + Eq>(keys: impl IntoIterator<Item = K>) -> HashMap<K, usize> {
    keys.into_iter()
        .enumerate()
        .map(|(place, key)| (key, place))
        .collect()
}

/// Place d'un élément désigné par la base : il doit exister.
fn place_of<K: Hash + Eq + Display>(
    places: &HashMap<K, usize>,
    key: &K,
    context: &'static str,
) -> DbResult<usize> {
    places
        .get(key)
        .copied()
        .ok_or_else(|| corrupt(context, key.to_string()))
}

/// Place d'un rang dans son échelle.
fn rank_place(
    sheet: &StatSheet,
    scale: Option<RankScaleId>,
    rank: Option<RankId>,
) -> Option<usize> {
    let scale = sheet.scale(scale?)?;
    scale.rank(rank?).map(|(place, _)| place)
}

/// Identifiants donnés à l'import aux règles du fichier, par place.
#[derive(Default)]
struct ImportedRules {
    /// Chaque échelle et ses rangs, du plus bas au plus haut.
    scales: Vec<(RankScaleId, Vec<RankId>)>,
    stats: Vec<StatId>,
    abilities: Vec<AbilityId>,
    slots: Vec<EquipmentSlotId>,
    items: Vec<ItemId>,
    schools: Vec<SchoolId>,
    spells: Vec<SpellId>,
    states: Vec<StateId>,
}

/// Élément désigné par le fichier, déjà validé ([`CampaignExport::validated`]).
pub(crate) fn imported<T: Copy>(list: &[T], place: usize, context: &'static str) -> DbResult<T> {
    list.get(place)
        .copied()
        .ok_or_else(|| corrupt(context, place.to_string()))
}

/// Les éléments `all` lus en base, remis dans l'ordre du fichier (`ids`).
fn in_file_order<K: PartialEq, T>(
    ids: &[K],
    all: Vec<(K, T)>,
    context: &'static str,
) -> DbResult<Vec<T>> {
    let mut all: Vec<_> = all.into_iter().map(Some).collect();
    ids.iter()
        .map(|id| {
            all.iter_mut()
                .find(|entry| entry.as_ref().is_some_and(|(found, _)| found == id))
                .and_then(Option::take)
                .map(|(_, value)| value)
                .ok_or_else(|| corrupt(context, "élément importé introuvable"))
        })
        .collect()
}

/// Écrit les règles d'un export dans la campagne `campaign`.
async fn import_rules(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    rules: &ExportedRules,
    images: &HashMap<String, NewImage>,
) -> DbResult<ImportedRules> {
    let dice = serde_json::to_string(&rules.dice)
        .map_err(|e| corrupt("campaigns.dice_rules", e.to_string()))?;
    sql::query("UPDATE campaigns SET internal_values = ?, dice_rules = ? WHERE id = ?")
        .bind(rules.internal_values)
        .bind(dice)
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;

    let mut done = ImportedRules::default();
    for scale in &rules.scales {
        let draft = RankScaleDraft {
            name: scale.name.clone(),
            ranks: scale
                .ranks
                .iter()
                .map(|rank| RankDraft {
                    id: None,
                    name: rank.name.clone(),
                    description: rank.description.clone(),
                    color: rank.color.clone(),
                    icon: rank.icon.clone(),
                    progression: rank.progression.clone(),
                    // Écrite à la fin de l'import, une fois tout le catalogue
                    // en place.
                    condition: None,
                    value: rank.value,
                })
                .collect(),
        };
        done.scales
            .push(insert_scale(conn, campaign, &draft).await?);
    }
    let scale_id = |place: usize| -> DbResult<RankScaleId> {
        done.scales
            .get(place)
            .map(|(id, _)| *id)
            .ok_or_else(|| corrupt("export.rules.scales", place.to_string()))
    };

    for (position, stat) in rules.stats.iter().enumerate() {
        let id = StatId::new();
        sql::query(
            "INSERT INTO stat_definitions \
             (id, campaign_id, scale_id, position, name, description) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(scale_id(stat.scale)?.to_string())
        .bind(position as i64)
        .bind(&stat.name)
        .bind(&stat.description)
        .execute(&mut *conn)
        .await?;
        done.stats.push(id);
    }

    let now = now();
    for ability in &rules.abilities {
        let id = AbilityId::new();
        let scale = ability.scale.map(scale_id).transpose()?;
        sql::query(
            "INSERT INTO ability_definitions \
                 (id, campaign_id, kind, name, description, scale_id, open_to_players, \
                  created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(ability.kind.code())
        .bind(&ability.name)
        .bind(&ability.description)
        .bind(scale.map(|scale| scale.to_string()))
        .bind(ability.open_to_players)
        .bind(&now)
        .bind(&now)
        .execute(&mut *conn)
        .await?;
        done.abilities.push(id);
    }

    for (position, slot) in rules.slots.iter().enumerate() {
        done.slots
            .push(insert_slot(conn, campaign, position, &slot.name, slot.capacity).await?);
    }

    for item in &rules.items {
        let id = ItemId::new();
        let draft = ItemDraft {
            category: item.category,
            name: item.name.clone(),
            description: item.description.clone(),
            rarity: item.rarity,
            weight: item.weight,
            value: item.value,
            properties: item.properties.clone(),
            effects: item.effects.clone(),
            conditions: item.conditions.clone(),
            slots: item
                .slots
                .iter()
                .map(|&place| imported(&done.slots, place, "export.rules.slots"))
                .collect::<DbResult<_>>()?,
            modifiers: item
                .modifiers
                .iter()
                .map(|modifier| {
                    Ok(StatModifier {
                        stat: imported(&done.stats, modifier.stat, "export.rules.stats")?,
                        ranks: modifier.ranks,
                        value: modifier.value,
                    })
                })
                .collect::<DbResult<_>>()?,
            grants: item
                .grants
                .iter()
                .map(|&place| imported(&done.abilities, place, "export.rules.abilities"))
                .collect::<DbResult<_>>()?,
        };
        insert_item(conn, campaign, id, &draft).await?;
        if let Some(key) = &item.image {
            let asset = insert_image(conn, campaign, image_for(images, key)?).await?;
            sql::query("UPDATE item_definitions SET image_id = ? WHERE id = ?")
                .bind(asset.to_string())
                .bind(id.to_string())
                .execute(&mut *conn)
                .await?;
        }
        done.items.push(id);
    }

    // États.
    let mut states = Vec::new();
    for state in rules.states.iter().flatten() {
        let definition = StateDefinition {
            id: StateId::new(),
            kind: state.kind,
            name: state.name.clone(),
            icon: state.icon.clone(),
            color: state.color.clone(),
            description: state.description.clone(),
            duration: state.duration.clone(),
            modifiers: state
                .modifiers
                .iter()
                .map(|modifier| {
                    Ok(StatModifier {
                        stat: imported(&done.stats, modifier.stat, "export.rules.stats")?,
                        ranks: modifier.ranks,
                        value: modifier.value,
                    })
                })
                .collect::<DbResult<_>>()?,
        };
        insert_state(conn, campaign, &definition).await?;
        done.states.push(definition.id);
        states.push(definition);
    }

    // Écoles, leurs conditions d'accès ensuite (elles peuvent désigner une
    // école plus loin dans la liste).
    let mut schools = Vec::new();
    for school in rules.schools.iter().flatten() {
        let draft = SchoolDraft {
            name: school.name.clone(),
            family: school.family.clone(),
            description: school.description.clone(),
            origin: school.origin.clone(),
            rules: school.rules.clone(),
            scale: school.scale.map(scale_id).transpose()?,
            stat: school
                .stat
                .map(|place| imported(&done.stats, place, "export.rules.stats"))
                .transpose()?,
            access: None,
            access_note: school.access_note.clone(),
        };
        let image = match &school.image {
            Some(key) => Some(insert_image(conn, campaign, image_for(images, key)?).await?),
            None => None,
        };
        let id = insert_school(conn, campaign, &draft, image).await?;
        done.schools.push(id);
        schools.push(MagicSchool {
            id,
            name: draft.name,
            family: draft.family,
            description: draft.description,
            origin: draft.origin,
            rules: draft.rules,
            image,
            scale: draft.scale,
            stat: draft.stat,
            access: None,
            access_note: draft.access_note,
        });
    }

    // Le catalogue, dans l'ordre du fichier, pour traduire les conditions.
    let sheet = stat_sheet_of(conn, campaign).await?;
    let abilities = in_file_order(
        &done.abilities,
        abilities_of(conn, campaign)
            .await?
            .into_iter()
            .map(|a| (a.id, a))
            .collect(),
        "ability_definitions.id",
    )?;
    let items = in_file_order(
        &done.items,
        items_of(conn, campaign)
            .await?
            .into_iter()
            .map(|i| (i.id, i))
            .collect(),
        "item_definitions.id",
    )?;
    let catalog = RuleCatalog {
        sheet: &sheet,
        abilities: &abilities,
        schools: &schools,
        items: &items,
        states: &states,
    };
    let condition = |placed: &PlacedCondition, context: &'static str| {
        catalog
            .unplace_condition(placed)
            .map_err(|message| corrupt(context, message))
    };

    for (school, id) in rules.schools.iter().flatten().zip(&done.schools) {
        if let Some(access) = &school.access {
            let access = condition(access, "export.rules.schools.access")?;
            sql::query("UPDATE magic_schools SET access = ? WHERE id = ?")
                .bind(store_rule(Some(&access)))
                .bind(id.to_string())
                .execute(&mut *conn)
                .await?;
        }
    }

    // Sorts.
    for spell in &rules.spells {
        let school = imported(&done.schools, spell.school, "export.rules.schools")?;
        let scale = schools[spell.school].scale;
        let rank = spell
            .rank
            .map(|place| {
                scale
                    .and_then(|scale| sheet.scale(scale))
                    .and_then(|scale| scale.ranks.get(place))
                    .map(|rank| rank.id)
                    .ok_or_else(|| corrupt("export.rules.spells.rank", place.to_string()))
            })
            .transpose()?;
        let value = Spell {
            id: SpellId::new(),
            school,
            name: spell.name.clone(),
            icon: spell.icon.clone(),
            description: spell.description.clone(),
            rank,
            cost: spell.cost.clone(),
            range: spell.range.clone(),
            duration: spell.duration.clone(),
            casting_time: spell.casting_time.clone(),
            effect: spell.effect.clone(),
            roll: spell
                .roll
                .as_ref()
                .map(|formula| {
                    catalog
                        .unplace_formula(formula)
                        .map_err(|message| corrupt("export.rules.spells.roll", message))
                })
                .transpose()?,
            conditions: spell
                .conditions
                .as_ref()
                .map(|c| condition(c, "export.rules.spells.conditions"))
                .transpose()?,
            restrictions: spell.restrictions.clone(),
        };
        insert_spell(conn, campaign, &value).await?;
        done.spells.push(value.id);
    }

    // Conditions des rangs, qui peuvent tout désigner.
    for (scale, (_, ranks)) in rules.scales.iter().zip(&done.scales) {
        for (rank, id) in scale.ranks.iter().zip(ranks) {
            if let Some(placed) = &rank.condition {
                let rule = condition(placed, "export.rules.scales.ranks.condition")?;
                sql::query("UPDATE ranks SET condition = ? WHERE id = ?")
                    .bind(store_rule(Some(&rule)))
                    .bind(id.to_string())
                    .execute(&mut *conn)
                    .await?;
            }
        }
    }

    // Fichier antérieur à la magie : écoles et états de départ.
    if rules.schools.is_none() {
        seed_default_schools(conn, campaign).await?;
    }
    if rules.states.is_none() {
        seed_default_states(conn, campaign).await?;
    }
    Ok(done)
}

/// Écrit la fiche (statistiques, capacités, inventaire) d'un personnage
/// importé.
async fn import_sheet(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
    source: &ExportedCharacter,
    rules: Option<&ExportedRules>,
    done: &ImportedRules,
) -> DbResult<()> {
    let now = now();
    let rank_of = |scale: Option<usize>, place: Option<usize>| -> DbResult<Option<RankId>> {
        match (scale, place) {
            (Some(scale), Some(place)) => done
                .scales
                .get(scale)
                .and_then(|(_, ranks)| ranks.get(place))
                .copied()
                .map(Some)
                .ok_or_else(|| corrupt("export.characters.rank", place.to_string())),
            _ => Ok(None),
        }
    };

    for entry in &source.stats {
        let scale = rules
            .and_then(|rules| rules.stats.get(entry.stat))
            .map(|stat| stat.scale);
        sql::query(
            "INSERT INTO character_stats (character_id, stat_id, rank_id, value, updated_at) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(character.to_string())
        .bind(imported(&done.stats, entry.stat, "export.characters.stats")?.to_string())
        .bind(rank_of(scale, entry.rank)?.map(|rank| rank.to_string()))
        .bind(entry.value)
        .bind(&now)
        .execute(&mut *conn)
        .await?;
    }

    for entry in &source.abilities {
        let scale = rules
            .and_then(|rules| rules.abilities.get(entry.ability))
            .and_then(|ability| ability.scale);
        sql::query(
            "INSERT INTO character_abilities \
                 (character_id, ability_id, rank_id, value, note, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(character.to_string())
        .bind(
            imported(
                &done.abilities,
                entry.ability,
                "export.characters.abilities",
            )?
            .to_string(),
        )
        .bind(rank_of(scale, entry.rank)?.map(|rank| rank.to_string()))
        .bind(entry.value)
        .bind(&entry.note)
        .bind(&now)
        .execute(&mut *conn)
        .await?;
    }

    for (position, entry) in source.inventory.iter().enumerate() {
        let slot = entry
            .slot
            .map(|place| imported(&done.slots, place, "export.characters.inventory.slot"))
            .transpose()?;
        sql::query(
            "INSERT INTO inventory_entries \
                 (id, character_id, item_id, position, quantity, note, slot_id, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(InventoryEntryId::new().to_string())
        .bind(character.to_string())
        .bind(imported(&done.items, entry.item, "export.characters.inventory")?.to_string())
        .bind(position as i64)
        .bind(i64::from(entry.quantity))
        .bind(&entry.note)
        .bind(slot.map(|slot| slot.to_string()))
        .bind(&now)
        .execute(&mut *conn)
        .await?;
    }

    let mut magic = CharacterMagic::default();
    for entry in &source.schools {
        let scale = rules
            .and_then(|rules| rules.schools.as_ref())
            .and_then(|schools| schools.get(entry.school))
            .and_then(|school| school.scale);
        magic.schools.push(CharacterSchool {
            school: imported(&done.schools, entry.school, "export.characters.schools")?,
            rank: rank_of(scale, entry.rank)?,
            value: entry.value,
        });
    }
    for entry in &source.spells {
        magic.spells.push(CharacterSpell {
            spell: imported(&done.spells, entry.spell, "export.characters.spells")?,
            note: entry.note.clone(),
        });
    }
    write_character_magic(conn, campaign, character, &magic).await?;
    let states = source
        .states
        .iter()
        .map(|entry| {
            Ok(CharacterState {
                state: imported(&done.states, entry.state, "export.characters.states")?,
                note: entry.note.clone(),
            })
        })
        .collect::<DbResult<Vec<_>>>()?;
    write_character_states(conn, campaign, character, &states).await
}

impl Database {
    /// Export complet d'une campagne, lu dans une même transaction (donc
    /// cohérent même si la campagne change pendant la lecture).
    pub async fn export_campaign(
        &self,
        id: CampaignId,
        generator: &str,
    ) -> DbResult<CampaignExport> {
        let mut tx = self.pool.begin().await?;
        let campaign: Campaign = sql::query_as::<CampaignRow>(concat!(
            "SELECT ",
            campaign_columns!(),
            " FROM campaigns c WHERE c.id = ?"
        ))
        .bind(id.to_string())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound)?
        .try_into()?;

        let image_rows: Vec<ImageExportRow> = sql::query_as(
            "SELECT a.id, a.sha256, a.format, b.data FROM assets a \
             JOIN asset_blobs b ON b.sha256 = a.sha256 WHERE a.campaign_id = ?",
        )
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let mut images = CampaignImages {
            by_id: image_rows
                .into_iter()
                .map(|row| (row.id, (row.sha256, row.format, row.data)))
                .collect(),
            exported: Vec::new(),
        };

        let illustration =
            images.reference(campaign.illustration.map(|id| id.to_string()).as_deref())?;

        // Règles : chaque élément est désigné par sa place dans sa liste.
        let sheet = stat_sheet_of(&mut tx, id).await?;
        let abilities = abilities_of(&mut tx, id).await?;
        let slots = slots_of(&mut tx, id).await?;
        let items = items_of(&mut tx, id).await?;
        let dice = dice_rules_of(&mut tx, id).await?;
        let scale_at = places(sheet.scales.iter().map(|scale| scale.id));
        let stat_at = places(sheet.stats.iter().map(|stat| stat.id));
        let ability_at = places(abilities.iter().map(|ability| ability.id));
        let slot_at = places(slots.iter().map(|slot| slot.id));
        let item_at = places(items.iter().map(|item| item.id));
        let schools = schools_of(&mut tx, id).await?;
        let spells = spells_of(&mut tx, id).await?;
        let states = states_of(&mut tx, id).await?;
        let school_at = places(schools.iter().map(|school| school.id));
        let spell_at = places(spells.iter().map(|spell| spell.id));
        let state_at = places(states.iter().map(|state| state.id));
        // Les règles désignent les choses par identifiant ; le fichier, par
        // place. Un test qui désigne une chose supprimée depuis est retiré.
        let catalog = RuleCatalog {
            sheet: &sheet,
            abilities: &abilities,
            schools: &schools,
            items: &items,
            states: &states,
        };
        let mut exported_schools = Vec::with_capacity(schools.len());
        for school in &schools {
            exported_schools.push(ExportedSchool {
                name: school.name.clone(),
                family: school.family.clone(),
                description: school.description.clone(),
                origin: school.origin.clone(),
                rules: school.rules.clone(),
                image: images.reference(school.image.map(|id| id.to_string()).as_deref())?,
                scale: school.scale.and_then(|scale| scale_at.get(&scale).copied()),
                stat: school.stat.and_then(|stat| stat_at.get(&stat).copied()),
                access: school
                    .access
                    .as_ref()
                    .and_then(|c| catalog.place_condition(c)),
                access_note: school.access_note.clone(),
            });
        }
        let exported_spells = spells
            .iter()
            .map(|spell| {
                let at = place_of(&school_at, &spell.school, "spells.school_id")?;
                Ok(ExportedSpell {
                    school: at,
                    name: spell.name.clone(),
                    icon: spell.icon.clone(),
                    description: spell.description.clone(),
                    rank: rank_place(&sheet, schools[at].scale, spell.rank),
                    cost: spell.cost.clone(),
                    range: spell.range.clone(),
                    duration: spell.duration.clone(),
                    casting_time: spell.casting_time.clone(),
                    effect: spell.effect.clone(),
                    roll: spell.roll.as_ref().and_then(|f| catalog.place_formula(f)),
                    conditions: spell
                        .conditions
                        .as_ref()
                        .and_then(|c| catalog.place_condition(c)),
                    restrictions: spell.restrictions.clone(),
                })
            })
            .collect::<DbResult<Vec<_>>>()?;
        let exported_states = states
            .iter()
            .map(|state| {
                Ok(ExportedState {
                    kind: state.kind,
                    name: state.name.clone(),
                    icon: state.icon.clone(),
                    color: state.color.clone(),
                    description: state.description.clone(),
                    duration: state.duration.clone(),
                    modifiers: state
                        .modifiers
                        .iter()
                        .map(|modifier| {
                            Ok(ExportedModifier {
                                stat: place_of(
                                    &stat_at,
                                    &modifier.stat,
                                    "state_modifiers.stat_id",
                                )?,
                                ranks: modifier.ranks,
                                value: modifier.value,
                            })
                        })
                        .collect::<DbResult<_>>()?,
                })
            })
            .collect::<DbResult<Vec<_>>>()?;

        let mut exported_items = Vec::with_capacity(items.len());
        for item in &items {
            exported_items.push(ExportedItem {
                category: item.category,
                name: item.name.clone(),
                description: item.description.clone(),
                image: images.reference(item.image.map(|id| id.to_string()).as_deref())?,
                rarity: item.rarity,
                weight: item.weight,
                value: item.value,
                properties: item.properties.clone(),
                effects: item.effects.clone(),
                conditions: item.conditions.clone(),
                slots: item
                    .slots
                    .iter()
                    .map(|slot| place_of(&slot_at, slot, "item_slots.slot_id"))
                    .collect::<DbResult<_>>()?,
                modifiers: item
                    .modifiers
                    .iter()
                    .map(|modifier| {
                        Ok(ExportedModifier {
                            stat: place_of(&stat_at, &modifier.stat, "item_modifiers.stat_id")?,
                            ranks: modifier.ranks,
                            value: modifier.value,
                        })
                    })
                    .collect::<DbResult<_>>()?,
                grants: item
                    .grants
                    .iter()
                    .map(|ability| place_of(&ability_at, ability, "item_grants.ability_id"))
                    .collect::<DbResult<_>>()?,
            });
        }
        let rules = ExportedRules {
            internal_values: sheet.internal_values,
            scales: sheet
                .scales
                .iter()
                .map(|scale| ExportedScale {
                    name: scale.name.clone(),
                    ranks: scale
                        .ranks
                        .iter()
                        .map(|rank| ExportedRank {
                            name: rank.name.clone(),
                            description: rank.description.clone(),
                            color: rank.color.clone(),
                            icon: rank.icon.clone(),
                            progression: rank.progression.clone(),
                            value: rank.value,
                            condition: rank
                                .condition
                                .as_ref()
                                .and_then(|c| catalog.place_condition(c)),
                        })
                        .collect(),
                })
                .collect(),
            stats: sheet
                .stats
                .iter()
                .map(|stat| {
                    Ok(ExportedStat {
                        name: stat.name.clone(),
                        description: stat.description.clone(),
                        scale: place_of(&scale_at, &stat.scale, "stat_definitions.scale_id")?,
                    })
                })
                .collect::<DbResult<_>>()?,
            abilities: abilities
                .iter()
                .map(|ability| {
                    Ok(ExportedAbility {
                        kind: ability.kind,
                        name: ability.name.clone(),
                        description: ability.description.clone(),
                        scale: ability
                            .scale
                            .map(|scale| {
                                place_of(&scale_at, &scale, "ability_definitions.scale_id")
                            })
                            .transpose()?,
                        open_to_players: ability.open_to_players,
                    })
                })
                .collect::<DbResult<_>>()?,
            slots: slots
                .iter()
                .map(|slot| ExportedSlot {
                    name: slot.name.clone(),
                    capacity: slot.capacity,
                })
                .collect(),
            items: exported_items,
            dice,
            schools: Some(exported_schools),
            spells: exported_spells,
            states: Some(exported_states),
        };

        let character_rows: Vec<CharacterExportRow> = sql::query_as(
            "SELECT c.id, c.name, c.concept, c.description, c.gm_notes, c.portrait_id, \
             u.display_name AS owner_name, c.sheet, c.created_at, c.kind, c.template, \
             c.revealed, c.location_id, c.npc \
             FROM characters c LEFT JOIN users u ON u.id = c.owner_id \
             WHERE c.campaign_id = ? ORDER BY c.created_at, c.id",
        )
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let mut characters = Vec::with_capacity(character_rows.len());
        let mut character_ids: Vec<CharacterId> = Vec::with_capacity(character_rows.len());
        // Rôles, résolus une fois les lieux numérotés : (genre, modèle,
        // révélé, lieu, détails).
        let mut roles = Vec::with_capacity(character_rows.len());
        for row in character_rows {
            let character: CharacterId = crate::convert::parse_id("characters.id", &row.id)?;
            let stats = character_stats_of(&mut tx, id, character)
                .await?
                .into_iter()
                .map(|value| {
                    let scale = sheet.stat(value.stat).map(|stat| stat.scale);
                    Ok(ExportedCharacterStat {
                        stat: place_of(&stat_at, &value.stat, "character_stats.stat_id")?,
                        rank: rank_place(&sheet, scale, value.rank),
                        value: value.value,
                    })
                })
                .collect::<DbResult<_>>()?;
            let owned_abilities = character_abilities_of(&mut tx, id, character)
                .await?
                .into_iter()
                .map(|value| {
                    let at = place_of(
                        &ability_at,
                        &value.ability,
                        "character_abilities.ability_id",
                    )?;
                    Ok(ExportedCharacterAbility {
                        ability: at,
                        rank: rank_place(&sheet, abilities[at].scale, value.rank),
                        value: value.value,
                        note: value.note,
                    })
                })
                .collect::<DbResult<_>>()?;
            let inventory = inventory_of(&mut tx, id, character)
                .await?
                .into_iter()
                .map(|entry| {
                    Ok(ExportedInventoryEntry {
                        item: place_of(&item_at, &entry.item, "inventory_entries.item_id")?,
                        quantity: entry.quantity,
                        note: entry.note,
                        slot: entry.slot.and_then(|slot| slot_at.get(&slot).copied()),
                    })
                })
                .collect::<DbResult<_>>()?;
            let magic = character_magic_of(&mut tx, id, character).await?;
            let known_schools = magic
                .schools
                .into_iter()
                .map(|entry| {
                    let at = place_of(&school_at, &entry.school, "character_schools.school_id")?;
                    Ok(ExportedCharacterSchool {
                        school: at,
                        rank: rank_place(&sheet, schools[at].scale, entry.rank),
                        value: entry.value,
                    })
                })
                .collect::<DbResult<_>>()?;
            let known_spells = magic
                .spells
                .into_iter()
                .map(|entry| {
                    Ok(ExportedCharacterSpell {
                        spell: place_of(&spell_at, &entry.spell, "character_spells.spell_id")?,
                        note: entry.note,
                    })
                })
                .collect::<DbResult<_>>()?;
            let active_states = character_states_of(&mut tx, id, character)
                .await?
                .into_iter()
                .map(|entry| {
                    Ok(ExportedCharacterState {
                        state: place_of(&state_at, &entry.state, "character_states.state_id")?,
                        note: entry.note,
                    })
                })
                .collect::<DbResult<_>>()?;
            roles.push((
                row.kind,
                row.template,
                row.revealed,
                row.location_id,
                row.npc,
            ));
            characters.push(ExportedCharacter {
                portrait: images.reference(row.portrait_id.as_deref())?,
                name: row.name,
                concept: row.concept,
                description: row.description,
                gm_notes: row.gm_notes,
                player: row.owner_name,
                sheet: serde_json::from_str(&row.sheet)
                    .map_err(|e| corrupt("characters.sheet", e.to_string()))?,
                stats,
                abilities: owned_abilities,
                inventory,
                schools: known_schools,
                spells: known_spells,
                states: active_states,
                role: None,
                created_at: parse_timestamp("characters.created_at", &row.created_at)?,
            });
            character_ids.push(character);
        }
        let character_at = places(character_ids.iter().copied());

        let session_rows: Vec<SessionExportRow> = sql::query_as(
            "SELECT number, title, status, scheduled_for, opened_at, closed_at, created_at \
             FROM game_sessions WHERE campaign_id = ? ORDER BY number",
        )
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let sessions = session_rows
            .into_iter()
            .map(|row| {
                Ok(ExportedSession {
                    number: u32::try_from(row.number)
                        .map_err(|_| corrupt("game_sessions.number", row.number.to_string()))?,
                    title: row.title,
                    status: GameSessionStatus::from_code(&row.status)
                        .ok_or_else(|| corrupt("game_sessions.status", row.status.clone()))?,
                    scheduled_for: parse_optional_timestamp(
                        "game_sessions.scheduled_for",
                        row.scheduled_for.as_deref(),
                    )?,
                    opened_at: parse_optional_timestamp(
                        "game_sessions.opened_at",
                        row.opened_at.as_deref(),
                    )?,
                    closed_at: parse_optional_timestamp(
                        "game_sessions.closed_at",
                        row.closed_at.as_deref(),
                    )?,
                    created_at: parse_timestamp("game_sessions.created_at", &row.created_at)?,
                })
            })
            .collect::<DbResult<Vec<_>>>()?;

        // Journal : ce que lit le MJ (jamais les notes privées des joueurs),
        // du plus ancien au plus récent.
        let mut journal: Vec<ExportedJournalEntry> = Vec::new();
        for entry in journal_of(&mut tx, id, JournalReader::GameMaster)
            .await?
            .into_iter()
            .rev()
        {
            let character = match entry.character {
                Some(character) => Some(place_of(
                    &character_at,
                    &character,
                    "journal_entries.character_id",
                )?),
                None => None,
            };
            journal.push(ExportedJournalEntry {
                character,
                author: entry.author_name,
                by_game_master: entry.by_game_master,
                category: entry.category,
                title: entry.title,
                body: entry.body,
                visibility: entry.visibility,
                status: entry.status,
                created_at: entry.created_at,
                updated_at: entry.updated_at,
            });
        }

        let change_rows: Vec<ChangeExportRow> = sql::query_as(&format!(
            "SELECT actor_name, action, subject, detail, created_at \
             FROM change_log WHERE campaign_id = ? AND action IN {} ORDER BY id",
            known_actions()
        ))
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let history = change_rows
            .into_iter()
            .map(|row| {
                Ok(ExportedChange {
                    actor: row.actor_name,
                    action: ChangeAction::from_code(&row.action)
                        .ok_or_else(|| corrupt("change_log.action", row.action.clone()))?,
                    subject: row.subject,
                    detail: row.detail,
                    created_at: parse_timestamp("change_log.created_at", &row.created_at)?,
                })
            })
            .collect::<DbResult<Vec<_>>>()?;
        let world = world_of(&mut tx, id, &character_ids, &mut images).await?;
        let location_ids: Vec<LocationId> = locations_of(&mut tx, id)
            .await?
            .into_iter()
            .map(|l| l.id)
            .collect();
        let location_at = places(location_ids.iter().copied());
        for (character, (kind, template, revealed, location, npc)) in
            characters.iter_mut().zip(roles)
        {
            let location = location
                .as_deref()
                .map(|l| crate::convert::parse_id::<LocationId>("characters.location_id", l))
                .transpose()?
                .and_then(|l| location_at.get(&l).copied());
            character.role = exported_role(&kind, template, revealed, location, &npc)?;
        }
        let living: Vec<bool> = characters
            .iter()
            .map(|c| !c.role.as_ref().is_some_and(|r| r.template))
            .collect();
        let society = society_of(
            &mut tx,
            id,
            &character_ids,
            &living,
            &location_ids,
            &mut images,
        )
        .await?;
        tx.commit().await?;

        Ok(CampaignExport {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            exported_at: chrono::Utc::now(),
            generator: generator.into(),
            campaign: ExportedCampaign {
                name: campaign.name,
                description: campaign.description,
                public_description: campaign.public_description,
                universe: campaign.universe,
                status: campaign.status,
                access: campaign.access,
                illustration,
                created_at: campaign.created_at,
            },
            rules: Some(rules),
            characters,
            sessions,
            journal,
            history,
            world: Some(world),
            society: Some(society),
            images: images.exported,
        })
    }

    /// Crée une campagne à partir d'un export **déjà validé**
    /// ([`CampaignExport::validated`]) dont les images ont été vérifiées
    /// (`images`, par empreinte). `gm` en devient le maître du jeu.
    ///
    /// Tout est écrit dans une seule transaction : un import qui échoue ne
    /// laisse rien derrière lui. Les personnages arrivent libres ; un nouveau
    /// code d'accès est tiré. Sans règles dans le fichier (fichier antérieur),
    /// la campagne reçoit celles par défaut.
    pub async fn import_campaign(
        &self,
        export: &CampaignExport,
        images: &HashMap<String, NewImage>,
        gm: &User,
    ) -> DbResult<Campaign> {
        let id = CampaignId::new();
        let now = now();
        let mut tx = self.pool.begin().await?;
        let source = &export.campaign;

        let mut inserted = false;
        for _ in 0..ACCESS_CODE_ATTEMPTS {
            let result = sql::query(
                "INSERT INTO campaigns \
                 (id, name, description, public_description, universe, access_code, status, \
                  join_policy, players_see_party, players_choose_characters, \
                  players_edit_characters, player_fields, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id.to_string())
            .bind(&source.name)
            .bind(&source.description)
            .bind(&source.public_description)
            .bind(&source.universe)
            .bind(random_access_code().as_str())
            .bind(source.status.as_str())
            .bind(source.access.join_policy.as_str())
            .bind(source.access.players_see_party)
            .bind(source.access.players_choose_characters)
            .bind(source.access.players_edit_characters)
            .bind(fields_json(source.access.player_fields)?)
            .bind(format_timestamp(source.created_at))
            .bind(&now)
            .execute(&mut *tx)
            .await;
            match result {
                Ok(_) => {
                    inserted = true;
                    break;
                }
                Err(error) if is_unique_violation_on(&error, "access_code") => continue,
                Err(error) => return Err(error.into()),
            }
        }
        if !inserted {
            return Err(DbError::AccessCodeExhausted);
        }

        sql::query(
            "INSERT INTO campaign_members \
             (campaign_id, user_id, role, status, requested_at, decided_at) \
             VALUES (?, ?, 'gm', 'approved', ?, ?)",
        )
        .bind(id.to_string())
        .bind(gm.id.to_string())
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        if let Some(key) = &source.illustration {
            let asset = insert_image(&mut tx, id, image_for(images, key)?).await?;
            sql::query("UPDATE campaigns SET illustration_id = ? WHERE id = ?")
                .bind(asset.to_string())
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }

        let rules = match &export.rules {
            Some(rules) => import_rules(&mut tx, id, rules, images).await?,
            None => {
                seed_default_sheet(&mut tx, id).await?;
                seed_default_slots(&mut tx, id).await?;
                seed_default_schools(&mut tx, id).await?;
                seed_default_states(&mut tx, id).await?;
                ImportedRules::default()
            }
        };
        let mut character_ids = Vec::with_capacity(export.characters.len());
        for character in &export.characters {
            let portrait = match &character.portrait {
                Some(key) => Some(insert_image(&mut tx, id, image_for(images, key)?).await?),
                None => None,
            };
            let character_id = CharacterId::new();
            sql::query(
                "INSERT INTO characters \
                 (id, campaign_id, name, concept, description, gm_notes, portrait_id, \
                  sheet, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(character_id.to_string())
            .bind(id.to_string())
            .bind(&character.name)
            .bind(&character.concept)
            .bind(&character.description)
            .bind(&character.gm_notes)
            .bind(portrait.map(|asset| asset.to_string()))
            .bind(sheet_json(&character.sheet)?)
            .bind(format_timestamp(character.created_at))
            .bind(&now)
            .execute(&mut *tx)
            .await?;
            import_sheet(
                &mut tx,
                id,
                character_id,
                character,
                export.rules.as_ref(),
                &rules,
            )
            .await?;
            character_ids.push(character_id);
        }

        // Univers et cartes ; sans eux (fichier antérieur), les types de
        // lieux par défaut.
        let location_ids = match &export.world {
            Some(world) => import_world(&mut tx, id, world, images, &character_ids).await?,
            None => {
                seed_default_location_types(&mut tx, id).await?;
                Vec::new()
            }
        };

        // Rôles des personnages, puis habitants du monde et chronique.
        let roles: Vec<_> = export.characters.iter().map(|c| c.role.clone()).collect();
        import_roles(&mut tx, &roles, &character_ids, &location_ids).await?;
        if let Some(society) = &export.society {
            import_society(&mut tx, id, society, images, &character_ids, &location_ids).await?;
        }

        for session in &export.sessions {
            sql::query(
                "INSERT INTO game_sessions \
                 (id, campaign_id, number, title, status, scheduled_for, opened_at, closed_at, \
                  created_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(GameSessionId::new().to_string())
            .bind(id.to_string())
            .bind(i64::from(session.number))
            .bind(&session.title)
            .bind(session.status.as_str())
            .bind(session.scheduled_for.map(format_timestamp))
            .bind(session.opened_at.map(format_timestamp))
            .bind(session.closed_at.map(format_timestamp))
            .bind(format_timestamp(session.created_at))
            .execute(&mut *tx)
            .await?;
        }

        // Journal, du plus ancien au plus récent : les identifiants suivent
        // l'ordre d'écriture. Les auteurs ne sont pas sur ce serveur : seul
        // leur nom reste.
        for entry in &export.journal {
            let character = entry
                .character
                .map(|place| imported(&character_ids, place, "export.journal.character"))
                .transpose()?;
            sql::query(
                "INSERT INTO journal_entries \
                     (id, campaign_id, character_id, author_id, author_name, by_game_master, \
                      category, title, body, visibility, status, created_at, updated_at) \
                 VALUES (?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(JournalEntryId::new().to_string())
            .bind(id.to_string())
            .bind(character.map(|character| character.to_string()))
            .bind(&entry.author)
            .bind(entry.by_game_master)
            .bind(entry.category.code())
            .bind(&entry.title)
            .bind(&entry.body)
            .bind(entry.visibility.code())
            .bind(entry.status.code())
            .bind(format_timestamp(entry.created_at))
            .bind(format_timestamp(entry.updated_at))
            .execute(&mut *tx)
            .await?;
        }

        for change in &export.history {
            let entry = NewChange {
                campaign: Some(id),
                actor: None,
                action: change.action,
                subject: &change.subject,
                detail: &change.detail,
            };
            insert_change(
                &mut tx,
                &entry,
                change.actor.as_deref(),
                &format_timestamp(change.created_at),
            )
            .await?;
        }
        record_import(&mut tx, id, gm, &source.name, &now).await?;

        tx.commit().await?;
        self.campaign(id).await
    }
}

/// Univers et cartes de la campagne, chaque élément désigné par sa place.
async fn world_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    characters: &[CharacterId],
    images: &mut CampaignImages,
) -> DbResult<ExportedWorld> {
    let types = location_types_of(conn, campaign).await?;
    let type_at = places(types.iter().map(|t| t.id));
    let locations = locations_of(conn, campaign).await?;
    let location_at = places(locations.iter().map(|l| l.id));
    let maps = maps_of(conn, campaign).await?;
    let map_at = places(maps.iter().map(|m| m.id));
    let character_at = places(characters.iter().copied());

    let mut exported_locations = Vec::with_capacity(locations.len());
    for (index, location) in locations.into_iter().enumerate() {
        exported_locations.push(ExportedLocation {
            // Le parent précède toujours (ordre de l'arbre) ; une base
            // incohérente range le lieu à la racine.
            parent: location
                .parent
                .and_then(|p| location_at.get(&p).copied())
                .filter(|&p| p < index),
            kind: location.kind.and_then(|k| type_at.get(&k).copied()),
            image: images.reference(location.image.map(|i| i.to_string()).as_deref())?,
            neighbors: location
                .neighbors
                .iter()
                .filter_map(|n| {
                    Some(ExportedNeighbor {
                        location: *location_at.get(&n.location)?,
                        note: n.note.clone(),
                    })
                })
                .collect(),
            name: location.name,
            details: location.details,
            revealed: location.revealed,
            player_fields: location.player_fields,
        });
    }

    let mut exported_maps = Vec::with_capacity(maps.len());
    for map in &maps {
        let layers = layers_of(conn, map.id).await?;
        let layer_at = places(layers.iter().map(|l| l.id));
        let mut tiles = Vec::new();
        // Un fond dont l'envoi n'est pas terminé ne voyage pas.
        if map.background == BackgroundState::Ready {
            for tile in tiles_of(conn, map.id).await? {
                let image = images
                    .reference(Some(&tile.asset.to_string()))?
                    .ok_or_else(|| corrupt("map_tiles.asset_id", tile.asset.to_string()))?;
                tiles.push(ExportedTile {
                    level: tile.level,
                    x: tile.x,
                    y: tile.y,
                    image,
                });
            }
        }
        let fog = fog_of(conn, map).await?;
        let elements = elements_of(conn, map.id)
            .await?
            .into_iter()
            .filter_map(|e| {
                Some(ExportedElement {
                    layer: *layer_at.get(&e.layer)?,
                    kind: e.kind,
                    points: e.points,
                    label: e.label,
                    description: e.description,
                    color: e.color,
                    size: Some(e.size),
                    rotation: e.rotation,
                    opacity: e.opacity,
                    location: e.location.and_then(|l| location_at.get(&l).copied()),
                    target: e.target.and_then(|t| map_at.get(&t).copied()),
                    character: e.character.and_then(|c| character_at.get(&c).copied()),
                    secret: e.secret,
                })
            })
            .collect();
        exported_maps.push(ExportedMap {
            name: map.name.clone(),
            location: map.location.and_then(|l| location_at.get(&l).copied()),
            width: map.width,
            height: map.height,
            background_color: map.background_color.clone(),
            grid: map.grid.clone(),
            scale: map.scale.clone(),
            shown_to_players: map.shown_to_players,
            fog: map.fog,
            fog_group: Some(fog.group),
            tiles,
            layers: layers
                .into_iter()
                .map(|l| ExportedLayer {
                    kind: l.kind,
                    name: l.name,
                    visible: l.visible,
                    locked: l.locked,
                    shown_to_players: l.shown_to_players,
                })
                .collect(),
            elements,
        });
    }

    Ok(ExportedWorld {
        location_types: types
            .into_iter()
            .map(|t| ExportedLocationType {
                name: t.name,
                icon: t.icon,
            })
            .collect(),
        locations: exported_locations,
        maps: exported_maps,
    })
}

/// Recrée l'univers et les cartes d'un export validé. `characters` : les
/// personnages créés, dans l'ordre du fichier.
async fn import_world(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    world: &ExportedWorld,
    images: &HashMap<String, NewImage>,
    characters: &[CharacterId],
) -> DbResult<Vec<LocationId>> {
    let mut type_ids = Vec::with_capacity(world.location_types.len());
    for (position, kind) in world.location_types.iter().enumerate() {
        type_ids
            .push(insert_location_type(conn, campaign, position, &kind.name, &kind.icon).await?);
    }

    // Lieux dans l'ordre de l'arbre : chacun arrive après son parent, en
    // dernier parmi ses frères, ce qui reproduit leur ordre.
    let mut location_ids: Vec<LocationId> = Vec::with_capacity(world.locations.len());
    for location in &world.locations {
        let id = LocationId::new();
        let draft = LocationDraft {
            parent: location
                .parent
                .map(|p| imported(&location_ids, p, "export.world.locations.parent"))
                .transpose()?,
            kind: location
                .kind
                .map(|k| imported(&type_ids, k, "export.world.locations.kind"))
                .transpose()?,
            name: location.name.clone(),
            details: location.details.clone(),
            revealed: location.revealed,
            player_fields: location.player_fields,
            neighbors: Vec::new(),
        };
        insert_location(conn, campaign, id, &draft).await?;
        if let Some(key) = &location.image {
            let asset = insert_image(conn, campaign, image_for(images, key)?).await?;
            sql::query("UPDATE locations SET image_id = ? WHERE id = ?")
                .bind(asset.to_string())
                .bind(id.to_string())
                .execute(&mut *conn)
                .await?;
        }
        location_ids.push(id);
    }
    for (id, location) in location_ids.iter().zip(&world.locations) {
        for neighbor in &location.neighbors {
            let other = imported(
                &location_ids,
                neighbor.location,
                "export.world.locations.neighbors",
            )?;
            insert_neighbor(conn, *id, other, &neighbor.note).await?;
        }
    }

    // Les cartes d'abord, toutes : un élément peut ouvrir une carte placée
    // après la sienne.
    let map_ids: Vec<MapId> = world.maps.iter().map(|_| MapId::new()).collect();
    let mut layer_ids = Vec::with_capacity(world.maps.len());
    for (map, &map_id) in world.maps.iter().zip(&map_ids) {
        let draft = MapDraft {
            location: map
                .location
                .map(|l| imported(&location_ids, l, "export.world.maps.location"))
                .transpose()?,
            name: map.name.clone(),
            width: map.width,
            height: map.height,
            background_color: map.background_color.clone(),
            grid: map.grid.clone(),
            scale: map.scale.clone(),
            shown_to_players: map.shown_to_players,
            fog: map.fog,
        };
        let layers = LayersDraft {
            layers: map
                .layers
                .iter()
                .map(|l| LayerDraft {
                    id: None,
                    kind: l.kind,
                    name: l.name.clone(),
                    visible: l.visible,
                    locked: l.locked,
                    shown_to_players: l.shown_to_players,
                })
                .collect(),
        };
        layer_ids.push(insert_map(conn, campaign, map_id, &draft, &layers).await?);
        for tile in &map.tiles {
            insert_tile(
                conn,
                campaign,
                map_id,
                (tile.level, tile.x, tile.y),
                image_for(images, &tile.image)?,
            )
            .await?;
        }
        if !map.tiles.is_empty() {
            sql::query("UPDATE maps SET background = 'ready' WHERE id = ?")
                .bind(map_id.to_string())
                .execute(&mut *conn)
                .await?;
        }
        if let Some(group) = &map.fog_group {
            sql::query("UPDATE maps SET fog_group = ? WHERE id = ?")
                .bind(group.to_bytes())
                .bind(map_id.to_string())
                .execute(&mut *conn)
                .await?;
        }
    }
    for ((map, &map_id), layers) in world.maps.iter().zip(&map_ids).zip(&layer_ids) {
        for element in &map.elements {
            let draft = ElementDraft {
                layer: imported(layers, element.layer, "export.world.maps.elements.layer")?,
                kind: element.kind,
                points: element.points.clone(),
                label: element.label.clone(),
                description: element.description.clone(),
                color: element.color.clone(),
                size: element.size,
                rotation: element.rotation,
                opacity: element.opacity,
                location: element
                    .location
                    .map(|l| imported(&location_ids, l, "export.world.maps.elements.location"))
                    .transpose()?,
                target: element
                    .target
                    .map(|t| imported(&map_ids, t, "export.world.maps.elements.target"))
                    .transpose()?,
                character: element
                    .character
                    .map(|c| imported(characters, c, "export.world.maps.elements.character"))
                    .transpose()?,
                secret: element.secret,
            };
            insert_element(conn, map_id, MapElementId::new(), &draft).await?;
        }
    }
    Ok(location_ids)
}

pub(crate) fn image_for<'a>(
    images: &'a HashMap<String, NewImage>,
    key: &str,
) -> DbResult<&'a NewImage> {
    images
        .get(key)
        .ok_or_else(|| corrupt("image importée", key.to_owned()))
}

async fn record_import(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    gm: &User,
    name: &str,
    at: &str,
) -> DbResult<()> {
    let entry = NewChange::in_campaign(campaign, gm, ChangeAction::CampaignImported, name);
    insert_change(conn, &entry, Some(&gm.display_name), at).await?;
    Ok(())
}
