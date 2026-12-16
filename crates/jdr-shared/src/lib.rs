//! Protocole entre le serveur et les interfaces (web, bureau, Android).
//!
//! Tout ce qui transite par l'API HTTP — et, à partir de la phase 7, par
//! WebSocket — est décrit ici, de sorte qu'un changement de protocole casse la
//! compilation des deux côtés au lieu de casser à l'exécution.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use jdr_core::magic::{CharacterMagic, MagicView};
use jdr_core::rules::{ProgressLine, RuleBook};
use jdr_core::states::{CharacterState, StateBadge};
use jdr_core::{
    AbilityDefinition, AbilityId, AbilityLine, Ambiance, AssetId, Campaign, CampaignId,
    CampaignStatus, ChangeEntry, Character, CharacterId, CharacterSheet, DiceRollId, EquipmentSlot,
    EquipmentSlotId, FieldError, GameSession, GameSessionStatus, InventoryLine, ItemDefinition,
    ItemId, JoinPolicy, JournalCategory, JournalEntry, JournalEntryId, JournalStatus,
    JournalVisibility, LogEntryId, MembershipStatus, MusicId, PlayerCounts, RankId, RankScaleId,
    Role, RollVisibility, SheetFields, StatDefinition, StatId, StatLine, StatSheet, User, UserId,
};
use jdr_core::{
    Bond, CharacterDraft, CharacterKind, CharacterRole, EventDecision, Faction, FactionRelation,
    LocationId, PlayerEvent, PlayerSociety, SimulationState, WorldEvent,
};
use jdr_core::{
    Buyback, Currency, CurrencyId, InventoryEntryId, ItemTag, Measure, Purse, Stall, StockId,
};
use jdr_core::{
    FogGrid, FogMask, GameMap, Location, LocationType, MapElement, MapFog, MapLayer, MapTile,
    PlayerLocation,
};
use jdr_core::{ItemQuality, ItemRules, QualityId, Rarity, RarityId};
use jdr_core::{SchoolId, SpellId, StateId};
use jdr_dice::Roll;
use serde::{Deserialize, Serialize};

/// Chemins de l'API, relatifs à la racine du serveur.
pub mod guides;

pub mod routes {
    pub const HEALTH: &str = "/api/health";
    pub const CAMPAIGNS: &str = "/api/campaigns";
    pub const JOIN_LOOKUP: &str = "/api/join/lookup";
    pub const JOIN: &str = "/api/join";
    pub const PLAYER_CAMPAIGNS: &str = "/api/player/campaigns";

    pub const AUTH_ME: &str = "/api/auth/me";
    pub const AUTH_GM_LOCAL: &str = "/api/auth/gm/local";
    pub const AUTH_GM_LOGIN: &str = "/api/auth/gm/login";
    pub const AUTH_GM_PASSWORD: &str = "/api/auth/gm/password";
    pub const AUTH_PLAYER: &str = "/api/auth/player";
    pub const AUTH_NAME: &str = "/api/auth/name";
    pub const AUTH_LOGOUT: &str = "/api/auth/logout";
    pub const AUTH_PLAYER_CODE: &str = "/api/auth/player/code";
    pub const AUTH_PLAYER_RECONNECT: &str = "/api/auth/player/reconnect";

    pub const CAMPAIGN_IMPORT: &str = "/api/campaigns/import";
    /// Bibliothèque des packs de contenu du serveur (règles et
    /// personnages, à ne pas confondre avec les packs de ressources).
    pub const LIBRARY: &str = "/api/library";
    pub const SERVER_HISTORY: &str = "/api/history";
    pub const BACKUPS: &str = "/api/backups";
    pub const NETWORK: &str = "/api/network";
    /// Connexion à distance sans redirection de port (MJ).
    pub const REMOTE: &str = "/api/remote";
    /// Parties à distance rejointes depuis ce poste.
    pub const REMOTE_JOINED: &str = "/api/remote/joined";
    /// Serveurs JDR Tool ouverts par leur adresse depuis ce poste.
    pub const REMOTE_SERVERS: &str = "/api/remote/servers";
    /// Bibliothèque des packs de ressources du serveur (MJ).
    pub const PACKS: &str = "/api/packs";
    /// Relecture du dossier des packs (MJ).
    pub const PACKS_SCAN: &str = "/api/packs/scan";
    /// État du tunnel, servi par l'application du joueur elle-même (sous
    /// `/api`, pour recevoir le cookie de session du joueur).
    pub const TUNNEL_STATUS: &str = "/api/tunnel/status";
    /// Téléchargement des packs d'une campagne par l'application du joueur.
    pub const TUNNEL_SYNC: &str = "/api/tunnel/sync";

    /// Une partie à distance rejointe depuis ce poste.
    pub fn remote_joined(id: impl std::fmt::Display) -> String {
        format!("/api/remote/joined/{id}")
    }

    /// Un serveur enregistré sur ce poste.
    pub fn remote_server(id: impl std::fmt::Display) -> String {
        format!("/api/remote/servers/{id}")
    }

    /// Monnaies, bourses et étals d'une campagne (MJ) ; `rest` : la suite de
    /// l'adresse, vide ou « /currencies »…
    pub fn market(id: impl std::fmt::Display, rest: &str) -> String {
        format!("/api/campaigns/{id}/market{rest}")
    }

    /// Les mêmes, pour un joueur.
    pub fn player_market(id: impl std::fmt::Display, rest: &str) -> String {
        format!("/api/player/campaigns/{id}/market{rest}")
    }

    /// Packs de ressources demandés par une campagne (MJ).
    pub fn campaign_packs(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/packs")
    }

    /// Manifestes des packs d'une campagne, pour un joueur.
    pub fn player_campaign_packs(id: impl std::fmt::Display) -> String {
        format!("/api/player/campaigns/{id}/packs")
    }

    /// Un fichier d'un pack. Le pack et chaque segment du chemin sont encodés
    /// pour l'URL.
    pub fn pack_file(pack: &str, path: &str) -> String {
        let mut url = format!("/api/packs/{}/files", super::encode_segment(pack));
        for segment in path.split('/') {
            url.push('/');
            url.push_str(&super::encode_segment(segment));
        }
        url
    }

    pub fn campaign_export(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/export")
    }

    /// Un pack de contenu de la bibliothèque (`DELETE` le retire).
    pub fn library_pack(id: impl std::fmt::Display) -> String {
        format!("{LIBRARY}/{id}")
    }

    /// Le fichier d'un pack de contenu, à télécharger.
    pub fn library_pack_file(id: impl std::fmt::Display) -> String {
        format!("{LIBRARY}/{id}/file")
    }

    /// `POST` : une nouvelle campagne à partir d'un pack de contenu.
    pub fn library_pack_campaign(id: impl std::fmt::Display) -> String {
        format!("{LIBRARY}/{id}/campaign")
    }

    /// Packs de contenu ajoutés à une campagne (`GET`) ; `POST` en ajoute
    /// un.
    pub fn campaign_content(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/content")
    }

    /// `POST` : un pack de contenu fait des règles et de personnages de la
    /// campagne, ajouté à la bibliothèque.
    pub fn campaign_content_pack(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/content/pack")
    }

    pub fn campaign_history(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/history")
    }

    /// Lancers de dés d'une campagne, côté MJ.
    pub fn campaign_rolls(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/rolls")
    }

    /// Règles de lancer d'une campagne, côté MJ.
    pub fn campaign_dice_rules(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/dice-rules")
    }

