//! Packs de contenu ([`jdr_core::pack`]) : la bibliothèque du serveur, et
//! l'ajout d'un pack à une campagne existante.
//!
//! L'ajout **fusionne** : ce que la campagne a déjà sous le même nom est
//! gardé tel quel, le reste est créé. Quand un nom est pris par un élément de
//! forme différente (une échelle aux rangs différents, une statistique sur une
//! autre échelle…), l'élément du pack est ajouté sous un autre nom :
//! « Force (Bestiaire) ». Les règles du pack qui désignent ses propres
//! éléments sont rapportées aux éléments retenus.
//!
//! L'import d'une campagne entière passe par la même fusion, dans une
//! campagne vide : rien n'y est gardé ni renommé.

use std::collections::HashMap;

use jdr_core::abilities::ABILITIES_MAX;
use jdr_core::dice::DICE_PRESETS_MAX;
use jdr_core::export::{EXPORT_FORMAT, ExportedModifier, ExportedRarity, ExportedRules};
use jdr_core::inventory::{ITEMS_MAX, SLOTS_MAX};
use jdr_core::magic::{
    MagicSchool, SCHOOL_NAME_MAX_CHARS, SCHOOLS_MAX, SPELLS_MAX, SchoolDraft, Spell,
};
use jdr_core::pack::{
    AppliedPack, ContentPack, LIBRARY_MAX, LibraryPack, PACK_FORMAT, PACK_VERSION, PackContents,
    PackManifest, PackReport,
};
use jdr_core::rarity::{QUALITIES_MAX, RARITIES_MAX, default_rarities};
use jdr_core::rules::{PlacedCondition, RuleCatalog};
use jdr_core::states::{STATES_MAX, StateDefinition};
use jdr_core::stats::{RANK_SCALE_NAME_MAX_CHARS, RANK_SCALES_MAX, STAT_NAME_MAX_CHARS, STATS_MAX};
use jdr_core::{
    AbilityId, CampaignId, ChangeAction, CharacterId, CharacterKind, ItemDraft, ItemId,
    ItemVariant, QualityDraft, RankDraft, RankScaleDraft, RankScaleId, RarityId, SpellId, StatId,
    StatModifier, StatSheet, StateId, User,
};
use sqlx::AnyConnection;

use crate::abilities::abilities_of;
use crate::assets::{NewImage, insert_image};
use crate::characters::sheet_json;
use crate::convert::{corrupt, now, parse_timestamp, store_rule};
use crate::dice::dice_rules_of;
use crate::export::{ImportedRules, image_for, import_sheet, imported};
use crate::export_society::import_roles;
use crate::history::{NewChange, insert_change};
use crate::inventory::{insert_item, insert_slot, items_of, settle_inventories, slots_of};
use crate::magic::{insert_school, insert_spell, schools_of, spells_of};
use crate::rarities::{insert_quality, insert_rarity, order_rarities, qualities_of, rarities_of};
use crate::sql;
use crate::states::{insert_state, states_of};
use crate::stats::{insert_scale, stat_sheet_of};
use crate::trade::{currencies_of, import_stall, insert_currency};
use crate::{Database, DbError, DbResult};

/// Refus d'un pack, ou erreur de la base.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// Le pack ne peut pas être utilisé ainsi (limite de la campagne ou de
    /// la bibliothèque, personnage introuvable…) ; le message est pour le MJ.
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<sqlx::Error> for PackError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

fn refused<T>(message: String) -> Result<T, PackError> {
    Err(PackError::Refused(message))
}

