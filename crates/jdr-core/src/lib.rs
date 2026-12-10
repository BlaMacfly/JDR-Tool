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
pub mod dice;
pub mod export;
pub mod history;
pub mod id;
pub mod image;
pub mod inventory;
pub mod journal;
pub mod membership;
pub mod session;
pub mod sheet;
pub mod stats;
pub mod user;
pub mod validation;

pub use abilities::{
    AbilityDefinition, AbilityDraft, AbilityKind, AbilityLine, CharacterAbility, PlayerAbility,
};
pub use access_code::{AccessCode, AccessCodeError};
pub use ambiance::{AMBIANCE_TRACKS, Ambiance, AmbianceStyle, AmbianceTrack};
pub use campaign::{Campaign, CampaignDraft, CampaignStatus, CampaignUpdate};
pub use character::{Character, CharacterDraft, CharacterProfile};
pub use dice::{DicePreset, DiceRoll, DiceRules, RollDraft, RollVisibility};
pub use export::{CampaignExport, ImportError};
pub use history::{ChangeAction, ChangeEntry};
pub use id::{
    AbilityId, AssetId, BackupId, CampaignId, CharacterId, DiceRollId, EquipmentSlotId,
    GameSessionId, InventoryEntryId, ItemId, JournalEntryId, LogEntryId, RankId, RankScaleId,
    StatId, UserId,
};
pub use image::{ImageError, ImageFormat, ImageInfo};
pub use inventory::{
    EquipmentSlot, InventoryEntry, InventoryEntryDraft, InventoryLine, ItemCategory,
    ItemDefinition, ItemDraft, Measure, PlayerInventoryEntry, Rarity, SlotDraft, SlotsDraft,
    StatModifier,
};
pub use journal::{
    JournalCategory, JournalEntry, JournalEntryDraft, JournalStatus, JournalVisibility,
};
pub use membership::{CampaignAccess, JoinPolicy, Member, MembershipStatus, PlayerCounts};
pub use session::{GameSession, GameSessionDraft, GameSessionStatus};
pub use sheet::{CharacterSheet, SheetField, SheetFields, SheetSection, SheetValue};
pub use stats::{
    CharacterStat, Rank, RankBadge, RankDraft, RankScale, RankScaleDraft, StatDefinition,
    StatDraft, StatLine, StatSheet, StatsDraft,
};
pub use user::{Role, User};
pub use validation::{FieldError, ValidationErrors};