    /// Lancers de dés d'une campagne, côté joueur.
    pub fn player_rolls(id: impl std::fmt::Display) -> String {
        format!("/api/player/campaigns/{id}/rolls")
    }

    /// Canal temps réel (WebSocket) d'une campagne, côté MJ.
    pub fn campaign_live(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/live")
    }

    /// Canal temps réel d'une campagne, côté joueur.
    pub fn player_live(id: impl std::fmt::Display) -> String {
        format!("/api/player/campaigns/{id}/live")
    }

    /// Qui est connecté au canal temps réel (MJ seulement).
    pub fn campaign_presence(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/presence")
    }

    pub fn campaign_notifications(id: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{id}/notifications")
    }

    pub fn player_notifications(id: impl std::fmt::Display) -> String {
        format!("/api/player/campaigns/{id}/notifications")
    }

    /// Règles de lancer d'une campagne, côté joueur.
    pub fn player_dice_rules(id: impl std::fmt::Display) -> String {
        format!("/api/player/campaigns/{id}/dice-rules")
    }

    pub fn backup(name: &str) -> String {
        format!("/api/backups/{name}")
    }

    pub fn backup_file(name: &str) -> String {
        format!("/api/backups/{name}/file")
    }

    pub fn backup_restore(name: &str) -> String {
        format!("/api/backups/{name}/restore")
    }

    /// Ajoute à une adresse d'historique la page qui suit l'entrée `before`.
    pub fn history_page(path: &str, before: Option<impl std::fmt::Display>) -> String {
        match before {
            Some(before) => format!("{path}?before={before}"),
            None => path.to_owned(),
        }
    }

    pub fn campaign(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}")
    }

    pub fn campaign_access(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/access")
    }

    pub fn campaign_access_code(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/access-code")
    }

    pub fn campaign_members(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/members")
    }

    pub fn campaign_member(id: impl std::fmt::Display, user: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/members/{user}")
    }

    pub fn campaign_member_code(
        id: impl std::fmt::Display,
        user: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/members/{user}/code")
    }

    pub fn player_campaign(id: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}")
    }

    pub fn player_campaign_leave(id: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/leave")
    }

    /// Musique d'ambiance diffusée par la campagne, côté MJ : lecture et
    /// choix (`GET`, `PUT`). Les joueurs la reçoivent dans la vue de la
    /// campagne.
    pub fn campaign_ambiance(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/ambiance")
    }

    /// Musiques d'une campagne, côté MJ : liste (`GET`) et envoi d'un
    /// fichier (`POST`, le fichier tel quel en corps, son titre en
    /// paramètre `title`).
    pub fn campaign_music(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/music")
    }

    /// Une musique d'une campagne, côté MJ : nouveau titre (`PUT`), retrait
    /// (`DELETE`).
    pub fn campaign_music_track(
        campaign: impl std::fmt::Display,
        music: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{campaign}/music/{music}")
    }

    /// Le fichier d'une musique : au MJ de la campagne, et aux joueurs
    /// acceptés tant qu'elle est diffusée. Requêtes `Range` acceptées.
    pub fn music_file(id: impl std::fmt::Display) -> String {
        format!("/api/music/{id}")
    }

    /// Journal de la campagne, côté MJ : lecture et publication (`GET`,
    /// `POST`).
    pub fn campaign_journal(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/journal")
    }

    /// Une publication du MJ : modification et retrait (`PUT`, `DELETE`).
    pub fn campaign_journal_entry(
        id: impl std::fmt::Display,
        entry: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/journal/{entry}")
    }

    /// Journal de la campagne, côté joueur : lecture et écriture (`GET`,
    /// `POST`).
    pub fn player_journal(id: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/journal")
    }

    /// Une note du joueur : modification et suppression (`PUT`, `DELETE`).
    pub fn player_journal_entry(
        id: impl std::fmt::Display,
        entry: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/journal/{entry}")
    }

    /// Une image importée, servie à qui a le droit de la voir.
    pub fn asset(id: impl std::fmt::Display) -> String {
        format!("/api/assets/{id}")
    }

    pub fn campaign_illustration(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/illustration")
    }

    pub fn campaign_sessions(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/sessions")
    }

    pub fn campaign_session(id: impl std::fmt::Display, session: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/sessions/{session}")
    }

    pub fn campaign_session_status(
        id: impl std::fmt::Display,
        session: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/sessions/{session}/status")
    }

    pub fn campaign_characters(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/characters")
    }

    pub fn campaign_character(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}")
    }

    pub fn campaign_character_owner(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/owner")
    }

    pub fn campaign_character_transfer(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/transfer")
    }

    /// Statistiques de la campagne : lecture et remplacement (`GET`, `PUT`).
    pub fn campaign_stats(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/stats")
    }

    /// Création d'une échelle de rangs (`POST`).
    pub fn campaign_rank_scales(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/rank-scales")
    }

    /// Une échelle de rangs (`PUT`, `DELETE`).
    pub fn campaign_rank_scale(
        id: impl std::fmt::Display,
        scale: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/rank-scales/{scale}")
    }

    /// Rangs d'un personnage (`GET`, `PUT`).
    pub fn campaign_character_stats(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/stats")
    }

    /// Catalogue des compétences et capacités (`GET`, `POST`).
    pub fn campaign_abilities(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/abilities")
    }

    /// Une compétence ou capacité du catalogue (`PUT`, `DELETE`).
    pub fn campaign_ability(id: impl std::fmt::Display, ability: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/abilities/{ability}")
    }

    /// Compétences et capacités d'un personnage, vues par le MJ (`GET`, `PUT`).
    pub fn campaign_character_abilities(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/abilities")
    }

    /// Catalogue d'objets (`GET`, `POST`).
    pub fn campaign_items(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/items")
    }

    /// Un objet du catalogue (`PUT`, `DELETE`).
    pub fn campaign_item(id: impl std::fmt::Display, item: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/items/{item}")
    }

    /// Illustration d'un objet (`PUT` avec l'image, `DELETE`).
    /// Règles de la campagne : magie, états, et ce qu'ils désignent (MJ).
    pub fn campaign_magic(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/magic")
    }

    pub fn campaign_schools(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/magic/schools")
    }

    /// Ajoute les écoles de départ à une campagne qui n'en a pas.
    pub fn campaign_schools_seed(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/magic/schools/seed")
    }

    pub fn campaign_school(id: impl std::fmt::Display, school: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/magic/schools/{school}")
    }

    pub fn campaign_school_image(
        id: impl std::fmt::Display,
        school: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/magic/schools/{school}/image")
    }

    pub fn campaign_spells(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/magic/spells")
    }

    pub fn campaign_spell(id: impl std::fmt::Display, spell: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/magic/spells/{spell}")
    }

    pub fn campaign_states(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/states")
    }

    /// Ajoute les états de départ à une campagne qui n'en a pas.
    pub fn campaign_states_seed(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/states/seed")
    }

    pub fn campaign_state(id: impl std::fmt::Display, state: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/states/{state}")
    }

    /// Magie, états et progression d'un personnage (MJ).
    pub fn campaign_character_rules(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/rules")
    }

    pub fn campaign_character_magic(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/magic")
    }

    pub fn campaign_character_states(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/states")
    }

    /// Le MJ lance le jet d'un sort pour un personnage.
    pub fn campaign_spell_cast(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
        spell: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/spells/{spell}/cast")
    }

    /// Le joueur lance le jet d'un sort de son personnage.
    pub fn player_spell_cast(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
        spell: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}/spells/{spell}/cast")
    }

    pub fn campaign_item_image(id: impl std::fmt::Display, item: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/items/{item}/image")
    }

    /// Donner un objet à un personnage (`POST`).
    pub fn campaign_item_give(id: impl std::fmt::Display, item: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/items/{item}/give")
    }

    /// Emplacements d'équipement de la campagne (`PUT`).
    pub fn campaign_equipment_slots(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/equipment-slots")
    }

    /// Raretés des objets de la campagne (`PUT`).
    pub fn campaign_rarities(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/rarities")
    }

    /// Qualités d'exemplaire de la campagne (`PUT`).
    pub fn campaign_item_qualities(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/item-qualities")
    }

    /// Inventaire d'un personnage, vu par le MJ (`GET`, `PUT`).
    pub fn campaign_character_inventory(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/inventory")
    }

    /// Inventaire rangé par le joueur (`PUT`).
    pub fn player_character_inventory(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}/inventory")
    }

    /// Le joueur dépense une charge d'un objet de son inventaire (`POST`).
    pub fn player_inventory_use(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
        entry: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}/inventory/{entry}/use")
    }

    /// Compétences et capacités choisies par le joueur (`PUT`).
    pub fn player_character_abilities(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}/abilities")
    }

    pub fn campaign_character_portrait(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/portrait")
    }

    pub fn player_character(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}")
    }

    pub fn player_character_claim(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}/claim")
    }

    pub fn player_character_release(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}/release")
    }

    pub fn player_character_portrait(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/characters/{character}/portrait")
    }

    /// Univers d'une campagne (types, lieux, cartes), côté MJ.
    pub fn campaign_world(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/world")
    }

    pub fn campaign_location_types(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/location-types")
    }

    pub fn campaign_locations(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/locations")
    }

    pub fn campaign_location(
        id: impl std::fmt::Display,
        location: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/locations/{location}")
    }

    /// Place d'un lieu dans l'arbre (parent et rang).
    pub fn campaign_location_place(
        id: impl std::fmt::Display,
        location: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/locations/{location}/place")
    }

    pub fn campaign_location_image(
        id: impl std::fmt::Display,
        location: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/locations/{location}/image")
    }

    pub fn campaign_maps(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/maps")
    }

    pub fn campaign_map(id: impl std::fmt::Display, map: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}")
    }

    /// Fond d'une carte : `POST` commence un envoi, `DELETE` le retire.
    pub fn campaign_map_background(
        id: impl std::fmt::Display,
        map: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}/background")
    }

    /// Fin de l'envoi du fond.
    pub fn campaign_map_background_finish(
        id: impl std::fmt::Display,
        map: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}/background/finish")
    }

    /// Une tuile du fond en cours d'envoi.
    pub fn campaign_map_tile(
        id: impl std::fmt::Display,
        map: impl std::fmt::Display,
        level: u8,
        x: u32,
        y: u32,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}/tiles/{level}/{x}/{y}")
    }

    pub fn campaign_map_layers(id: impl std::fmt::Display, map: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}/layers")
    }

    pub fn campaign_map_elements(
        id: impl std::fmt::Display,
        map: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}/elements")
    }

    pub fn campaign_map_element(
        id: impl std::fmt::Display,
        map: impl std::fmt::Display,
        element: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}/elements/{element}")
    }

    pub fn campaign_map_fog(id: impl std::fmt::Display, map: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/maps/{map}/fog")
    }

    /// Univers d'une campagne, côté joueur : ce qui lui est révélé.
    pub fn player_world(id: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/world")
    }

    pub fn player_map(id: impl std::fmt::Display, map: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/maps/{map}")
    }

    pub fn campaign_character_role(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/role")
    }

    pub fn campaign_character_copies(
        id: impl std::fmt::Display,
        character: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/characters/{character}/copies")
    }

    pub fn campaign_society(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/society")
    }

    pub fn campaign_factions(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/factions")
    }

    pub fn campaign_faction(id: impl std::fmt::Display, faction: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/factions/{faction}")
    }

    pub fn campaign_faction_emblem(
        id: impl std::fmt::Display,
        faction: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/factions/{faction}/emblem")
    }

    pub fn campaign_faction_relations(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/faction-relations")
    }

    pub fn campaign_bonds(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/bonds")
    }

    pub fn campaign_bond(id: impl std::fmt::Display, bond: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/bonds/{bond}")
    }

    pub fn campaign_events(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/events")
    }

    pub fn campaign_event(id: impl std::fmt::Display, event: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/events/{event}")
    }

    pub fn campaign_event_decision(
        id: impl std::fmt::Display,
        event: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/events/{event}/decision")
    }

    pub fn campaign_simulation(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/simulation")
    }

    pub fn campaign_simulation_tick(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/simulation/tick")
    }

    pub fn player_society(id: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/society")
    }
}

