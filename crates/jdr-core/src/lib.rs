//! Cœur métier de JDR Tool.
//!
//! Cette crate ne fait aucune entrée/sortie : ni réseau, ni base de données, ni
//! interface. Elle compile à l'identique en natif (serveur, bureau, Android) et
//! en WebAssembly (navigateur), ce qui permet au serveur et à l'interface de
//! partager exactement les mêmes types et les mêmes règles de validation.

#[macro_use]
mod macros;

pub mod abilities;
pub mod access_code;
pub mod ambiance;
pub mod campaign;
pub mod character;
pub mod chronicle;
pub mod dice;
pub mod export;
pub mod export_society;
pub mod export_trade;
pub mod export_world;
pub mod fog;
pub mod history;
pub mod id;
pub mod image;
pub mod inventory;
pub mod journal;
pub mod magic;
pub mod maps;
pub mod membership;
pub mod notification;
pub mod pack;
pub mod rarity;
pub mod rules;
pub mod session;
pub mod sheet;
pub mod society;
pub mod states;
pub mod stats;
pub mod trade;
pub mod user;
pub mod validation;
pub mod world;

pub use abilities::{
    AbilityDefinition, AbilityDraft, AbilityKind, AbilityLine, CharacterAbility, PlayerAbility,
};
pub use access_code::{AccessCode, AccessCodeError};
pub use ambiance::{Ambiance, AudioFormat, MusicError, MusicTrack};
pub use campaign::{Campaign, CampaignDraft, CampaignStatus, CampaignUpdate};
pub use character::{Character, CharacterDraft, CharacterProfile, EditConflict, Keep};
pub use chronicle::{
    CustomRule, Effect, EventDecision, EventKind, EventOrigin, EventStatus, NewWorldEvent,
    PlayerEvent, RuleKind, RuleSetting, SimulationSettings, SimulationState, WorldEvent,
    WorldEventDraft,
};
pub use dice::{DicePreset, DiceRoll, DiceRules, RollDraft, RollVisibility};
pub use export::{CampaignExport, ImportError};
pub use fog::{FogAction, FogAudience, FogChange, FogGrid, FogMask, FogShape, MapFog, PlayerFog};
pub use history::{ChangeAction, ChangeEntry};
pub use id::{
    AbilityId, AssetId, BackupId, CampaignId, CharacterId, DiceRollId, EquipmentSlotId,
    GameSessionId, InventoryEntryId, ItemId, JournalEntryId, LocationId, LocationTypeId,
    LogEntryId, MapElementId, MapId, MapLayerId, MusicId, QualityId, RankId, RankScaleId, RarityId,
    StatId, UserId,
};
pub use id::{
    BondId, CurrencyId, FactionId, NotificationId, SchoolId, SpellId, StateId, StockId,
    WorldEventId,
};
pub use image::{ImageError, ImageFormat, ImageInfo};
pub use inventory::{
    EquipmentSlot, InventoryEntry, InventoryEntryDraft, InventoryLine, ItemCategory,
    ItemDefinition, ItemDraft, ItemPick, ItemRules, Measure, PlayerInventoryEntry, SlotDraft,
    SlotsDraft, StatModifier,
};
pub use journal::{
    JournalCategory, JournalEntry, JournalEntryDraft, JournalStatus, JournalVisibility,
};
pub use maps::{
    BackgroundState, ElementContext, ElementDraft, ElementKind, GameMap, GridKind, LayerDraft,
    LayerKind, LayersDraft, MapDraft, MapElement, MapGrid, MapLayer, MapPoint, MapScale, MapTile,
    Rect, Shape,
};
pub use membership::{CampaignAccess, JoinPolicy, Member, MembershipStatus, PlayerCounts};
pub use notification::{Notification, NotificationDraft};
pub use pack::{ContentPack, PackContents, PackManifest};
pub use rarity::{
    ItemQuality, ItemTag, ItemVariant, QualitiesDraft, QualityDraft, RaritiesDraft, Rarity,
    RarityDraft,
};
pub use session::{GameSession, GameSessionDraft, GameSessionStatus};
pub use sheet::{CharacterSheet, SheetField, SheetFields, SheetSection, SheetValue};
pub use society::{
    Bond, BondDraft, BondKind, BondSecrecy, CharacterKind, CharacterRole, Faction, FactionDetails,
    FactionDraft, FactionKind, FactionMember, FactionRelation, FactionRelationChange, KindGroup,
    NpcDetails, PlayerSociety, RelationTerms, Secrecy, Stance, Standing, TemplateCopies,
};
pub use stats::{
    CharacterStat, Rank, RankBadge, RankDraft, RankScale, RankScaleDraft, StatDefinition,
    StatDraft, StatLine, StatSheet, StatsDraft,
};
pub use trade::{
    Buyback, Coinage, CurrenciesDraft, Currency, CurrencyDraft, Purse, Reservation, Stall,
    StallOffer, StallSettings, StockDraft, StockLine, TradeRefusal,
};
pub use user::{Role, User};
pub use validation::{FieldError, ValidationErrors};
pub use world::{
    DangerLevel, Location, LocationDetails, LocationDraft, LocationField, LocationFields,
    LocationMove, LocationType, LocationTypeDraft, LocationTypesDraft, Neighbor, PlayerLocation,
};
