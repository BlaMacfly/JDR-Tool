//! Fiche complète d'un personnage : identité détaillée, progression, état.
//!
//! Les champs suivent le cahier des charges (§ 6.1). Le MJ choisit lesquels
//! les joueurs peuvent modifier ([`SheetFields`]) ; le serveur ne retient d'une
//! modification par un joueur que ces champs-là
//! ([`CharacterProfile::restricted_to`](crate::CharacterProfile::restricted_to)).

use std::collections::HashSet;
use std::fmt;

use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::validation::{Collector, ValidationErrors, collapse_spaces};

/// Champ d'une ligne (prénom, race, santé…).
pub const SHEET_LINE_MAX_CHARS: usize = 120;
/// Texte long (description physique, histoire).
pub const SHEET_TEXT_MAX_CHARS: usize = 5000;
/// Réputation.
pub const REPUTATION_MAX_CHARS: usize = 500;
/// Blessures.
pub const WOUNDS_MAX_CHARS: usize = 2000;
/// Éléments d'une liste (titres, états, effets…).
pub const SHEET_LIST_MAX_ITEMS: usize = 30;
pub const SHEET_ITEM_MAX_CHARS: usize = 80;
pub const LEVEL_MAX: i32 = 10_000;
pub const EXPERIENCE_MAX: i64 = 1_000_000_000_000;

/// Partie de la fiche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetSection {
    Identity,
    Progression,
    State,
}

impl SheetSection {
    pub const ALL: [Self; 3] = [Self::Identity, Self::Progression, Self::State];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Identity => "Identité",
            Self::Progression => "Progression",
            Self::State => "État",
        }
    }

    /// Les champs de cette partie, dans l'ordre de la fiche.
    pub fn fields(self) -> impl Iterator<Item = SheetField> {
        SheetField::ALL
            .into_iter()
            .filter(move |field| field.section() == self)
    }
}

macro_rules! sheet_fields {
    ($($variant:ident => $code:literal, $label:literal, $section:ident;)*) => {
        /// Champ de la fiche qu'un joueur peut être autorisé à modifier.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum SheetField {
            $($variant,)*
        }

        impl SheetField {
            /// Tous les champs, dans l'ordre de la fiche.
            pub const ALL: [Self; sheet_fields!(@count $($variant)*)] = [$(Self::$variant,)*];

            /// Code stable, utilisé dans l'API et la base.
            pub const fn code(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)*
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)*
                }
            }

            /// Nom du champ dans les erreurs de validation de la fiche
            /// (`sheet.race`…).
            pub const fn error_key(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("sheet.", $code),)*
                }
            }

            pub const fn section(self) -> SheetSection {
                match self {
                    $(Self::$variant => SheetSection::$section,)*
                }
            }

            pub fn from_code(code: &str) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
    (@count) => { 0 };
    (@count $head:ident $($tail:ident)*) => { 1 + sheet_fields!(@count $($tail)*) };
}

sheet_fields! {
    Name => "name", "Nom", Identity;
    Concept => "concept", "Concept", Identity;
    Description => "description", "Présentation", Identity;
    Portrait => "portrait", "Portrait", Identity;
    FirstName => "first_name", "Prénom", Identity;
    Nickname => "nickname", "Surnom", Identity;
    Race => "race", "Race", Identity;
    Species => "species", "Espèce", Identity;
    Class => "class", "Classe", Identity;
    Profession => "profession", "Profession", Identity;
    Origin => "origin", "Origine", Identity;
    Age => "age", "Âge", Identity;
    Sex => "sex", "Sexe", Identity;
    Appearance => "appearance", "Description physique", Identity;
    Backstory => "backstory", "Histoire personnelle", Identity;
    Level => "level", "Niveau", Progression;
    GeneralRank => "general_rank", "Rang général", Progression;
    Experience => "experience", "Expérience", Progression;
    Titles => "titles", "Titres", Progression;
    Reputation => "reputation", "Réputation", Progression;
    Abilities => "abilities", "Compétences et capacités", Progression;
    Inventory => "inventory", "Inventaire et équipement", Progression;
    Health => "health", "Santé", State;
    Fatigue => "fatigue", "Fatigue", State;
    Wounds => "wounds", "Blessures", State;
    PhysicalStates => "physical_states", "États physiques", State;
    MentalStates => "mental_states", "États mentaux", State;
    TemporaryEffects => "temporary_effects", "Effets temporaires", State;
    Curses => "curses", "Malédictions", State;
    Blessings => "blessings", "Bénédictions", State;
}