/// Réponse de `GET /api/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub name: String,
    pub version: String,
}

/// Catégorie d'erreur renvoyée par l'API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// La requête est mal formée (JSON invalide, identifiant illisible…).
    BadRequest,
    /// Les données sont bien formées mais refusées par les règles métier.
    Validation,
    /// La ressource demandée n'existe pas.
    NotFound,
    /// Il faut être connecté (en tant que MJ ou joueur, selon la route).
    Unauthorized,
    /// L'opération n'est pas permise.
    Forbidden,
    /// L'opération contredit l'état actuel (séance déjà ouverte…).
    Conflict,
    /// Trop de tentatives : il faut patienter.
    TooManyRequests,
    /// Erreur interne du serveur.
    Internal,
}

/// Corps de toute réponse d'erreur de l'API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    /// Message destiné à l'utilisateur.
    pub message: String,
    /// Détail par champ pour les erreurs de validation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
}

/// Corps de `POST /api/join/lookup` (le joueur vérifie le code reçu du MJ) et
/// de `POST /api/join` (il demande à rejoindre la campagne).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinLookupRequest {
    pub code: String,
}

/// Ce qu'un joueur a le droit de voir d'une campagne avant de l'avoir rejointe.
///
/// Type volontairement distinct de `jdr_core::Campaign` : ajouter un champ à la
/// campagne ne l'expose pas aux joueurs par accident. La description n'y figure
/// pas : elle peut contenir des notes de préparation du MJ ; seule la
/// présentation destinée aux joueurs est montrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignPublicSummary {
    pub name: String,
    pub universe: String,
    pub status: CampaignStatus,
    pub public_description: String,
    pub gm_name: String,
    pub join_policy: JoinPolicy,
    /// Où en est le joueur de ce navigateur avec cette campagne, s'il l'a déjà
    /// demandée.
    pub membership: Option<MembershipStatus>,
}

