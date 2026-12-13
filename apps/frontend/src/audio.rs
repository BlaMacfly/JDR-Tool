//! Son de l'interface : bruitages, musique d'ambiance et leurs réglages.
//!
//! Les réglages sont propres à l'appareil : gardés dans le stockage du
//! navigateur, jamais envoyés au serveur. La lecture passe par le navigateur
//! (`js.rs`).

use jdr_core::Ambiance;
use jdr_shared::routes;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use serde::{Deserialize, Serialize};

use crate::js;

const STORAGE_KEY: &str = "jdr-tool.audio";

/// Réglages du son sur cet appareil. Volumes de 0 à 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    /// Volume général, appliqué à tout le reste.
    pub master: u8,
    pub effects: bool,
    pub effects_volume: u8,
    pub music: bool,
    pub music_volume: u8,
    pub dice: bool,
    pub journal: bool,
    pub requests: bool,
    pub sessions: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            master: 80,
            effects: true,
            effects_volume: 80,
            music: true,
            music_volume: 50,
            dice: true,
            journal: true,
            requests: true,
            sessions: true,
        }
    }
}

impl AudioSettings {
    fn load() -> Self {
        js::storage_get(STORAGE_KEY)
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .map(Self::bounded)
            .unwrap_or_default()
    }

    fn save(self) {
        if let Ok(raw) = serde_json::to_string(&self) {
            js::storage_set(STORAGE_KEY, &raw);
        }
    }

    fn bounded(self) -> Self {
        Self {
            master: self.master.min(100),
            effects_volume: self.effects_volume.min(100),
            music_volume: self.music_volume.min(100),
            ..self
        }
    }

    fn level(self, part: u8) -> f64 {
        f64::from(self.master) * f64::from(part) / 10_000.0
    }

    /// Volume des bruitages, de 0 à 1.
    pub fn effects_level(self) -> f64 {
        self.level(self.effects_volume)
    }

    /// Volume de la musique, de 0 à 1.
    pub fn music_level(self) -> f64 {
        self.level(self.music_volume)
    }

    /// Vrai si ce bruitage doit être joué.
    pub fn allows(self, effect: SoundEffect) -> bool {
        self.effects
            && match effect {
                SoundEffect::Dice => self.dice,
                SoundEffect::Journal => self.journal,
                SoundEffect::JoinRequest => self.requests,
                SoundEffect::SessionStart => self.sessions,
            }
    }

    /// Vrai si ce bruitage est activé (indépendamment des autres réglages).
    pub fn effect_on(mut self, effect: SoundEffect) -> bool {
        *self.toggle(effect)
    }

    /// Le réglage qui active ou coupe ce bruitage.
    pub fn toggle(&mut self, effect: SoundEffect) -> &mut bool {
        match effect {
            SoundEffect::Dice => &mut self.dice,
            SoundEffect::Journal => &mut self.journal,
            SoundEffect::JoinRequest => &mut self.requests,
            SoundEffect::SessionStart => &mut self.sessions,
        }
    }
}

/// Les bruitages de l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundEffect {
    Dice,
    Journal,
    JoinRequest,
    SessionStart,
}

impl SoundEffect {
    pub const ALL: [Self; 4] = [
        Self::Dice,
        Self::Journal,
        Self::JoinRequest,
        Self::SessionStart,
    ];

    const fn file(self) -> &'static str {
        match self {
            Self::Dice => "/assets/sounds/dice-roll.mp3",
            Self::Journal => "/assets/sounds/journal-entry.mp3",
            Self::JoinRequest => "/assets/sounds/knock.mp3",
            Self::SessionStart => "/assets/sounds/session-horn.mp3",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Dice => "Lancers de dés",
            Self::Journal => "Journal",
            Self::JoinRequest => "Demandes des joueurs",
            Self::SessionStart => "Début de séance",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::Dice => "Vos lancers, et les nouveaux lancers de la table.",
            Self::Journal => "Une nouvelle entrée dans le journal affiché.",
            Self::JoinRequest => "Pour le MJ : un joueur demande à rejoindre la campagne.",
            Self::SessionStart => "Pour les joueurs : le MJ ouvre la séance.",
        }
    }
}