impl fmt::Display for SheetField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Ensemble de champs : ceux que le MJ ouvre aux joueurs. Se lit et s'écrit
/// comme une liste de codes ; un code inconnu (version plus récente) est
/// ignoré.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SheetFields(u64);

impl SheetFields {
    pub const fn empty() -> Self {
        Self(0)
    }

    const fn bit(field: SheetField) -> u64 {
        1 << (field as u32)
    }

    /// Ce que les joueurs pouvaient modifier avant que le choix soit fait champ
    /// par champ : la présentation.
    pub fn presentation() -> Self {
        [
            SheetField::Name,
            SheetField::Concept,
            SheetField::Description,
            SheetField::Portrait,
        ]
        .into_iter()
        .collect()
    }

    pub const fn contains(self, field: SheetField) -> bool {
        self.0 & Self::bit(field) != 0
    }

    pub fn insert(&mut self, field: SheetField) {
        self.0 |= Self::bit(field);
    }

    pub fn remove(&mut self, field: SheetField) {
        self.0 &= !Self::bit(field);
    }

    pub fn set(&mut self, field: SheetField, on: bool) {
        if on {
            self.insert(field);
        } else {
            self.remove(field);
        }
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Les champs, dans l'ordre de la fiche.
    pub fn iter(self) -> impl Iterator<Item = SheetField> {
        SheetField::ALL
            .into_iter()
            .filter(move |field| self.contains(*field))
    }
}

impl FromIterator<SheetField> for SheetFields {
    fn from_iter<I: IntoIterator<Item = SheetField>>(iter: I) -> Self {
        let mut fields = Self::empty();
        for field in iter {
            fields.insert(field);
        }
        fields
    }
}

impl fmt::Debug for SheetFields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.iter().map(SheetField::code))
            .finish()
    }
}

impl Serialize for SheetFields {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        for field in self.iter() {
            seq.serialize_element(field.code())?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for SheetFields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Codes;

        impl<'de> Visitor<'de> for Codes {
            type Value = SheetFields;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("une liste de champs de fiche")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut fields = SheetFields::empty();
                while let Some(code) = seq.next_element::<String>()? {
                    if let Some(field) = SheetField::from_code(&code) {
                        fields.insert(field);
                    }
                }
                Ok(fields)
            }
        }

        deserializer.deserialize_seq(Codes)
    }
}

/// Fiche complète, hors nom, concept, présentation et portrait (gardés à part
/// depuis la phase 2). Tout est facultatif : une fiche vide est valable.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterSheet {
    // Identité
    pub first_name: String,
    pub nickname: String,
    pub race: String,
    pub species: String,
    pub class: String,
    pub profession: String,
    pub origin: String,
    /// Texte libre : « 27 ans », « sans âge », « trois siècles »…
    pub age: String,
    pub sex: String,
    pub appearance: String,
    pub backstory: String,
    // Progression
    pub level: Option<i32>,
    pub general_rank: String,
    pub experience: Option<i64>,
    pub titles: Vec<String>,
    pub reputation: String,
    // État
    pub health: String,
    pub fatigue: String,
    pub wounds: String,
    pub physical_states: Vec<String>,
    pub mental_states: Vec<String>,
    pub temporary_effects: Vec<String>,
    pub curses: Vec<String>,
    pub blessings: Vec<String>,
}