/// Une campagne vue depuis l'espace d'un joueur.
///
/// Construite champ par champ par le serveur : les notes du MJ (sur la
/// campagne comme sur les personnages) et le code d'accès n'y figurent jamais.
/// Les détails (séances, personnages, groupe) ne sont remplis que pour un
/// joueur accepté, sur la page de la campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerCampaignView {
    pub id: CampaignId,
    pub name: String,
    pub universe: String,
    pub status: CampaignStatus,
    pub public_description: String,
    pub gm_name: String,
    pub membership: MembershipStatus,
    pub illustration: Option<AssetId>,
    /// Séance commencée (en cours ou en pause).
    pub live_session: Option<SessionSummary>,
    /// Prochaine séance prévue.
    pub next_session: Option<SessionSummary>,
    /// Les personnages confiés à ce joueur.
    pub my_characters: Vec<OwnCharacter>,
    /// Les joueurs acceptés et leurs personnages, si le MJ permet de les voir ;
    /// `None` sinon.
    pub party: Option<Vec<PartyMember>>,
    /// Les personnages libres parmi lesquels choisir, si le MJ le permet et que
    /// le joueur n'en a pas encore ; `None` sinon.
    pub available_characters: Option<Vec<CharacterCard>>,
    /// Le joueur peut choisir un personnage libre, et rendre le sien.
    pub can_choose_characters: bool,
    /// Le joueur peut modifier ses personnages (au moins un champ).
    pub can_edit_characters: bool,
    /// Les champs de la fiche qu'il peut modifier.
    #[serde(default)]
    pub editable_fields: SheetFields,
    /// Les compétences et capacités qu'il peut prendre lui-même, si le MJ lui
    /// ouvre ce champ.
    #[serde(default)]
    pub ability_choices: Vec<AbilityLine>,
    /// Les emplacements d'équipement de la campagne.
    #[serde(default)]
    pub equipment_slots: Vec<EquipmentSlot>,
    /// La musique d'ambiance que diffuse le MJ.
    #[serde(default)]
    pub ambiance: Option<Ambiance>,
}

impl PlayerCampaignView {
    /// Toutes les images que cette vue montre : ce sont exactement celles que
    /// le joueur a le droit de télécharger.
    pub fn images(&self) -> Vec<AssetId> {
        let cards = self
            .party
            .iter()
            .flatten()
            .flat_map(|member| &member.characters)
            .chain(self.available_characters.iter().flatten())
            .filter_map(|card| card.portrait);
        let items = self
            .my_characters
            .iter()
            .flat_map(|c| &c.inventory)
            .filter_map(|line| line.item.image);
        let schools = self
            .my_characters
            .iter()
            .flat_map(|c| &c.magic.schools)
            .filter_map(|school| school.image);
        self.illustration
            .into_iter()
            .chain(self.my_characters.iter().filter_map(|c| c.portrait))
            .chain(cards)
            .chain(items)
            .chain(schools)
            .collect()
    }
}

/// Une séance, vue par un joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub number: u32,
    pub title: String,
    pub status: GameSessionStatus,
    pub scheduled_for: Option<DateTime<Utc>>,
    pub opened_at: Option<DateTime<Utc>>,
}

impl From<GameSession> for SessionSummary {
    fn from(session: GameSession) -> Self {
        Self {
            number: session.number,
            title: session.title,
            status: session.status,
            scheduled_for: session.scheduled_for,
            opened_at: session.opened_at,
        }
    }
}

/// Un personnage vu par un autre joueur que le sien : son nom, son concept,
/// son portrait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterCard {
    pub id: CharacterId,
    pub name: String,
    pub concept: String,
    pub portrait: Option<AssetId>,
}

impl From<&Character> for CharacterCard {
    fn from(character: &Character) -> Self {
        Self {
            id: character.id,
            name: character.name.clone(),
            concept: character.concept.clone(),
            portrait: character.portrait,
        }
    }
}

/// Un personnage vu par le joueur à qui il est confié (sans les notes du MJ).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnCharacter {
    pub id: CharacterId,
    pub name: String,
    pub concept: String,
    pub description: String,
    pub portrait: Option<AssetId>,
    /// Identité détaillée, progression, état.
    #[serde(default)]
    pub sheet: CharacterSheet,
    /// Ses statistiques : le rang de chacune, jamais les valeurs internes.
    #[serde(default)]
    pub stats: Vec<StatLine>,
    /// Ses compétences et capacités, avec leur maîtrise.
    #[serde(default)]
    pub abilities: Vec<AbilityLine>,
    /// Celles que lui confère son équipement, sans qu'il les ait en propre.
    #[serde(default)]
    pub granted_abilities: Vec<AbilityLine>,
    /// Son inventaire, dans son ordre, avec les objets équipés.
    #[serde(default)]
    pub inventory: Vec<InventoryLine>,
    /// Ses écoles de magie et ses sorts, avec ce qu'il peut lancer.
    #[serde(default)]
    pub magic: MagicView,
    /// Les états qui l'affectent.
    #[serde(default)]
    pub states: Vec<StateBadge>,
}

impl From<Character> for OwnCharacter {
    /// Sans les statistiques, que le serveur ajoute.
    fn from(character: Character) -> Self {
        Self {
            id: character.id,
            name: character.name,
            concept: character.concept,
            description: character.description,
            portrait: character.portrait,
            sheet: character.sheet,
            stats: Vec::new(),
            abilities: Vec::new(),
            granted_abilities: Vec::new(),
            inventory: Vec::new(),
            magic: MagicView::default(),
            states: Vec::new(),
        }
    }
}

/// Statistiques d'une campagne vues par son MJ, avec, pour prévenir avant une
/// suppression, le nombre de personnages qui ont chaque rang et qui sont
/// évalués pour chaque statistique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatSheetView {
    #[serde(flatten)]
    pub sheet: StatSheet,
    #[serde(default)]
    pub rank_usage: HashMap<RankId, u32>,
    #[serde(default)]
    pub stat_usage: HashMap<StatId, u32>,
    /// Compétences et capacités dont la maîtrise se lit dans chaque échelle.
    #[serde(default)]
    pub ability_scale_usage: HashMap<RankScaleId, u32>,
}

/// Les règles de la campagne vues par le MJ (statistiques, compétences,
/// écoles, sorts, objets, états), avec le nombre de personnages qui
/// pratiquent chaque école, connaissent chaque sort, portent chaque état.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagicCatalogView {
    pub book: RuleBook,
    #[serde(default)]
    pub school_usage: HashMap<SchoolId, u32>,
    #[serde(default)]
    pub spell_usage: HashMap<SpellId, u32>,
    #[serde(default)]
    pub state_usage: HashMap<StateId, u32>,
}

/// Magie, états et progression d'un personnage, vus par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CharacterRulesView {
    pub magic: CharacterMagic,
    pub states: Vec<CharacterState>,
    /// Ce qu'il peut faire de ses sorts, et le jet de chacun.
    pub view: MagicView,
    /// Les rangs suivants qui ont une condition, remplie ou non.
    pub progress: Vec<ProgressLine>,
}

/// Lancer d'un sort : à qui le jet est montré.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpellCast {
    #[serde(default)]
    pub visibility: RollVisibility,
}

/// Catalogue des compétences et capacités, vu par le MJ, avec le nombre de
/// personnages qui possèdent chacune.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityCatalogView {
    pub abilities: Vec<AbilityDefinition>,
    #[serde(default)]
    pub usage: HashMap<AbilityId, u32>,
}

/// Catalogue d'objets et emplacements d'équipement, vus par le MJ, avec ce
/// qu'il faut pour décrire leurs effets (statistiques, capacités) et le
/// nombre de personnages qui possèdent chaque objet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemCatalogView {
    pub items: Vec<ItemDefinition>,
    /// Raretés de la campagne, de la plus courante à la plus rare.
    #[serde(default)]
    pub rarities: Vec<Rarity>,
    /// Qualités qu'un exemplaire peut avoir.
    #[serde(default)]
    pub qualities: Vec<ItemQuality>,
    /// Personnages qui ont au moins un exemplaire de chaque qualité.
    #[serde(default)]
    pub quality_usage: HashMap<QualityId, u32>,
    pub slots: Vec<EquipmentSlot>,
    #[serde(default)]
    pub usage: HashMap<ItemId, u32>,
    /// Objets équipés à chaque emplacement, tous personnages confondus.
    #[serde(default)]
    pub slot_usage: HashMap<EquipmentSlotId, u32>,
    #[serde(default)]
    pub stats: Vec<StatDefinition>,
    #[serde(default)]
    pub abilities: Vec<AbilityDefinition>,
    /// La campagne tient des valeurs internes (système hybride) : les effets
    /// des objets peuvent en ajouter.
    #[serde(default)]
    pub internal_values: bool,
}

