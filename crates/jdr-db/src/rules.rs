//! Lecture groupée de ce que voient les règles : le catalogue d'une campagne
//! et ce qu'a un personnage.

use jdr_core::rules::{CharacterRecord, RuleBook};
use jdr_core::{CampaignId, Character};

use crate::abilities::{abilities_of, character_abilities_of};
use crate::inventory::{inventory_of, items_of};
use crate::magic::{character_magic_of, schools_of, spells_of};
use crate::rarities::{qualities_of, rarities_of};
use crate::states::{character_states_of, states_of};
use crate::stats::{character_stats_of, stat_sheet_of};
use crate::{Database, DbResult};

impl Database {
    /// Tout ce que les règles de la campagne peuvent désigner.
    pub async fn rule_book(&self, campaign: CampaignId) -> DbResult<RuleBook> {
        let mut conn = self.pool.acquire().await?;
        Ok(RuleBook {
            sheet: stat_sheet_of(&mut conn, campaign).await?,
            abilities: abilities_of(&mut conn, campaign).await?,
            schools: schools_of(&mut conn, campaign).await?,
            spells: spells_of(&mut conn, campaign).await?,
            items: items_of(&mut conn, campaign).await?,
            rarities: rarities_of(&mut conn, campaign).await?,
            qualities: qualities_of(&mut conn, campaign).await?,
            states: states_of(&mut conn, campaign).await?,
        })
    }

    /// Ce qu'a un personnage, effets de l'équipement et des états cumulés.
    pub async fn character_record(
        &self,
        book: &RuleBook,
        character: &Character,
    ) -> DbResult<CharacterRecord> {
        let mut conn = self.pool.acquire().await?;
        let (campaign, id) = (character.campaign_id, character.id);
        let stats = character_stats_of(&mut conn, campaign, id).await?;
        let abilities = character_abilities_of(&mut conn, campaign, id).await?;
        let magic = character_magic_of(&mut conn, campaign, id).await?;
        let states = character_states_of(&mut conn, campaign, id).await?;
        let inventory = inventory_of(&mut conn, campaign, id).await?;
        Ok(CharacterRecord::new(
            book,
            stats,
            abilities,
            magic,
            states,
            character.sheet.level,
            character.sheet.experience,
            &inventory,
        ))
    }
}