/// Même nom, aux espaces et à la casse près.
fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Un nom libre pour un élément ajouté dont le nom est pris :
/// « Force (Bestiaire) », puis « Force (Bestiaire) 2 »…
fn free_name(name: &str, suffix: &str, max: usize, mut taken: impl FnMut(&str) -> bool) -> String {
    let mut n = 1u32;
    loop {
        let tail = if n == 1 {
            suffix.to_owned()
        } else {
            format!("{suffix} {n}")
        };
        let room = max.saturating_sub(tail.chars().count());
        let head: String = name.trim().chars().take(room).collect();
        let candidate = format!("{}{tail}", head.trim_end());
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// L'élément du fichier est-il celui-ci ? Même nom, ou le nom qu'un ajout
/// précédent du même pack lui a donné (« Force (Bestiaire) »).
fn known_as(existing: &str, name: &str, suffix: &str, max: usize) -> bool {
    if same(existing, name) {
        return true;
    }
    if suffix.is_empty() {
        return false;
    }
    // Le k-ième nom libre que `free_name` aurait proposé.
    (1..=9).any(|k| {
        let mut seen = 0;
        let form = free_name(name, suffix, max, |_| {
            seen += 1;
            seen < k
        });
        same(existing, &form)
    })
}

/// Vérifie qu'un élément de plus tient dans la limite de la campagne.
fn room(count: usize, max: usize, what: &str) -> Result<(), PackError> {
    if count >= max {
        return refused(format!(
            "La campagne aurait trop de {what} ({max} au plus) : retirez-en avant d'ajouter \
             ce pack."
        ));
    }
    Ok(())
}

/// Résultat de la fusion des règles d'un fichier dans une campagne.
pub(crate) struct Merged {
    /// Élément retenu pour chaque place du fichier.
    pub done: ImportedRules,
    pub report: PackReport,
}

/// Fusionne les règles `rules` dans la campagne. `suffix` distingue les
/// éléments renommés (« (Bestiaire) »). Les réglages généraux de la
/// campagne (valeurs internes, lancer privé) ne changent pas.
pub(crate) async fn merge_rules(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    rules: &ExportedRules,
    images: &HashMap<String, NewImage>,
    suffix: &str,
) -> Result<Merged, PackError> {
    // Ce que la campagne a déjà, seul candidat à être gardé : deux éléments
    // de même nom dans le fichier restent deux éléments.
    let sheet = stat_sheet_of(conn, campaign).await?;
    let old_abilities = abilities_of(conn, campaign).await?;
    let old_slots = slots_of(conn, campaign).await?;
    let old_rarities = rarities_of(conn, campaign).await?;
    let old_qualities = qualities_of(conn, campaign).await?;
    let old_items = items_of(conn, campaign).await?;
    let old_schools = schools_of(conn, campaign).await?;
    let old_spells = spells_of(conn, campaign).await?;
    let old_states = states_of(conn, campaign).await?;
    let mut dice = dice_rules_of(conn, campaign).await?;

    let mut done = ImportedRules::default();
    let mut report = PackReport::default();
    let (added, kept) = (&mut report.added, &mut report.kept);
    let mut renamed = Vec::new();

    // Échelles : gardée si mêmes rangs, dans le même ordre.
    let mut scale_names: Vec<String> = sheet.scales.iter().map(|s| s.name.clone()).collect();
    let mut new_scales = Vec::new();
    for (place, scale) in rules.scales.iter().enumerate() {
        let named = sheet.scales.iter().any(|s| same(&s.name, &scale.name));
        if let Some(found) = sheet.scales.iter().find(|found| {
            known_as(&found.name, &scale.name, suffix, RANK_SCALE_NAME_MAX_CHARS)
                && found.ranks.len() == scale.ranks.len()
                && found
                    .ranks
                    .iter()
                    .zip(&scale.ranks)
                    .all(|(a, b)| same(&a.name, &b.name))
        }) {
            done.scales
                .push((found.id, found.ranks.iter().map(|r| r.id).collect()));
            kept.scales += 1;
            continue;
        }
        room(scale_names.len(), RANK_SCALES_MAX, "échelles de rangs")?;
        let name = if named {
            let name = free_name(&scale.name, suffix, RANK_SCALE_NAME_MAX_CHARS, |n| {
                scale_names.iter().any(|t| same(t, n))
            });
            renamed.push(format!("{} → {name}", scale.name));
            name
        } else {
            scale.name.clone()
        };
        let draft = RankScaleDraft {
            name: name.clone(),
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
                    // Écrite à la fin, une fois tout le catalogue en place.
                    condition: None,
                    value: rank.value,
                })
                .collect(),
        };
        done.scales
            .push(insert_scale(conn, campaign, &draft).await?);
        scale_names.push(name);
        new_scales.push(place);
        added.scales += 1;
    }
    let scale_id = |done: &ImportedRules, place: usize| -> DbResult<RankScaleId> {
        done.scales
            .get(place)
            .map(|(id, _)| *id)
            .ok_or_else(|| corrupt("export.rules.scales", place.to_string()))
    };

    // Statistiques : gardée si même échelle.
    let mut stat_names: Vec<String> = sheet.stats.iter().map(|s| s.name.clone()).collect();
    for stat in &rules.stats {
        let scale = scale_id(&done, stat.scale)?;
        let named = sheet.stats.iter().any(|s| same(&s.name, &stat.name));
        if let Some(found) = sheet.stats.iter().find(|found| {
            found.scale == scale && known_as(&found.name, &stat.name, suffix, STAT_NAME_MAX_CHARS)
        }) {
            done.stats.push(found.id);
            kept.stats += 1;
            continue;
        }
        room(stat_names.len(), STATS_MAX, "statistiques")?;
        let name = if named {
            let name = free_name(&stat.name, suffix, STAT_NAME_MAX_CHARS, |n| {
                stat_names.iter().any(|t| same(t, n))
            });
            renamed.push(format!("{} → {name}", stat.name));
            name
        } else {
            stat.name.clone()
        };
        let id = StatId::new();
        sql::query(
            "INSERT INTO stat_definitions \
             (id, campaign_id, scale_id, position, name, description) \
             VALUES (?, ?, ?, (SELECT COALESCE(MAX(position) + 1, 0) FROM stat_definitions \
                               WHERE campaign_id = ?), ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(scale.to_string())
        .bind(campaign.to_string())
        .bind(&name)
        .bind(&stat.description)
        .execute(&mut *conn)
        .await?;
        done.stats.push(id);
        stat_names.push(name);
        added.stats += 1;
    }

    // Compétences et capacités : gardée si même genre et même échelle.
    let now = now();
    let mut ability_names: Vec<String> = old_abilities.iter().map(|a| a.name.clone()).collect();
    for ability in &rules.abilities {
        let scale = ability.scale.map(|p| scale_id(&done, p)).transpose()?;
        let named = old_abilities
            .iter()
            .any(|a| a.kind == ability.kind && same(&a.name, &ability.name));
        if let Some(found) = old_abilities.iter().find(|found| {
            found.kind == ability.kind
                && found.scale == scale
                && known_as(
                    &found.name,
                    &ability.name,
                    suffix,
                    jdr_core::abilities::ABILITY_NAME_MAX_CHARS,
                )
        }) {
            done.abilities.push(found.id);
            kept.abilities += 1;
            continue;
        }
        room(
            ability_names.len(),
            ABILITIES_MAX,
            "compétences et capacités",
        )?;
        let name = if named {
            let name = free_name(
                &ability.name,
                suffix,
                jdr_core::abilities::ABILITY_NAME_MAX_CHARS,
                |n| ability_names.iter().any(|t| same(t, n)),
            );
            renamed.push(format!("{} → {name}", ability.name));
            name
        } else {
            ability.name.clone()
        };
        let id = AbilityId::new();
        sql::query(
            "INSERT INTO ability_definitions \
                 (id, campaign_id, kind, name, description, scale_id, open_to_players, \
                  created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(ability.kind.code())
        .bind(&name)
        .bind(&ability.description)
        .bind(scale.map(|scale| scale.to_string()))
        .bind(ability.open_to_players)
        .bind(&now)
        .bind(&now)
        .execute(&mut *conn)
        .await?;
        done.abilities.push(id);
        ability_names.push(name);
        added.abilities += 1;
    }

    // Emplacements d'équipement, objets et états : gardés au même nom.
    let mut slot_count = old_slots.len();
    let next_slot: Option<i64> =
        sql::query_scalar("SELECT MAX(position) + 1 FROM equipment_slots WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_one(&mut *conn)
            .await?;
    let mut next_slot = usize::try_from(next_slot.unwrap_or(0)).unwrap_or(0);
    for slot in &rules.slots {
        if let Some(found) = old_slots.iter().find(|s| same(&s.name, &slot.name)) {
            done.slots.push(found.id);
            kept.slots += 1;
            continue;
        }
        room(slot_count, SLOTS_MAX, "emplacements d'équipement")?;
        done.slots
            .push(insert_slot(conn, campaign, next_slot, &slot.name, slot.capacity).await?);
        next_slot += 1;
        slot_count += 1;
        added.slots += 1;
    }

    let modifiers = |done: &ImportedRules, list: &[ExportedModifier]| {
        list.iter()
            .map(|modifier| {
                Ok(StatModifier {
                    stat: imported(&done.stats, modifier.stat, "export.rules.stats")?,
                    ranks: modifier.ranks,
                    value: modifier.value,
                })
            })
            .collect::<DbResult<Vec<_>>>()
    };
    let grants = |done: &ImportedRules, list: &[usize]| {
        list.iter()
            .map(|&place| imported(&done.abilities, place, "export.rules.abilities"))
            .collect::<DbResult<Vec<_>>>()
    };

    // Raretés : gardées au même nom. Une campagne qui a déjà les siennes ne
    // reçoit que celles dont les objets ajoutés ont besoin, à leur rang ; les
    // autres renvoient à celle qui tient la même place.
    let file_rarities: Vec<ExportedRarity> = rules
        .rarities
        .clone()
        .unwrap_or_else(|| default_rarities().iter().map(Into::into).collect());
    let is_kept = |name: &str| old_items.iter().any(|i| same(&i.name, name));
    let mut order: Vec<RarityId> = old_rarities.iter().map(|r| r.id).collect();
    for (place, rarity) in file_rarities.iter().enumerate() {
        if let Some(found) = old_rarities.iter().find(|r| same(&r.name, &rarity.name)) {
            done.rarities.push(found.id);
            kept.rarities += 1;
            continue;
        }
        let needed = old_rarities.is_empty()
            || rules.items.iter().any(|item| {
                !is_kept(&item.name)
                    && (item.rarity_at.unwrap_or(item.rarity.place()) == place
                        || item.variants.iter().any(|v| v.rarity == place))
            });
        if !needed || order.len() >= RARITIES_MAX {
            let nearest = old_rarities
                .get(place)
                .or(old_rarities.last())
                .ok_or_else(|| corrupt("export.rules.rarities", place.to_string()))?;
            done.rarities.push(nearest.id);
            continue;
        }
        let id = insert_rarity(conn, campaign, order.len(), &rarity.clone().into()).await?;
        // Juste après la précédente du fichier.
        let at = done
            .rarities
            .last()
            .and_then(|last| order.iter().position(|id| id == last))
            .map_or(0, |at| at + 1);
        order.insert(at, id);
        done.rarities.push(id);
        added.rarities += 1;
    }
    order_rarities(conn, &order).await?;

    // Qualités : gardées au même nom.
    let mut quality_count = old_qualities.len();
    for quality in &rules.qualities {
        if let Some(found) = old_qualities.iter().find(|q| same(&q.name, &quality.name)) {
            done.qualities.push(found.id);
            kept.qualities += 1;
            continue;
        }
        room(quality_count, QUALITIES_MAX, "qualités d'objets")?;
        let draft = QualityDraft {
            id: None,
            name: quality.name.clone(),
            color: quality.color.clone(),
            description: quality.description.clone(),
            effects: quality.effects,
            price: quality.price,
            modifiers: modifiers(&done, &quality.modifiers)?,
        };
        done.qualities
            .push(insert_quality(conn, campaign, quality_count, &draft).await?);
        quality_count += 1;
        added.qualities += 1;
    }

    // Monnaies : celles de la campagne si elle en a ; les bourses du pack y
    // sont alors changées.
    let old_currencies = currencies_of(conn, campaign).await?;
    for (place, currency) in rules.currencies.iter().flatten().enumerate() {
        if old_currencies.is_empty() {
            insert_currency(conn, campaign, place, &currency.into()).await?;
            added.currencies += 1;
        } else if old_currencies.iter().any(|c| same(&c.name, &currency.name)) {
            kept.currencies += 1;
        }
    }

    let mut item_count = old_items.len();
    for item in &rules.items {
        if let Some(found) = old_items.iter().find(|i| same(&i.name, &item.name)) {
            done.items.push(found.id);
            kept.items += 1;
            continue;
        }
        room(item_count, ITEMS_MAX, "objets")?;
        let id = ItemId::new();
        let rarity = |place: usize| imported(&done.rarities, place, "export.rules.rarities");
        let base = rarity(item.rarity_at.unwrap_or(item.rarity.place()))?;
        let draft = ItemDraft {
            category: item.category,
            name: item.name.clone(),
            description: item.description.clone(),
            rarity: Some(base),
            weight: item.weight,
            value: item.value,
            charges: item.charges,
            properties: item.properties.clone(),
            effects: item.effects.clone(),
            conditions: item.conditions.clone(),
            slots: item
                .slots
                .iter()
                .map(|&place| imported(&done.slots, place, "export.rules.slots"))
                .collect::<DbResult<_>>()?,
            modifiers: modifiers(&done, &item.modifiers)?,
            grants: grants(&done, &item.grants)?,
            variants: item
                .variants
                .iter()
                .map(|variant| {
                    Ok(ItemVariant {
                        rarity: rarity(variant.rarity)?,
                        name: variant.name.clone(),
                        value: variant.value,
                        effects: variant.effects.clone(),
                        modifiers: variant
                            .modifiers
                            .as_deref()
                            .map(|list| modifiers(&done, list))
                            .transpose()?,
                        grants: grants(&done, &variant.grants)?,
                    })
                })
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
        item_count += 1;
        added.items += 1;
    }

    let mut state_count = old_states.len();
    for state in rules.states.iter().flatten() {
        if let Some(found) = old_states.iter().find(|s| same(&s.name, &state.name)) {
            done.states.push(found.id);
            kept.states += 1;
            continue;
        }
        room(state_count, STATES_MAX, "états")?;
        let definition = StateDefinition {
            id: StateId::new(),
            kind: state.kind,
            name: state.name.clone(),
            icon: state.icon.clone(),
            color: state.color.clone(),
            description: state.description.clone(),
            duration: state.duration.clone(),
            modifiers: modifiers(&done, &state.modifiers)?,
        };
        insert_state(conn, campaign, &definition).await?;
        done.states.push(definition.id);
        state_count += 1;
        added.states += 1;
    }

    // Écoles : gardée si même échelle de maîtrise. Leurs conditions d'accès
    // ensuite (elles peuvent désigner une école plus loin dans la liste).
    let mut school_names: Vec<String> = old_schools.iter().map(|s| s.name.clone()).collect();
    let mut new_schools = Vec::new();
    for (place, school) in rules.schools.iter().flatten().enumerate() {
        let scale = school.scale.map(|p| scale_id(&done, p)).transpose()?;
        let named = old_schools.iter().any(|s| same(&s.name, &school.name));
        if let Some(found) = old_schools.iter().find(|found| {
            found.scale == scale
                && known_as(&found.name, &school.name, suffix, SCHOOL_NAME_MAX_CHARS)
        }) {
            done.schools.push(found.id);
            kept.schools += 1;
            continue;
        }
        room(school_names.len(), SCHOOLS_MAX, "écoles de magie")?;
        let name = if named {
            let name = free_name(&school.name, suffix, SCHOOL_NAME_MAX_CHARS, |n| {
                school_names.iter().any(|t| same(t, n))
            });
            renamed.push(format!("{} → {name}", school.name));
            name
        } else {
            school.name.clone()
        };
        let draft = SchoolDraft {
            name: name.clone(),
            family: school.family.clone(),
            description: school.description.clone(),
            origin: school.origin.clone(),
            rules: school.rules.clone(),
            scale,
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
        done.schools
            .push(insert_school(conn, campaign, &draft, image).await?);
        school_names.push(name);
        new_schools.push(place);
        added.schools += 1;
    }

    // Le catalogue dans l'ordre du fichier, fait des éléments retenus, pour
    // traduire les conditions et les formules des éléments ajoutés.
    let sheet = stat_sheet_of(conn, campaign).await?;
    let abilities = abilities_of(conn, campaign).await?;
    let items = items_of(conn, campaign).await?;
    let schools = schools_of(conn, campaign).await?;
    let states = states_of(conn, campaign).await?;
    fn ordered<K: PartialEq + Copy, T: Clone>(
        ids: &[K],
        all: &[T],
        key: impl Fn(&T) -> K,
        context: &'static str,
    ) -> DbResult<Vec<T>> {
        ids.iter()
            .map(|id| {
                all.iter()
                    .find(|t| key(t) == *id)
                    .cloned()
                    .ok_or_else(|| corrupt(context, "élément retenu introuvable"))
            })
            .collect()
    }
    let file_sheet = StatSheet {
        internal_values: sheet.internal_values,
        scales: sheet.scales.clone(),
        stats: ordered(&done.stats, &sheet.stats, |s| s.id, "stat_definitions.id")?,
    };
    let file_abilities = ordered(
        &done.abilities,
        &abilities,
        |a| a.id,
        "ability_definitions.id",
    )?;
    let file_items = ordered(&done.items, &items, |i| i.id, "item_definitions.id")?;
    let file_schools: Vec<MagicSchool> =
        ordered(&done.schools, &schools, |s| s.id, "magic_schools.id")?;
    let file_states = ordered(&done.states, &states, |s| s.id, "state_definitions.id")?;
    let catalog = RuleCatalog {
        sheet: &file_sheet,
        abilities: &file_abilities,
        schools: &file_schools,
        items: &file_items,
        states: &file_states,
    };
    let condition = |placed: &PlacedCondition, context: &'static str| {
        catalog
            .unplace_condition(placed)
            .map_err(|message| corrupt(context, message))
    };

    let file_school_list: Vec<_> = rules.schools.iter().flatten().collect();
    for place in new_schools {
        if let Some(access) = &file_school_list[place].access {
            let access = condition(access, "export.rules.schools.access")?;
            sql::query("UPDATE magic_schools SET access = ? WHERE id = ?")
                .bind(store_rule(Some(&access)))
                .bind(done.schools[place].to_string())
                .execute(&mut *conn)
                .await?;
        }
    }

    // Sorts : gardé si même école et même nom.
    let mut spell_count = old_spells.len();
    for spell in &rules.spells {
        let school = imported(&done.schools, spell.school, "export.rules.schools")?;
        if let Some(found) = old_spells
            .iter()
            .find(|s| s.school == school && same(&s.name, &spell.name))
        {
            done.spells.push(found.id);
            kept.spells += 1;
            continue;
        }
        room(spell_count, SPELLS_MAX, "sorts")?;
        let scale = file_schools[spell.school].scale;
        let rank = spell
            .rank
            .map(|place| {
                scale
                    .and_then(|scale| file_sheet.scale(scale))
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
        spell_count += 1;
        added.spells += 1;
    }

    // Conditions des rangs des échelles ajoutées, qui peuvent tout désigner.
    for place in new_scales {
        let (_, ranks) = &done.scales[place];
        for (rank, id) in rules.scales[place].ranks.iter().zip(ranks) {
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

    // Lancers prédéfinis : ajoutés s'ils manquent.
    let before = dice.presets.len();
    for preset in &rules.dice.presets {
        if dice.presets.iter().any(|p| same(&p.name, &preset.name)) {
            kept.dice_presets += 1;
            continue;
        }
        room(dice.presets.len(), DICE_PRESETS_MAX, "lancers prédéfinis")?;
        dice.presets.push(preset.clone());
        added.dice_presets += 1;
    }
    if dice.presets.len() != before {
        let json = serde_json::to_string(&dice)
            .map_err(|e| corrupt("campaigns.dice_rules", e.to_string()))?;
        sql::query("UPDATE campaigns SET dice_rules = ? WHERE id = ?")
            .bind(json)
            .bind(campaign.to_string())
            .execute(&mut *conn)
            .await?;
    }

    report.renamed = renamed;
    Ok(Merged { done, report })
}

/// Note dans la campagne qu'un pack lui a été ajouté (une seule fois par
/// pack : la dernière version ajoutée).
async fn note_applied(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    manifest: &PackManifest,
    at: &str,
) -> DbResult<()> {
    let pack_id = manifest.id.to_string();
    sql::query("DELETE FROM campaign_content_packs WHERE campaign_id = ? AND pack_id = ?")
        .bind(campaign.to_string())
        .bind(&pack_id)
        .execute(&mut *conn)
        .await?;
    sql::query(
        "INSERT INTO campaign_content_packs (campaign_id, pack_id, name, version, applied_at) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(campaign.to_string())
    .bind(&pack_id)
    .bind(manifest.name.trim())
    .bind(manifest.version.trim())
    .bind(at)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct LibraryRow {
    id: String,
    name: String,
    version: String,
    author: String,
    description: String,
    license: String,
    contents: String,
    byte_size: i64,
    installed_at: String,
}

impl TryFrom<LibraryRow> for LibraryPack {
    type Error = DbError;

    fn try_from(row: LibraryRow) -> DbResult<Self> {
        Ok(LibraryPack {
            manifest: PackManifest {
                id: row
                    .id
                    .parse()
                    .map_err(|_| corrupt("content_packs.id", row.id.clone()))?,
                name: row.name,
                version: row.version,
                author: row.author,
                description: row.description,
                license: row.license,
            },
            contents: serde_json::from_str(&row.contents)
                .map_err(|e| corrupt("content_packs.contents", e.to_string()))?,
            size: u64::try_from(row.byte_size).unwrap_or(0),
            installed_at: parse_timestamp("content_packs.installed_at", &row.installed_at)?,
        })
    }
}

const LIBRARY_COLUMNS: &str =
    "id, name, version, author, description, license, contents, byte_size, installed_at";

impl Database {
    /// Les packs de la bibliothèque, par nom.
    pub async fn content_packs(&self) -> DbResult<Vec<LibraryPack>> {
        let rows: Vec<LibraryRow> = sql::query_as(&format!(
            "SELECT {LIBRARY_COLUMNS} FROM content_packs ORDER BY name, version, id"
        ))
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// Un pack de la bibliothèque.
    pub async fn content_pack(&self, id: uuid::Uuid) -> DbResult<LibraryPack> {
        let row: LibraryRow = sql::query_as(&format!(
            "SELECT {LIBRARY_COLUMNS} FROM content_packs WHERE id = ?"
        ))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)?;
        row.try_into()
    }

    /// Le fichier d'un pack, tel qu'il a été reçu.
    pub async fn content_pack_file(&self, id: uuid::Uuid) -> DbResult<Vec<u8>> {
        sql::query_scalar("SELECT data FROM content_packs WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?
            .ok_or(DbError::NotFound)
    }

    /// Range un pack **validé** dans la bibliothèque ; `data` est son
    /// fichier. Un pack de même identifiant (version précédente) est
    /// remplacé.
    pub async fn install_content_pack(
        &self,
        pack: &ContentPack,
        data: &[u8],
        actor: &User,
    ) -> Result<LibraryPack, PackError> {
        let mut tx = self.pool.begin().await?;
        let id = pack.pack.id.to_string();
        let existing: Option<String> =
            sql::query_scalar("SELECT id FROM content_packs WHERE id = ?")
                .bind(&id)
                .fetch_optional(&mut *tx)
                .await?;
        if existing.is_none() {
            let count: i64 = sql::query_scalar("SELECT COUNT(*) FROM content_packs")
                .fetch_one(&mut *tx)
                .await?;
            if count >= LIBRARY_MAX as i64 {
                return refused(format!(
                    "La bibliothèque est pleine ({LIBRARY_MAX} packs au plus) : retirez-en un \
                     avant d'en ajouter."
                ));
            }
        }
        let contents = serde_json::to_string(&pack.contents())
            .map_err(|e| corrupt("content_packs.contents", e.to_string()))?;
        let now = now();
        sql::query("DELETE FROM content_packs WHERE id = ?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        let manifest = &pack.pack;
        sql::query(
            "INSERT INTO content_packs \
             (id, name, version, author, description, license, contents, byte_size, data, \
              installed_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(manifest.name.trim())
        .bind(manifest.version.trim())
        .bind(manifest.author.trim())
        .bind(&manifest.description)
        .bind(manifest.license.trim())
        .bind(contents)
        .bind(i64::try_from(data.len()).unwrap_or(i64::MAX))
        .bind(data.to_vec())
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        let subject = format!("{} {}", manifest.name.trim(), manifest.version.trim());
        insert_change(
            &mut tx,
            &NewChange::on_server(Some(actor), ChangeAction::ContentPackInstalled, &subject),
            Some(&actor.display_name),
            &now,
        )
        .await?;
        tx.commit().await?;
        Ok(self.content_pack(pack.pack.id).await?)
    }

    /// Retire un pack de la bibliothèque. Les campagnes auxquelles il a été
    /// ajouté gardent ce qu'il leur a apporté.
    pub async fn remove_content_pack(&self, id: uuid::Uuid, actor: &User) -> DbResult<()> {
        let pack = self.content_pack(id).await?;
        let mut tx = self.pool.begin().await?;
        sql::query("DELETE FROM content_packs WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        let subject = format!("{} {}", pack.manifest.name, pack.manifest.version);
        insert_change(
            &mut tx,
            &NewChange::on_server(Some(actor), ChangeAction::ContentPackRemoved, &subject),
            Some(&actor.display_name),
            &now(),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Note qu'une campagne a été créée à partir d'un pack.
    pub async fn note_content_pack(
        &self,
        campaign: CampaignId,
        manifest: &PackManifest,
    ) -> DbResult<()> {
        let mut conn = self.pool.acquire().await?;
        note_applied(&mut conn, campaign, manifest, &now()).await
    }

    /// Les packs ajoutés à une campagne, du plus récent au plus ancien.
    pub async fn applied_content_packs(&self, campaign: CampaignId) -> DbResult<Vec<AppliedPack>> {
        let rows: Vec<(String, String, String, String)> = sql::query_as(
            "SELECT pack_id, name, version, applied_at FROM campaign_content_packs \
             WHERE campaign_id = ? ORDER BY applied_at DESC, name",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, name, version, applied_at)| {
                Ok(AppliedPack {
                    id: id
                        .parse()
                        .map_err(|_| corrupt("campaign_content_packs.pack_id", id.clone()))?,
                    name,
                    version,
                    applied_at: parse_timestamp("campaign_content_packs.applied_at", &applied_at)?,
                })
            })
            .collect()
    }

    /// Ajoute un pack **validé** à une campagne, dont les images ont été
    /// vérifiées. Tout est écrit dans une seule transaction.
    pub async fn apply_content_pack(
        &self,
        campaign: CampaignId,
        pack: &ContentPack,
        images: &HashMap<String, NewImage>,
        gm: &User,
    ) -> Result<PackReport, PackError> {
        let mut tx = self.pool.begin().await?;
        let short: String = pack.pack.name.trim().chars().take(24).collect();
        let suffix = format!(" ({})", short.trim_end());
        let Merged { done, mut report } =
            merge_rules(&mut tx, campaign, &pack.rules, images, &suffix).await?;

        // Personnages : gardé si la campagne en a déjà un de même nom et de
        // même genre.
        let existing: Vec<(String, String)> =
            sql::query_as("SELECT name, kind FROM characters WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_all(&mut *tx)
                .await?;
        let count = existing.len();
        let mut roles = Vec::new();
        let mut ids = Vec::new();
        let now = now();
        for character in &pack.characters {
            let Some(role) = &character.role else {
                continue;
            };
            let tally = |contents: &mut PackContents| {
                if role.template {
                    contents.templates += 1;
                } else if role.kind.group() == jdr_core::society::KindGroup::Adversaries {
                    contents.adversaries += 1;
                } else {
                    contents.npcs += 1;
                }
            };
            if existing
                .iter()
                .any(|(name, kind)| same(name, &character.name) && kind == role.kind.code())
            {
                tally(&mut report.kept);
                continue;
            }
            if count + ids.len() >= jdr_core::export::IMPORT_MAX_CHARACTERS {
                return refused(format!(
                    "La campagne aurait trop de personnages ({} au plus).",
                    jdr_core::export::IMPORT_MAX_CHARACTERS
                ));
            }
            let portrait = match &character.portrait {
                Some(key) => Some(insert_image(&mut tx, campaign, image_for(images, key)?).await?),
                None => None,
            };
            let id = CharacterId::new();
            sql::query(
                "INSERT INTO characters \
                 (id, campaign_id, name, concept, description, gm_notes, portrait_id, \
                  sheet, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id.to_string())
            .bind(campaign.to_string())
            .bind(&character.name)
            .bind(&character.concept)
            .bind(&character.description)
            .bind(&character.gm_notes)
            .bind(portrait.map(|asset| asset.to_string()))
            .bind(sheet_json(&character.sheet)?)
            .bind(&now)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
            import_sheet(&mut tx, campaign, id, character, Some(&pack.rules), &done).await?;
            if let Some(stall) = &character.stall {
                import_stall(&mut tx, campaign, id, stall, &done, &[]).await?;
            }
            roles.push(Some(role.clone()));
            ids.push(id);
            tally(&mut report.added);
        }
        import_roles(&mut tx, &roles, &ids, &[]).await?;
        // Un objet gardé n'a pas forcément les raretés ou les emplacements de
        // celui du pack.
        settle_inventories(&mut tx, campaign).await?;

        note_applied(&mut tx, campaign, &pack.pack, &now).await?;
        let subject = format!("{} {}", pack.pack.name.trim(), pack.pack.version.trim());
        insert_change(
            &mut tx,
            &NewChange::in_campaign(campaign, gm, ChangeAction::ContentPackApplied, &subject),
            Some(&gm.display_name),
            &now,
        )
        .await?;
        tx.commit().await?;
        Ok(report)
    }

    /// Un pack fait de toutes les règles de la campagne et des personnages
    /// `characters` (PNJ, créatures ou modèles), sans leur lieu.
    pub async fn export_content_pack(
        &self,
        campaign: CampaignId,
        manifest: PackManifest,
        characters: &[CharacterId],
        generator: &str,
    ) -> Result<ContentPack, PackError> {
        let (export, ids) = self.export_campaign_with_ids(campaign, generator).await?;
        let mut chosen = Vec::with_capacity(characters.len());
        for wanted in characters {
            let Some(place) = ids.iter().position(|id| id == wanted) else {
                return refused("Un des personnages choisis n'est pas dans la campagne.".into());
            };
            let mut character = export.characters[place].clone();
            let Some(role) = character.role.as_mut() else {
                return refused(format!(
                    "« {} » est un personnage joueur : un pack ne contient que des PNJ, des \
                     créatures et des modèles.",
                    character.name
                ));
            };
            if role.kind == CharacterKind::Player && !role.template {
                return refused(format!(
                    "« {} » est un personnage joueur : un pack ne contient que des PNJ, des \
                     créatures et des modèles.",
                    character.name
                ));
            }
            role.location = None;
            character.player = None;
            // Les clients d'un marchand ne voyagent pas avec lui.
            for line in character
                .stall
                .iter_mut()
                .flat_map(|stall| &mut stall.stock)
            {
                line.reserved_for = None;
                line.deposit = Default::default();
            }
            chosen.push(character);
        }
        debug_assert_eq!(export.format, EXPORT_FORMAT);
        let pack = ContentPack {
            format: PACK_FORMAT.into(),
            version: PACK_VERSION,
            exported_at: export.exported_at,
            generator: export.generator,
            pack: manifest,
            rules: export
                .rules
                .ok_or_else(|| corrupt("export.rules", "règles absentes"))?,
            characters: chosen,
            images: export.images,
        }
        .without_unused_images();
        Ok(pack)
    }
}