impl ItemCatalogView {
    /// Les objets, avec ce qui dit ce que vaut chaque exemplaire.
    pub fn rules(&self) -> ItemRules<'_> {
        ItemRules {
            items: &self.items,
            rarities: &self.rarities,
            qualities: &self.qualities,
        }
    }
}

/// Donner des exemplaires d'un objet à un personnage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GiveItem {
    pub character: CharacterId,
    pub quantity: u32,
    /// Rareté de ces exemplaires ; `None` : celle de l'objet.
    #[serde(default)]
    pub rarity: Option<RarityId>,
    #[serde(default)]
    pub quality: Option<QualityId>,
}

/// Commerce d'une campagne, vu par son MJ : `GET /api/campaigns/{id}/market`
/// et réponse de toutes ses modifications.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MarketView {
    pub currencies: Vec<Currency>,
    /// Personnages qui ont des pièces de chaque monnaie.
    #[serde(default)]
    pub currency_usage: HashMap<CurrencyId, u32>,
    /// Bourses ; un personnage absent n'a pas de pièces.
    #[serde(default)]
    pub purses: HashMap<CharacterId, Purse>,
    #[serde(default)]
    pub stalls: Vec<Stall>,
}

/// Commerce vu par un joueur : sa bourse, et les étals ouverts des PNJ qu'il
/// connaît. `GET /api/player/campaigns/{id}/market`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlayerMarket {
    pub currencies: Vec<Currency>,
    /// Les bourses de ses personnages.
    #[serde(default)]
    pub purses: HashMap<CharacterId, Purse>,
    #[serde(default)]
    pub stalls: Vec<StallView>,
}

impl PlayerMarket {
    /// Toutes les images que montrent les étals.
    pub fn images(&self) -> impl Iterator<Item = AssetId> + '_ {
        self.stalls
            .iter()
            .flat_map(|stall| &stall.lines)
            .filter_map(|line| line.item.image)
    }
}

/// Un étal tel que le voit un joueur : ni catalogue, ni réglages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallView {
    pub merchant: CharacterId,
    pub name: String,
    #[serde(default)]
    pub concept: String,
    #[serde(default)]
    pub portrait: Option<AssetId>,
    pub lines: Vec<StallLineView>,
    /// Ce que le marchand rachète ; `None` : rien.
    #[serde(default)]
    pub buyback: Option<Buyback>,
    /// Les joueurs peuvent réserver un objet.
    #[serde(default)]
    pub reserves: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallLineView {
    pub id: StockId,
    /// L'objet tel que sont ces exemplaires.
    pub item: ItemDefinition,
    #[serde(default)]
    pub rarity: Option<ItemTag>,
    #[serde(default)]
    pub quality: Option<ItemTag>,
    /// Ce que fait l'objet équipé, en clair.
    #[serde(default)]
    pub effects: Vec<String>,
    pub quantity: u32,
    /// Prix d'un exemplaire.
    pub price: Measure,
    /// Acompte à verser pour en réserver un.
    #[serde(default)]
    pub deposit: Measure,
    #[serde(default)]
    pub hold: StallHold,
}

/// À qui un exemplaire est réservé, aux yeux d'un joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StallHold {
    /// En vente.
    #[default]
    Free,
    /// Pour un de ses personnages, qui a versé cet acompte.
    Mine {
        character: CharacterId,
        deposit: Measure,
    },
    /// Pour quelqu'un d'autre.
    Other,
}

/// Donner des pièces à des personnages : la même somme à chacun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GiveCoins {
    pub characters: Vec<CharacterId>,
    pub coins: Purse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockQuantity {
    pub quantity: u32,
}

/// Acheter des exemplaires d'un lot. `seen` : la somme que montrait
/// l'interface ; si elle a changé, le serveur refuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuyItem {
    pub character: CharacterId,
    pub line: StockId,
    pub quantity: u32,
    #[serde(default)]
    pub seen: Option<Measure>,
}

/// Vendre à un marchand des exemplaires portés par un personnage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SellItem {
    pub character: CharacterId,
    pub entry: InventoryEntryId,
    pub quantity: u32,
    #[serde(default)]
    pub seen: Option<Measure>,
}

/// Faire mettre de côté un exemplaire d'un lot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReserveItem {
    pub character: CharacterId,
    pub line: StockId,
    /// Sans acompte : le MJ seul peut l'offrir.
    #[serde(default)]
    pub free: bool,
    #[serde(default)]
    pub seen: Option<Measure>,
}

/// Lever une réservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseItem {
    pub line: StockId,
}

/// Un joueur du groupe et ses personnages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyMember {
    pub name: String,
    pub characters: Vec<CharacterCard>,
}

/// Un personnage dans la liste du MJ, avec le nom du joueur à qui il est confié.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmCharacter {
    #[serde(flatten)]
    pub character: Character,
    pub owner_name: Option<String>,
}

/// Corps de `POST /api/campaigns/{id}/sessions/{session}/status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStatusChange {
    pub status: GameSessionStatus,
}

/// Corps de `PUT /api/campaigns/{id}/characters/{character}/owner` : le
/// joueur à qui confier le personnage, ou `null` pour le reprendre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterOwnerChange {
    pub owner: Option<UserId>,
}

/// Corps de `POST /api/campaigns/{id}/characters/{character}/transfer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterTransfer {
    /// Campagne d'arrivée, du même MJ.
    pub campaign: CampaignId,
}

/// Une campagne dans la liste du MJ, avec le nombre de ses joueurs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmCampaignSummary {
    #[serde(flatten)]
    pub campaign: Campaign,
    pub players: PlayerCounts,
}

/// Corps de `PUT /api/campaigns/{id}/members/{user}` : décision du MJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberDecision {
    pub status: MembershipStatus,
}

/// Code de reconnexion à usage unique, qui permet à un joueur de retrouver son
/// identité sur un autre appareil.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginCode {
    /// Code à saisir, sous sa forme affichée (`ABCD-EFGH`).
    pub code: String,
    pub expires_at: DateTime<Utc>,
}

/// Corps de `POST /api/auth/player/reconnect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconnectRequest {
    pub code: String,
}

/// Corps vide (`{}`) des requêtes d'action sans paramètre.
///
/// Toute écriture exige un corps JSON : un formulaire d'un autre site ne peut
/// pas en envoyer sans l'accord du serveur, ce qui ferme la porte aux requêtes
/// forgées depuis une page malveillante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Empty {}

/// Réponse de `GET /api/auth/me` : qui est connecté depuis ce navigateur.
///
/// Un même navigateur peut porter les deux identités à la fois (le MJ qui
/// teste sa campagne côté joueur) ; elles restent indépendantes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub gm: Option<User>,
    pub player: Option<User>,
    /// Vrai si ce navigateur peut ouvrir la session du MJ sans mot de passe,
    /// parce qu'il tourne sur la machine même qui exécute le serveur.
    pub local_gm_login: bool,
    /// Vrai si le MJ a défini un mot de passe (connexion depuis un autre appareil).
    pub gm_password_set: bool,
}