/// Valeur d'un champ, pour l'afficher sans connaître la structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetValue<'a> {
    Line(&'a str),
    Text(&'a str),
    Number(Option<i64>),
    List(&'a [String]),
}

impl SheetValue<'_> {
    pub fn is_empty(self) -> bool {
        match self {
            Self::Line(text) | Self::Text(text) => text.is_empty(),
            Self::Number(number) => number.is_none(),
            Self::List(items) => items.is_empty(),
        }
    }
}

impl CharacterSheet {
    /// Valeur d'un champ de la fiche ; `None` pour les champs gardés hors de la
    /// fiche (nom, concept, présentation, portrait).
    pub fn value(&self, field: SheetField) -> Option<SheetValue<'_>> {
        use SheetField as F;
        use SheetValue as V;
        Some(match field {
            F::Name | F::Concept | F::Description | F::Portrait | F::Abilities | F::Inventory => {
                return None;
            }
            F::FirstName => V::Line(&self.first_name),
            F::Nickname => V::Line(&self.nickname),
            F::Race => V::Line(&self.race),
            F::Species => V::Line(&self.species),
            F::Class => V::Line(&self.class),
            F::Profession => V::Line(&self.profession),
            F::Origin => V::Line(&self.origin),
            F::Age => V::Line(&self.age),
            F::Sex => V::Line(&self.sex),
            F::Appearance => V::Text(&self.appearance),
            F::Backstory => V::Text(&self.backstory),
            F::Level => V::Number(self.level.map(i64::from)),
            F::GeneralRank => V::Line(&self.general_rank),
            F::Experience => V::Number(self.experience),
            F::Titles => V::List(&self.titles),
            F::Reputation => V::Text(&self.reputation),
            F::Health => V::Line(&self.health),
            F::Fatigue => V::Line(&self.fatigue),
            F::Wounds => V::Text(&self.wounds),
            F::PhysicalStates => V::List(&self.physical_states),
            F::MentalStates => V::List(&self.mental_states),
            F::TemporaryEffects => V::List(&self.temporary_effects),
            F::Curses => V::List(&self.curses),
            F::Blessings => V::List(&self.blessings),
        })
    }

    /// Le champ sous forme de texte à éditer : les listes une ligne par
    /// élément, les nombres en chiffres. `None` hors de la fiche.
    pub fn field_text(&self, field: SheetField) -> Option<String> {
        Some(match self.value(field)? {
            SheetValue::Line(text) | SheetValue::Text(text) => text.to_owned(),
            SheetValue::Number(number) => number.map(|n| n.to_string()).unwrap_or_default(),
            SheetValue::List(items) => items.join("\n"),
        })
    }

    /// Remplace un champ par un texte saisi (voir [`Self::field_text`]). Un
    /// nombre illisible est refusé avec un message ; le reste est validé par
    /// [`Self::normalized`].
    pub fn set_field_text(&mut self, field: SheetField, text: &str) -> Result<(), String> {
        use SheetField as F;
        let line = || text.to_owned();
        let list = || text.lines().map(str::to_owned).collect::<Vec<_>>();
        let number = || -> Result<Option<i64>, String> {
            // Espaces (y compris insécables) ignorées : « 12 500 ».
            let digits: String = text
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(|c| if c == '\u{2212}' { '-' } else { c })
                .collect();
            if digits.is_empty() {
                return Ok(None);
            }
            digits
                .parse()
                .map(Some)
                .map_err(|_| "Un nombre entier, ou rien.".to_owned())
        };
        match field {
            F::Name | F::Concept | F::Description | F::Portrait | F::Abilities | F::Inventory => {}
            F::FirstName => self.first_name = line(),
            F::Nickname => self.nickname = line(),
            F::Race => self.race = line(),
            F::Species => self.species = line(),
            F::Class => self.class = line(),
            F::Profession => self.profession = line(),
            F::Origin => self.origin = line(),
            F::Age => self.age = line(),
            F::Sex => self.sex = line(),
            F::Appearance => self.appearance = line(),
            F::Backstory => self.backstory = line(),
            F::Level => {
                self.level = number()?
                    .map(|n| {
                        i32::try_from(n).map_err(|_| format!("Le niveau va de 0 à {LEVEL_MAX}."))
                    })
                    .transpose()?;
            }
            F::GeneralRank => self.general_rank = line(),
            F::Experience => self.experience = number()?,
            F::Titles => self.titles = list(),
            F::Reputation => self.reputation = line(),
            F::Health => self.health = line(),
            F::Fatigue => self.fatigue = line(),
            F::Wounds => self.wounds = line(),
            F::PhysicalStates => self.physical_states = list(),
            F::MentalStates => self.mental_states = list(),
            F::TemporaryEffects => self.temporary_effects = list(),
            F::Curses => self.curses = list(),
            F::Blessings => self.blessings = list(),
        }
        Ok(())
    }

    /// Recopie depuis `from` les champs de la fiche qui figurent dans `fields`.
    pub fn take_fields(&mut self, from: &Self, fields: SheetFields) {
        macro_rules! take {
            ($($field:ident => $name:ident),* $(,)?) => {
                $(if fields.contains(SheetField::$field) {
                    self.$name.clone_from(&from.$name);
                })*
            };
        }
        take!(
            FirstName => first_name, Nickname => nickname, Race => race,
            Species => species, Class => class, Profession => profession,
            Origin => origin, Age => age, Sex => sex, Appearance => appearance,
            Backstory => backstory, Level => level, GeneralRank => general_rank,
            Experience => experience, Titles => titles, Reputation => reputation,
            Health => health, Fatigue => fatigue, Wounds => wounds,
            PhysicalStates => physical_states, MentalStates => mental_states,
            TemporaryEffects => temporary_effects, Curses => curses,
            Blessings => blessings,
        );
    }

    /// Nettoie la saisie et la valide. Les erreurs portent le nom
    /// `sheet.<champ>`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let line = |name: &'static str, value: String, errors: &mut Collector| {
            let value = collapse_spaces(&value);
            errors.max_chars(&field_name(name), &value, SHEET_LINE_MAX_CHARS);
            value
        };
        let first_name = line("first_name", self.first_name, &mut errors);
        let nickname = line("nickname", self.nickname, &mut errors);
        let race = line("race", self.race, &mut errors);
        let species = line("species", self.species, &mut errors);
        let class = line("class", self.class, &mut errors);
        let profession = line("profession", self.profession, &mut errors);
        let origin = line("origin", self.origin, &mut errors);
        let age = line("age", self.age, &mut errors);
        let sex = line("sex", self.sex, &mut errors);
        let general_rank = line("general_rank", self.general_rank, &mut errors);
        let health = line("health", self.health, &mut errors);
        let fatigue = line("fatigue", self.fatigue, &mut errors);

        let text = |name: &'static str, value: String, max: usize, errors: &mut Collector| {
            let value = value.trim().to_owned();
            errors.max_chars(&field_name(name), &value, max);
            value
        };
        let appearance = text(
            "appearance",
            self.appearance,
            SHEET_TEXT_MAX_CHARS,
            &mut errors,
        );
        let backstory = text(
            "backstory",
            self.backstory,
            SHEET_TEXT_MAX_CHARS,
            &mut errors,
        );
        let reputation = text(
            "reputation",
            self.reputation,
            REPUTATION_MAX_CHARS,
            &mut errors,
        );
        let wounds = text("wounds", self.wounds, WOUNDS_MAX_CHARS, &mut errors);

        if self
            .level
            .is_some_and(|level| !(0..=LEVEL_MAX).contains(&level))
        {
            errors.push(
                &field_name("level"),
                format!("Le niveau va de 0 à {LEVEL_MAX}."),
            );
        }
        if self
            .experience
            .is_some_and(|xp| !(0..=EXPERIENCE_MAX).contains(&xp))
        {
            errors.push(
                &field_name("experience"),
                "L'expérience est un nombre positif (mille milliards au plus).",
            );
        }

        let titles = list("titles", self.titles, &mut errors);
        let physical_states = list("physical_states", self.physical_states, &mut errors);
        let mental_states = list("mental_states", self.mental_states, &mut errors);
        let temporary_effects = list("temporary_effects", self.temporary_effects, &mut errors);
        let curses = list("curses", self.curses, &mut errors);
        let blessings = list("blessings", self.blessings, &mut errors);

        errors.finish()?;
        Ok(Self {
            first_name,
            nickname,
            race,
            species,
            class,
            profession,
            origin,
            age,
            sex,
            appearance,
            backstory,
            level: self.level,
            general_rank,
            experience: self.experience,
            titles,
            reputation,
            health,
            fatigue,
            wounds,
            physical_states,
            mental_states,
            temporary_effects,
            curses,
            blessings,
        })
    }
}