/// Le son de toute l'application, partagé par contexte.
#[derive(Debug, Clone, Copy)]
pub struct Audio {
    pub settings: RwSignal<AudioSettings>,
    /// La musique que demande la page affichée.
    ambiance: RwSignal<Option<Ambiance>>,
    /// Le navigateur attend un geste de l'utilisateur pour lancer la musique.
    pub blocked: RwSignal<bool>,
}

impl Audio {
    pub fn provide() {
        let audio = Self {
            settings: RwSignal::new(AudioSettings::load()),
            ambiance: RwSignal::new(None),
            blocked: RwSignal::new(false),
        };
        provide_context(audio);

        // Chaque changement de réglage est gardé sur l'appareil.
        Effect::new(move |first: Option<()>| {
            let settings = audio.settings.get();
            if first.is_some() {
                settings.save();
            }
        });
        // La musique suit la page affichée et les réglages.
        Effect::new(move |_| {
            let settings = audio.settings.get();
            let wanted = audio.ambiance.with(|ambiance| {
                ambiance.as_ref().map(|ambiance| {
                    (
                        routes::music_file(ambiance.music),
                        ambiance.started_at.timestamp_millis() as f64,
                    )
                })
            });
            let (src, started) = wanted.unwrap_or_default();
            spawn_local(async move {
                let playing =
                    js::music_set(&src, started, settings.music_level(), settings.music).await;
                audio.blocked.set(playing.as_bool() == Some(false));
            });
        });
    }

    /// La musique que demande la page affichée (`None` : silence).
    pub fn follow(self, ambiance: Option<Ambiance>) {
        if self
            .ambiance
            .try_with_untracked(|current| current != &ambiance)
            .unwrap_or(false)
        {
            self.ambiance.set(ambiance);
        }
    }

    /// Le titre de la musique diffusée par la page affichée.
    pub fn now_playing(self) -> Option<String> {
        self.ambiance
            .with(|ambiance| ambiance.as_ref().map(|ambiance| ambiance.title.clone()))
    }

    /// Relance la musique après un clic, quand le navigateur l'a refusée.
    pub fn resume(self) {
        spawn_local(async move {
            let playing = js::music_resume().await;
            self.blocked.set(playing.as_bool() == Some(false));
        });
    }

    /// Joue un bruitage, si les réglages le permettent.
    pub fn play(self, effect: SoundEffect) {
        let settings = self.settings.get_untracked();
        if settings.allows(effect) {
            js::play_sound(effect.file(), settings.effects_level());
        }
    }

    /// Fait entendre un bruitage au volume réglé, même s'il est coupé.
    pub fn preview(self, effect: SoundEffect) {
        js::play_sound(effect.file(), self.settings.get_untracked().effects_level());
    }
}

pub fn use_audio() -> Audio {
    expect_context::<Audio>()
}

/// La musique que diffuse la campagne, et le bouton qu'il faut parfois pour
/// que le navigateur accepte de la jouer.
#[component]
pub fn AmbianceNotice() -> impl IntoView {
    let audio = use_audio();
    move || {
        audio.now_playing().map(|title| {
            let state = move || {
                if !audio.settings.with(|settings| settings.music) {
                    view! {
                        <A href="/reglages" attr:class="ambiance-muted">
                            "coupée dans vos réglages"
                        </A>
                    }
                    .into_any()
                } else if audio.blocked.get() {
                    view! {
                        <button
                            type="button"
                            class="button button-small"
                            on:click=move |_| audio.resume()
                        >
                            "Écouter"
                        </button>
                    }
                    .into_any()
                } else {
                    ().into_any()
                }
            };
            view! {
                <p class="ambiance-notice" role="status">
                    <span class="ambiance-note" aria-hidden="true">"♪"</span>
                    <span>"Ambiance : " <strong>{title}</strong></span>
                    {state}
                </p>
            }
        })
    }
}