/// Corps de `POST /api/auth/gm/login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmLoginRequest {
    pub password: String,
}

/// Corps de `PUT /api/auth/gm/password`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmPasswordChange {
    /// Mot de passe actuel, exigé s'il en existe un.
    #[serde(default)]
    pub current_password: String,
    pub new_password: String,
}

/// Corps de `DELETE /api/auth/gm/password`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmPasswordRemoval {
    pub current_password: String,
}

/// Corps de `POST /api/auth/player` (création d'une identité de joueur) et de
/// `PUT /api/auth/name` (changement de nom).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayNameRequest {
    pub display_name: String,
    /// Identité visée par un changement de nom ; ignoré à la création.
    #[serde(default = "player_role")]
    pub role: Role,
}

fn player_role() -> Role {
    Role::Player
}

/// Corps de `POST /api/auth/logout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoutRequest {
    pub role: Role,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_error_omits_empty_field_list() {
        let error = ApiError {
            code: ErrorCode::NotFound,
            message: "Campagne introuvable.".into(),
            fields: vec![],
        };
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"code":"not_found","message":"Campagne introuvable."}"#
        );
        assert_eq!(
            serde_json::from_str::<ApiError>(
                r#"{"code":"not_found","message":"Campagne introuvable."}"#
            )
            .unwrap(),
            error
        );
    }
}

/// Nombre d'entrées d'historique par page.
pub const HISTORY_PAGE_SIZE: u32 = 50;

/// Lancers de dés par page.
pub const DICE_ROLLS_PAGE_SIZE: u32 = 30;

/// Une entrée de journal, telle que la voit qui la lit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntryView {
    pub id: JournalEntryId,
    /// Journal où elle figure ; `None` : celui de toute la table.
    pub character: Option<CharacterId>,
    pub character_name: Option<String>,
    pub author_name: String,
    pub by_game_master: bool,
    pub category: JournalCategory,
    pub title: String,
    pub body: String,
    pub visibility: JournalVisibility,
    pub status: JournalStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Qui la lit peut la modifier.
    pub editable: bool,
    /// Qui la lit peut la retirer.
    pub removable: bool,
}

impl JournalEntryView {
    pub fn of(entry: JournalEntry, editable: bool, removable: bool) -> Self {
        Self {
            id: entry.id,
            character: entry.character,
            character_name: entry.character_name,
            author_name: entry.author_name,
            by_game_master: entry.by_game_master,
            category: entry.category,
            title: entry.title,
            body: entry.body,
            visibility: entry.visibility,
            status: entry.status,
            created_at: entry.created_at,
            updated_at: entry.updated_at,
            editable,
            removable,
        }
    }
}

/// Personnage dans le journal duquel on peut écrire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalRecipient {
    pub id: CharacterId,
    pub name: String,
}

/// Choix du MJ : la musique de la campagne à diffuser (depuis le début, même
/// si c'était déjà elle), ou `None` pour couper la musique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmbianceChange {
    pub music: Option<MusicId>,
}

/// Nouveau titre d'une musique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicRename {
    pub title: String,
}

/// Le journal d'une campagne, tel que le lit le MJ ou un joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalView {
    /// Du plus récent au plus ancien.
    pub entries: Vec<JournalEntryView>,
    /// Journaux où le lecteur écrit : ceux de tous les personnages pour le
    /// MJ (et celui de la table), ceux de ses personnages pour un joueur.
    pub recipients: Vec<JournalRecipient>,
}

/// Un lancer de dés, tel que le voit qui consulte la table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiceRollView {
    pub id: DiceRollId,
    pub roller_name: String,
    pub by_gm: bool,
    /// Lancé par qui consulte.
    pub mine: bool,
    pub character_name: Option<String>,
    pub label: String,
    pub visibility: RollVisibility,
    pub roll: Roll,
    pub created_at: DateTime<Utc>,
}

/// Une page de lancers, du plus récent au plus ancien.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiceRollPage {
    pub rolls: Vec<DiceRollView>,
    /// D'autres lancers, plus anciens, existent.
    pub more: bool,
}

/// Paramètres d'une page de lancers (`?before=<id>`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct DiceRollQuery {
    #[serde(default)]
    pub before: Option<DiceRollId>,
}

/// Une page d'historique, de la plus récente à la plus ancienne entrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub entries: Vec<ChangeEntry>,
    /// D'autres entrées, plus anciennes, existent.
    pub more: bool,
}

/// Paramètres d'une page d'historique (`?before=<id>`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct HistoryQuery {
    #[serde(default)]
    pub before: Option<LogEntryId>,
}

/// Origine d'une sauvegarde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupKind {
    /// Faite par le serveur, selon sa propre règle.
    Automatic,
    /// Demandée par le MJ.
    Manual,
    /// Faite juste avant une restauration, pour pouvoir l'annuler.
    BeforeRestore,
    /// Faite au démarrage d'une nouvelle version du programme, juste avant la
    /// mise à jour du schéma de la base, pour pouvoir revenir en arrière.
    BeforeUpgrade,
}

impl BackupKind {
    pub const ALL: [Self; 4] = [
        Self::Automatic,
        Self::Manual,
        Self::BeforeRestore,
        Self::BeforeUpgrade,
    ];

    /// Code écrit dans le nom du fichier.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Automatic => "auto",
            Self::Manual => "manuelle",
            Self::BeforeRestore => "avant-restauration",
            Self::BeforeUpgrade => "avant-mise-a-jour",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatique",
            Self::Manual => "Manuelle",
            Self::BeforeRestore => "Avant restauration",
            Self::BeforeUpgrade => "Avant mise à jour",
        }
    }
}

/// Une sauvegarde de la base, telle que le MJ la voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    /// Nom du fichier, qui l'identifie.
    pub name: String,
    pub kind: BackupKind,
    pub created_at: DateTime<Utc>,
    pub byte_size: u64,
}

/// Sauvegardes du serveur et règle des sauvegardes automatiques.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupOverview {
    /// De la plus récente à la plus ancienne.
    pub backups: Vec<BackupInfo>,
    /// Dossier où elles sont rangées, sur la machine du serveur.
    pub folder: String,
    /// Écart minimal entre deux sauvegardes automatiques, en heures.
    pub automatic_every_hours: u32,
    /// Nombre de sauvegardes automatiques gardées.
    pub automatic_kept: u32,
}

/// Port proposé pour partager sur le réseau local un serveur qui n'écoute que
/// sur sa machine (application de bureau).
pub const NETWORK_DEFAULT_PORT: u16 = 17879;
/// Ports qu'il est possible de choisir pour le partage (au-dessous, ils sont
/// réservés au système).
pub const NETWORK_PORT_MIN: u16 = 1024;

/// Comment les autres appareils peuvent joindre le serveur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    /// Seulement depuis la machine du serveur.
    Local,
    /// Partagé sur le réseau par une seconde écoute, que le MJ ouvre ou ferme.
    Shared,
    /// Le serveur écoute déjà sur le réseau (`jdr-server --bind 0.0.0.0:…`) :
    /// il n'y a rien à régler.
    Exposed,
}