fn field_name(name: &'static str) -> String {
    format!("sheet.{name}")
}

/// Liste nettoyée : éléments sur une ligne, vides retirés, doublons (sans
/// tenir compte de la casse) retirés.
fn list(name: &'static str, items: Vec<String>, errors: &mut Collector) -> Vec<String> {
    let mut seen = HashSet::new();
    let items: Vec<String> = items
        .iter()
        .map(|item| collapse_spaces(item))
        .filter(|item| !item.is_empty() && seen.insert(item.to_lowercase()))
        .collect();
    if items.len() > SHEET_LIST_MAX_ITEMS {
        errors.push(
            &field_name(name),
            format!("{SHEET_LIST_MAX_ITEMS} éléments au plus."),
        );
    }
    if let Some(long) = items
        .iter()
        .find(|item| item.chars().count() > SHEET_ITEM_MAX_CHARS)
    {
        let start: String = long.chars().take(20).collect();
        errors.push(
            &field_name(name),
            format!("« {start}… » dépasse {SHEET_ITEM_MAX_CHARS} caractères."),
        );
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_has_a_distinct_code_and_bit() {
        let codes: HashSet<_> = SheetField::ALL.iter().map(|f| f.code()).collect();
        assert_eq!(codes.len(), SheetField::ALL.len());
        assert!(SheetField::ALL.len() <= 64);
        for field in SheetField::ALL {
            assert_eq!(SheetField::from_code(field.code()), Some(field));
        }
        let all: SheetFields = SheetField::ALL.into_iter().collect();
        assert_eq!(all.iter().count(), SheetField::ALL.len());
    }

    #[test]
    fn fields_read_and_write_as_codes() {
        let fields: SheetFields = [SheetField::Health, SheetField::Name].into_iter().collect();
        assert_eq!(
            serde_json::to_string(&fields).unwrap(),
            r#"["name","health"]"#
        );
        let read: SheetFields =
            serde_json::from_str(r#"["fatigue","champ_futur","name"]"#).unwrap();
        assert_eq!(
            read.iter().collect::<Vec<_>>(),
            [SheetField::Name, SheetField::Fatigue]
        );
    }

    #[test]
    fn the_sheet_is_cleaned_up() {
        let sheet = CharacterSheet {
            race: "  Elfe   des  bois ".into(),
            backstory: "\n Née au nord. \n".into(),
            titles: vec![
                " Lame  d'Orme ".into(),
                String::new(),
                "lame d'orme".into(),
                "Exilée".into(),
            ],
            level: Some(3),
            ..CharacterSheet::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(sheet.race, "Elfe des bois");
        assert_eq!(sheet.backstory, "Née au nord.");
        assert_eq!(sheet.titles, ["Lame d'Orme", "Exilée"]);
        assert_eq!(sheet.level, Some(3));
    }

    #[test]
    fn every_invalid_field_is_reported() {
        let errors = CharacterSheet {
            race: "r".repeat(SHEET_LINE_MAX_CHARS + 1),
            level: Some(-1),
            experience: Some(-5),
            curses: (0..=SHEET_LIST_MAX_ITEMS)
                .map(|i| format!("Malédiction {i}"))
                .collect(),
            blessings: vec!["b".repeat(SHEET_ITEM_MAX_CHARS + 1)],
            ..CharacterSheet::default()
        }
        .normalized()
        .unwrap_err();
        for field in [
            "sheet.race",
            "sheet.level",
            "sheet.experience",
            "sheet.curses",
            "sheet.blessings",
        ] {
            assert!(errors.message_for(field).is_some(), "{field}");
        }
    }

    #[test]
    fn only_the_listed_fields_are_taken() {
        let mut current = CharacterSheet {
            race: "Elfe".into(),
            health: "Indemne".into(),
            ..CharacterSheet::default()
        };
        let proposed = CharacterSheet {
            race: "Dragon".into(),
            health: "Blessée".into(),
            level: Some(99),
            ..CharacterSheet::default()
        };
        current.take_fields(&proposed, [SheetField::Health].into_iter().collect());
        assert_eq!(current.race, "Elfe");
        assert_eq!(current.health, "Blessée");
        assert_eq!(current.level, None);
    }

    #[test]
    fn every_field_round_trips_through_text() {
        let mut sheet = CharacterSheet::default();
        for field in SheetField::ALL {
            let Some(empty) = sheet.field_text(field) else {
                continue;
            };
            assert_eq!(empty, "", "{field:?}");
            let text = match sheet.value(field).unwrap() {
                SheetValue::Number(_) => "42",
                SheetValue::List(_) => "Premier\nSecond",
                _ => "Quelque chose",
            };
            sheet.set_field_text(field, text).unwrap();
            assert_eq!(sheet.field_text(field).unwrap(), text, "{field:?}");
        }
        assert_eq!(sheet.titles, ["Premier", "Second"]);
        assert_eq!(sheet.level, Some(42));
        assert!(sheet.set_field_text(SheetField::Level, "beaucoup").is_err());
        assert!(
            sheet
                .set_field_text(SheetField::Level, "99999999999")
                .is_err()
        );
        sheet
            .set_field_text(SheetField::Experience, " 12\u{a0}500 ")
            .unwrap();
        assert_eq!(sheet.experience, Some(12_500));
        sheet.set_field_text(SheetField::Level, "").unwrap();
        assert_eq!(sheet.level, None);
    }

    #[test]
    fn values_are_described_for_display() {
        let sheet = CharacterSheet {
            level: Some(4),
            titles: vec!["Exilée".into()],
            ..CharacterSheet::default()
        };
        assert_eq!(sheet.value(SheetField::Name), None);
        assert_eq!(
            sheet.value(SheetField::Level),
            Some(SheetValue::Number(Some(4)))
        );
        assert!(sheet.value(SheetField::Race).unwrap().is_empty());
        assert!(!sheet.value(SheetField::Titles).unwrap().is_empty());
        // Chaque champ de la fiche a une valeur ; les autres non.
        for field in SheetField::ALL {
            let kept_apart = matches!(
                field,
                SheetField::Name
                    | SheetField::Concept
                    | SheetField::Description
                    | SheetField::Portrait
                    | SheetField::Abilities
                    | SheetField::Inventory
            );
            assert_eq!(sheet.value(field).is_none(), kept_apart, "{field:?}");
        }
    }
}