/// Nature d'une adresse où le serveur est joignable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressKind {
    /// Réseau local (box, Wi-Fi) : l'adresse à donner aux joueurs présents.
    Local,
    /// Réseau privé virtuel (Hamachi, ZeroTier, Tailscale) : pour des joueurs
    /// à distance qui l'ont rejoint aussi.
    Vpn,
    /// Autre carte (machines virtuelles, adresse publique…).
    Other,
}

/// Adresse à laquelle les joueurs peuvent joindre le serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkAddress {
    /// Adresse complète, à ouvrir dans un navigateur : `http://192.168.1.20:17879`.
    pub url: String,
    /// Nom de la carte réseau, tel que le système le donne.
    pub interface: String,
    pub kind: AddressKind,
    /// Libellé : « Réseau local », « Hamachi », « Machine virtuelle »…
    pub label: String,
}

/// État du partage du serveur sur le réseau.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkStatus {
    pub mode: NetworkMode,
    /// Port du partage (choisi par le MJ), ou de l'écoute en mode `Exposed`.
    pub port: u16,
    /// Adresses où le serveur est joignable ; vide en mode `Local`. Les
    /// adresses de réseau local d'abord.
    pub addresses: Vec<NetworkAddress>,
    /// Le partage est demandé mais n'a pas pu s'ouvrir (port déjà pris…).
    pub problem: Option<String>,
}

/// Ouverture ou fermeture du partage sur le réseau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkUpdate {
    pub enabled: bool,
    pub port: u16,
}

/// L'univers d'une campagne, vu par le MJ : types de lieux, arbre des lieux
/// (dans l'ordre de l'arbre) et cartes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldView {
    pub types: Vec<LocationType>,
    pub locations: Vec<Location>,
    pub maps: Vec<GameMap>,
}

/// Un joueur accepté, à qui le MJ peut révéler une partie de carte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerName {
    pub id: UserId,
    pub name: String,
}

/// Une carte complète, vue par le MJ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapView {
    pub map: GameMap,
    /// Du dessous au-dessus.
    pub layers: Vec<MapLayer>,
    /// Dans l'ordre d'affichage.
    pub elements: Vec<MapElement>,
    /// Tuiles du fond (vide sans fond ou pendant un envoi).
    pub tiles: Vec<MapTile>,
    pub fog: MapFog,
    /// Les joueurs acceptés de la campagne.
    pub players: Vec<PlayerName>,
}

/// Début de l'envoi d'un fond : ses dimensions, qui deviennent celles de la
/// carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundStart {
    pub width: u32,
    pub height: u32,
}

/// L'univers vu par un joueur : les lieux qui lui sont révélés et les cartes
/// que le MJ lui montre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerWorldView {
    pub types: Vec<LocationType>,
    pub locations: Vec<PlayerLocation>,
    /// Le lieu d'une carte n'y figure que s'il est révélé.
    pub maps: Vec<GameMap>,
}

/// Ce qu'un joueur voit à travers le brouillard d'une carte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerFogView {
    pub grid: FogGrid,
    pub visible: FogMask,
}

/// Une carte vue par un joueur : seulement les calques qu'on lui montre, les
/// éléments non secrets qui touchent une partie révélée, et les tuiles du fond
/// qui en touchent une.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerMapView {
    pub map: GameMap,
    pub layers: Vec<MapLayer>,
    pub elements: Vec<MapElement>,
    pub tiles: Vec<MapTile>,
    /// `None` si la carte n'a pas de brouillard.
    pub fog: Option<PlayerFogView>,
}

/// Corps de `POST /api/campaigns/{id}/characters` : la fiche, et le rôle du
/// personnage dans le monde (personnage joueur s'il est omis).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NewCharacter {
    #[serde(flatten)]
    pub draft: CharacterDraft,
    #[serde(default)]
    pub role: CharacterRole,
}

/// Un personnage, tel que les écrans du monde le nomment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocietyCharacter {
    pub id: CharacterId,
    pub name: String,
    pub kind: CharacterKind,
    pub template: bool,
    pub portrait: Option<AssetId>,
    pub location: Option<LocationId>,
}

impl From<&Character> for SocietyCharacter {
    fn from(character: &Character) -> Self {
        Self {
            id: character.id,
            name: character.name.clone(),
            kind: character.role.kind,
            template: character.role.template,
            portrait: character.portrait,
            location: character.role.location,
        }
    }
}

/// Un lieu, nommé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub id: LocationId,
    pub name: String,
}

/// Les habitants du monde et leurs liens, vus par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocietyView {
    pub factions: Vec<Faction>,
    pub relations: Vec<FactionRelation>,
    pub bonds: Vec<Bond>,
    /// Tous les personnages de la campagne, par nom.
    pub characters: Vec<SocietyCharacter>,
    /// Tous les lieux, dans l'ordre de l'arbre.
    pub places: Vec<Place>,
}

/// La chronique du monde et l'état de la simulation, vus par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChronicleView {
    /// Du plus récent au plus ancien.
    pub events: Vec<WorldEvent>,
    pub simulation: SimulationState,
}

/// Corps de `POST /api/campaigns/{id}/events/{event}/decision`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDecisionRequest {
    pub decision: EventDecision,
}

/// Réponse de `POST /api/campaigns/{id}/simulation/tick`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickOutcome {
    /// Le tour qui vient d'être joué.
    pub turn: u32,
    /// Événements qu'il a produits.
    pub events: usize,
    pub chronicle: ChronicleView,
}

/// Ce qu'un joueur sait des habitants du monde et de son histoire.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlayerSocietyView {
    #[serde(flatten)]
    pub society: PlayerSociety,
    /// Chronique publique, du plus récent au plus ancien.
    pub events: Vec<PlayerEvent>,
    /// Les lieux connus du joueur, pour nommer territoires et événements.
    pub places: Vec<Place>,
}

impl PlayerSocietyView {
    /// Les images que montre cette vue : emblèmes et portraits.
    pub fn images(&self) -> Vec<AssetId> {
        self.society
            .factions
            .iter()
            .filter_map(|f| f.emblem)
            .chain(self.society.characters.iter().filter_map(|c| c.portrait))
            .collect()
    }
}

/// Encode un segment de chemin d'URL (tout sauf les caractères non réservés).
pub fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

// --- Connexion à distance -------------------------------------------------

/// Relais utilisés quand la connexion directe est impossible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RelayChoice {
    /// Relais publics et gratuits du projet iroh (n0), répartis dans le monde.
    #[default]
    Public,
    /// Relais auto-hébergés, dont les adresses sont données.
    Custom,
    /// Aucun relais : connexion directe seulement.
    Disabled,
}

/// Réglages de la connexion à distance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RemoteSettings {
    /// Le serveur accepte les joueurs à distance.
    pub hosting: bool,
    pub relays: RelayChoice,
    /// Adresses des relais auto-hébergés (`https://…`), pour [`RelayChoice::Custom`].
    #[serde(default)]
    pub custom_relays: Vec<String>,
}

/// Chemin emprunté par une connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// Connexion directe, NAT percé ou adresse joignable.
    Direct,
    /// Par un relais : la connexion directe n'a pas (encore) abouti.
    Relay,
    /// En cours d'établissement.
    Connecting,
}

/// Une connexion pair à pair ouverte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerLink {
    /// Identifiant abrégé de l'autre extrémité.
    pub peer: String,
    pub route: Route,
    /// Aller-retour mesuré, en millisecondes.
    pub rtt_ms: Option<u32>,
    pub bytes_sent: u64,
    pub bytes_received: u64,
}

/// Ce que le réseau du poste permet, mesuré au démarrage de la connexion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NatReport {
    /// L'UDP sort vers Internet (indispensable à la connexion directe).
    pub udp: bool,
    /// Adresse publique vue d'Internet.
    pub public_address: Option<String>,
    /// Vrai si le NAT change de port selon la destination (NAT « symétrique ») :
    /// la connexion directe échouera souvent et passera par le relais.
    pub hard_nat: Option<bool>,
}

/// État de la connexion à distance d'un serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteStatus {
    pub settings: RemoteSettings,
    /// Le nœud pair à pair est démarré (hébergement, ou partie rejointe).
    pub online: bool,
    /// Identifiant public du serveur (clé publique) : son adresse, stable.
    pub node: Option<String>,
    /// Code d'invitation à transmettre aux joueurs (si l'hébergement est actif).
    pub invitation: Option<String>,
    /// Relais de rattachement, et s'il est joint.
    pub home_relay: Option<String>,
    pub relay_connected: bool,
    pub nat: Option<NatReport>,
    /// Joueurs connectés à distance.
    pub peers: Vec<PeerLink>,
    /// Le démarrage a échoué (relais invalide, réseau absent…).
    pub problem: Option<String>,
}

/// Demande pour rejoindre une partie à distance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRemoteRequest {
    pub invitation: String,
}

/// Une partie à distance rejointe depuis ce poste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinedRemote {
    /// Numéro du tunnel sur ce poste.
    pub id: u32,
    /// Identifiant abrégé du serveur du MJ.
    pub peer: String,
    /// Adresse locale qui mène à la partie.
    pub url: String,
    pub link: Option<PeerLink>,
}

/// Demande pour ouvrir un serveur JDR Tool par son adresse
/// (`https://jdr.exemple.fr`, `192.168.1.20:7878`…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddServerRequest {
    pub address: String,
}

/// Un serveur JDR Tool ouvert par son adresse depuis ce poste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownServer {
    pub id: u32,
    /// Origine du serveur, sans chemin (`https://jdr.exemple.fr`).
    pub url: String,
    /// Version de JDR Tool annoncée par le serveur.
    pub version: String,
}

/// Progression du téléchargement des packs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    #[default]
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PackSyncStatus {
    pub state: SyncState,
    pub files_total: u64,
    pub files_done: u64,
    pub bytes_total: u64,
    /// Octets disponibles localement (déjà présents ou reçus).
    pub bytes_done: u64,
    /// Octets réellement reçus par le réseau pendant ce téléchargement.
    pub bytes_transferred: u64,
    /// Fichier en cours.
    pub current: Option<String>,
    pub error: Option<String>,
}

/// État du tunnel, vu depuis la page servie à travers lui.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelStatus {
    pub peer: String,
    pub link: Option<PeerLink>,
    /// Adresse de l'application locale, pour quitter la partie.
    pub home: Option<String>,
    pub sync: PackSyncStatus,
}

/// Demande de téléchargement des packs d'une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackSyncRequest {
    pub campaign: CampaignId,
}

// --- Packs de ressources --------------------------------------------------

/// Un fichier d'un pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackFile {
    /// Chemin relatif au dossier du pack, séparé par `/`.
    pub path: String,
    pub size: u64,
    /// Empreinte BLAKE3 du contenu, en hexadécimal.
    pub hash: String,
}

/// Contenu d'un pack, tel qu'un joueur le télécharge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackManifest {
    pub name: String,
    pub files: Vec<PackFile>,
}

impl PackManifest {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Nom de pack ou segment de chemin de fichier acceptable sur tous les
/// systèmes (Windows compris) et sans échappée possible hors du dossier.
pub fn valid_pack_component(name: &str) -> bool {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = name.split('.').next().unwrap_or_default();
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name.starts_with(' ')
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        && !RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem))
}

/// Chemin relatif de fichier de pack acceptable (segments séparés par `/`).
pub fn valid_pack_path(path: &str) -> bool {
    path.split('/').count() <= 32 && path.split('/').all(valid_pack_component)
}

/// Empreinte BLAKE3 en hexadécimal minuscule.
pub fn valid_pack_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Résumé d'un pack de la bibliothèque.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackSummary {
    pub name: String,
    pub files: u64,
    pub bytes: u64,
}

/// Bibliothèque des packs du serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacksView {
    /// Dossier où déposer les packs (un sous-dossier par pack).
    pub folder: String,
    pub packs: Vec<PackSummary>,
    /// Fichiers ignorés à la lecture (liens, noms invalides…).
    pub skipped: Vec<String>,
}

/// Packs demandés par une campagne, dans l'ordre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CampaignPacks {
    pub packs: Vec<String>,
}

// --- Temps réel ---

/// Partie de la campagne qui a changé : le premier segment du chemin de
/// l'API après l'identifiant de la campagne (`characters`, `maps`,
/// `journal`…), ou `campaign` pour la campagne elle-même.
pub type Topic = String;

/// Ce que le serveur envoie sur le canal temps réel d'une campagne.
///
/// Un avis de changement ne contient aucune donnée : l'interface relit ce
/// qui la concerne par l'API habituelle, qui applique les droits de chacun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveMessage {
    /// Le canal est ouvert : tout ce qui a pu changer pendant une coupure doit
    /// être relu.
    Hello,
    /// Des parties de la campagne ont changé.
    Changed {
        topics: Vec<Topic>,
        /// Le changement vient du MJ.
        by_gm: bool,
    },
    /// Une notification du MJ.
    Notification(NotificationView),
    /// Le serveur ferme le canal : session terminée, accès retiré…
    Closed { reason: String },
}

/// Une notification telle qu'on la lit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationView {
    pub id: jdr_core::NotificationId,
    pub text: String,
    /// Nom du joueur à qui elle était adressée ; `None` : toute la table.
    pub recipient_name: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl From<jdr_core::Notification> for NotificationView {
    fn from(notification: jdr_core::Notification) -> Self {
        Self {
            id: notification.id,
            text: notification.text,
            recipient_name: notification.recipient_name,
            created_at: notification.created_at,
        }
    }
}

// --- Fiches modifiées à plusieurs ---

/// Fiche enregistrée par le MJ. Avec `base` (la version sur laquelle la
/// saisie a commencé), le serveur fusionne champ par champ avec ce qui a pu
/// être enregistré entre-temps, et refuse (409) si un même champ a changé des
/// deux côtés ; sans, la saisie remplace la fiche.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterUpdate {
    #[serde(flatten)]
    pub draft: CharacterDraft,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<CharacterDraft>,
}

/// Présentation enregistrée par le joueur : même principe que
/// [`CharacterUpdate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileUpdate {
    #[serde(flatten)]
    pub profile: jdr_core::CharacterProfile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<jdr_core::CharacterProfile>,
}

// --- Packs de contenu ---

pub use jdr_core::pack::{AppliedPack, LibraryPack, PackReport};

/// Ajouter un pack de la bibliothèque à une campagne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyPackRequest {
    pub pack: uuid::Uuid,
}

/// Faire un pack des règles d'une campagne et de certains de ses personnages
/// (PNJ, créatures, modèles).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackExportRequest {
    /// L'identifiant d'un pack existant, pour en publier une nouvelle
    /// version ; absent : un nouveau pack.
    #[serde(default)]
    pub id: Option<uuid::Uuid>,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub characters: Vec<CharacterId>,
}
