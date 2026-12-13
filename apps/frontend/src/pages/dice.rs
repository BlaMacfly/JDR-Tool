//! Lanceur de dés d'une campagne : la piste de lancer (saisie, boutons de
//! dés, lancers prédéfinis), le dernier résultat, animé, et l'historique de la
//! table. Le même composant sert au MJ et aux joueurs ; seules les routes et
//! les choix de visibilité changent. Les dés sont tirés par le serveur.

use jdr_core::{
    CampaignId, CharacterId, DicePreset, DiceRules, FieldError, RollDraft, RollVisibility,
};
use jdr_dice::{Die, Expression, RolledKind, STANDARD_DICE, Sign};
use jdr_shared::{DiceRollPage, DiceRollQuery, DiceRollView, GmCharacter, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::audio::{SoundEffect, use_audio};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading, TextField};
use crate::js;
use crate::live::{Topics, refresh_on};

/// Qui se sert de la table : les routes et les choix de visibilité en
/// dépendent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiceSide {
    Gm,
    Player,
}

impl DiceSide {
    fn rolls(self, campaign: CampaignId) -> String {
        match self {
            Self::Gm => routes::campaign_rolls(campaign),
            Self::Player => routes::player_rolls(campaign),
        }
    }

    fn rules(self, campaign: CampaignId) -> String {
        match self {
            Self::Gm => routes::campaign_dice_rules(campaign),
            Self::Player => routes::player_dice_rules(campaign),
        }
    }
}

/// Personnage pour qui l'on peut lancer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollAs {
    pub id: CharacterId,
    pub name: String,
}

/// La table de dés côté MJ : il lance pour n'importe quel personnage de la
/// campagne, dont la liste suit les créations et suppressions.
#[component]
pub fn GmDiceTable(campaign: CampaignId, #[prop(into)] active: Signal<bool>) -> impl IntoView {
    let characters = RwSignal::new(Vec::<RollAs>::new());
    let load = move || {
        if !active.get_untracked() {
            return;
        }
        spawn_local(async move {
            if let Ok(list) =
                api::get::<Vec<GmCharacter>>(&routes::campaign_characters(campaign)).await
            {
                let list: Vec<RollAs> = list
                    .into_iter()
                    .map(|c| RollAs {
                        id: c.character.id,
                        name: c.character.name,
                    })
                    .collect();
                // La page a pu être quittée pendant la requête.
                if characters
                    .try_with_untracked(|current| current != &list)
                    .unwrap_or(false)
                {
                    characters.set(list);
                }
            }
        });
    };
    Effect::new(move |_| {
        if active.get() {
            load();
        }
    });
    refresh_on(Topics::Only(&["characters"]), load);
    view! { <DiceTable campaign=campaign side=DiceSide::Gm characters=characters active=active /> }
}

/// La table de dés d'une campagne.
#[component]
pub fn DiceTable(
    campaign: CampaignId,
    side: DiceSide,
    /// Personnages pour qui lancer : tous ceux de la campagne pour le MJ, les
    /// siens pour un joueur.
    #[prop(into)]
    characters: Signal<Vec<RollAs>>,
    /// Faux tant que la table n'est pas affichée : elle ne se rafraîchit pas.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let audio = use_audio();
    let rules = RwSignal::new(None::<DiceRules>);
    // Première page, rafraîchie régulièrement, et pages plus anciennes
    // chargées à la demande.
    let recent = RwSignal::new(Vec::<DiceRollView>::new());
    let recent_more = RwSignal::new(false);
    let older = RwSignal::new(Vec::<DiceRollView>::new());
    let older_more = RwSignal::new(false);
    let loaded = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let last = RwSignal::new(None::<DiceRollView>);

    let refresh = move || {
        if !active.get_untracked() {
            return;
        }
        spawn_local(async move {
            match api::get::<DiceRollPage>(&side.rolls(campaign)).await {
                Ok(page) => {
                    failure.set(None);
                    // Un lancer de la table est arrivé depuis la dernière
                    // lecture (les siens sont déjà affichés) : on l'entend.
                    let newest = page.rolls.first().map(|roll| roll.id);
                    let fresh = loaded.try_get_untracked() == Some(true)
                        && recent
                            .try_with_untracked(|current| {
                                newest > current.first().map(|roll| roll.id)
                            })
                            .unwrap_or(false);
                    if fresh {
                        audio.play(SoundEffect::Dice);
                    }
                    // La page a pu être quittée pendant la requête.
                    if recent
                        .try_with_untracked(|current| current != &page.rolls)
                        .unwrap_or(false)
                    {
                        recent.set(page.rolls);
                    }
                    recent_more.set(page.more);
                    loaded.set(true);
                }
                Err(error) => {
                    auth.handle(&error);
                    if loaded.try_get_untracked() == Some(false) {
                        failure.set(Some(error));
                    }
                }
            }
            if let Ok(fresh) = api::get::<DiceRules>(&side.rules(campaign)).await
                && rules
                    .try_with_untracked(|current| current.as_ref() != Some(&fresh))
                    .unwrap_or(false)
            {
                rules.set(Some(fresh));
            }
        });
    };
    Effect::new(move |_| {
        if active.get() {
            refresh();
        }
    });
    refresh_on(Topics::Only(&["rolls", "dice-rules"]), refresh);

    // L'historique affiché : la première page, puis les pages plus anciennes
    // déjà chargées (sans doublon).
    let shown = Memo::new(move |_| {
        let mut list = recent.get();
        let oldest = list.last().map(|roll| roll.id);
        older.with(|older| {
            list.extend(
                older
                    .iter()
                    .filter(|roll| oldest.is_none_or(|oldest| roll.id < oldest))
                    .cloned(),
            );
        });
        list
    });
    let more = Memo::new(move |_| {
        if older.with(Vec::is_empty) {
            recent_more.get()
        } else {
            older_more.get()
        }
    });
    let loading_older = RwSignal::new(false);
    let load_older = move |_| {
        let Some(before) = shown.with_untracked(|list| list.last().map(|roll| roll.id)) else {
            return;
        };
        loading_older.set(true);
        spawn_local(async move {
            let query = before_query(DiceRollQuery {
                before: Some(before),
            });
            match api::get::<DiceRollPage>(&format!("{}{query}", side.rolls(campaign))).await {
                Ok(page) => {
                    older.update(|list| list.extend(page.rolls));
                    older_more.set(page.more);
                }
                Err(error) => auth.handle(&error),
            }
            loading_older.set(false);
        });
    };

    let on_rolled = move |roll: DiceRollView| {
        audio.play(SoundEffect::Dice);
        last.set(Some(roll.clone()));
        recent.update(|list| list.insert(0, roll));
    };

    view! {
        <div class="dice-layout">
            <div class="dice-main">
                <div class="panel dice-tray">
                    <h2>"Lancer les dés"</h2>
                    <RollForm
                        campaign=campaign
                        side=side
                        rules=rules
                        characters=characters
                        on_rolled=on_rolled
                    />
                    {move || last.get().map(|roll| view! { <RollResult roll=roll /> })}
                </div>
                {(side == DiceSide::Gm).then(|| view! { <RulesPanel campaign=campaign rules=rules /> })}
            </div>
            <div class="panel dice-log">
                <h2>"Lancers de la table"</h2>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <Show when=move || !loaded.get() && failure.with(Option::is_none)>
                    <Loading />
                </Show>
                <Show when=move || loaded.get() && shown.with(Vec::is_empty)>
                    <p class="muted">"Aucun lancer pour l'instant."</p>
                </Show>
                <ol class="roll-list">
                    <For
                        each=move || shown.get()
                        key=|roll| roll.id
                        children=move |roll| view! { <RollEntry roll=roll /> }
                    />
                </ol>
                <Show when=move || more.get()>
                    <button
                        type="button"
                        class="button button-small"
                        disabled=move || loading_older.get()
                        on:click=load_older
                    >
                        "Lancers plus anciens"
                    </button>
                </Show>
            </div>
        </div>
    }
}

/// Paramètre de page (`?before=<id>`).
fn before_query(query: DiceRollQuery) -> String {
    query
        .before
        .map(|before| format!("?before={before}"))
        .unwrap_or_default()
}

/// Saisie d'un lancer : boutons de dés, raison, personnage, visibilité,
/// lancers prédéfinis.
#[component]
fn RollForm(
    campaign: CampaignId,
    side: DiceSide,
    rules: RwSignal<Option<DiceRules>>,
    characters: Signal<Vec<RollAs>>,
    on_rolled: impl Fn(DiceRollView) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let expression = RwSignal::new(String::new());
    let label = RwSignal::new(String::new());
    let character = RwSignal::new(None::<CharacterId>);
    // Le joueur a choisi lui-même dans « Pour » : on ne choisit plus à sa place.
    let character_chosen = RwSignal::new(false);
    let private = RwSignal::new(false);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let private_allowed = Memo::new(move |_| {
        side == DiceSide::Gm
            || rules.with(|rules| rules.as_ref().is_some_and(|r| r.players_roll_privately))
    });
    // Le MJ vient d'interdire les lancers privés, ou le personnage choisi
    // n'est plus disponible.
    Effect::new(move |_| {
        if !private_allowed.get() && private.get_untracked() {
            private.set(false);
        }
    });
    Effect::new(move |_| {
        let available = characters.with(|list| {
            character
                .get_untracked()
                .is_none_or(|id| list.iter().any(|c| c.id == id))
        });
        if !available {
            character.set(None);
        }
        // Un joueur qui n'a qu'un personnage lance pour lui, sauf s'il en a
        // décidé autrement.
        if side == DiceSide::Player && !character_chosen.get_untracked() {
            let only = characters.with(|list| (list.len() == 1).then(|| list[0].id));
            if only.is_some() && character.get_untracked().is_none() {
                character.set(only);
            }
        }
    });

    // Ce que donnera la saisie, vérifié sur place par le même moteur que le
    // serveur.
    let preview = Memo::new(move |_| {
        expression.with(|text| {
            (!text.trim().is_empty()).then(|| {
                Expression::parse(text)
                    .map(|parsed| (parsed.to_string(), parsed.bounds()))
                    .map_err(|error| error.to_string())
            })
        })
    });
    let server_error = Memo::new(move |_| {
        errors.with(|errors| {
            errors
                .iter()
                .find(|error| error.field == "expression")
                .map(|error| error.message.clone())
        })
    });

    let send = move |text: String, reason: String| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let draft = RollDraft {
            expression: text,
            label: reason,
            visibility: if private.get_untracked() {
                RollVisibility::Private
            } else {
                RollVisibility::Public
            },
            character: character.get_untracked(),
        };
        let draft = match draft.normalized() {
            Ok((draft, _)) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, DiceRollView>(&side.rolls(campaign), &draft).await {
                Ok(roll) => on_rolled(roll),
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
            busy.set(false);
        });
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        send(expression.get_untracked(), label.get_untracked());
    };

    let presets = Memo::new(move |_| {
        rules.with(|rules| {
            rules
                .as_ref()
                .map(|rules| rules.presets.clone())
                .unwrap_or_default()
        })
    });

    view! {
        <form class="form dice-form" on:submit=submit>
            <div class="dice-buttons" role="group" aria-label="Ajouter un dé">
                {STANDARD_DICE
                    .into_iter()
                    .map(|sides| view! {
                        <button
                            type="button"
                            class=format!("die-button {}", shape(sides))
                            title=format!("Ajouter un dé à {sides} faces")
                            on:click=move |_| expression.update(|text| *text = jdr_dice::add_die(text, sides))
                        >
                            <span>{format!("d{sides}")}</span>
                        </button>
                    })
                    .collect_view()}
            </div>
            <div class="dice-quick">
                <button
                    type="button"
                    class="button button-small"
                    title="Retirer 1 au résultat"
                    on:click=move |_| expression.update(|text| *text = jdr_dice::add_modifier(text, -1))
                >
                    "−1"
                </button>
                <button
                    type="button"
                    class="button button-small"
                    title="Ajouter 1 au résultat"
                    on:click=move |_| expression.update(|text| *text = jdr_dice::add_modifier(text, 1))
                >
                    "+1"
                </button>
                <button
                    type="button"
                    class="button button-small"
                    title="Deux d20, le meilleur compte"
                    on:click=move |_| expression.update(|text| *text = jdr_dice::advantage(text, true))
                >
                    "Avantage"
                </button>
                <button
                    type="button"
                    class="button button-small"
                    title="Deux d20, le plus faible compte"
                    on:click=move |_| expression.update(|text| *text = jdr_dice::advantage(text, false))
                >
                    "Désavantage"
                </button>
                <button
                    type="button"
                    class="button button-small"
                    on:click=move |_| expression.set(String::new())
                >
                    "Effacer"
                </button>
            </div>
            <label class="field">
                <span class="field-label">"Lancer"</span>
                <input
                    type="text"
                    class="input input-dice"
                    class:invalid=move || matches!(preview.get(), Some(Err(_))) || server_error.with(Option::is_some)
                    name="expression"
                    placeholder="1d20+5"
                    autocomplete="off"
                    spellcheck="false"
                    bind:value=expression
                />
                {move || match preview.get() {
                    None => view! {
                        <span class="field-hint">
                            "Exemples : 3d8+5, 2d20kh1 (le meilleur de deux), 4d6dl1 (sans le plus "
                            "faible), 3d6! (explosifs), 5d10>=8 (nombre de réussites)."
                        </span>
                    }
                    .into_any(),
                    Some(Ok((canonical, bounds))) => view! {
                        <span class="field-hint dice-preview">
                            <code>{canonical}</code>
                            {match bounds {
                                Some((min, max)) => format!(" · de {min} à {max}"),
                                None => " · sans maximum (dés explosifs)".to_owned(),
                            }}
                        </span>
                    }
                    .into_any(),
                    Some(Err(message)) => view! { <span class="field-error">{message}</span> }.into_any(),
                }}
                {move || server_error.get().filter(|_| !matches!(preview.get(), Some(Err(_)))).map(|message| view! {
                    <span class="field-error">{message}</span>
                })}
            </label>
            <TextField
                label="Raison (facultatif)"
                name="label"
                value=label
                errors=errors
                placeholder="Attaque, Perception…"
            />
            <Show when=move || characters.with(|list| !list.is_empty())>
                <label class="field">
                    <span class="field-label">"Pour"</span>
                    <select
                        class="input"
                        on:change=move |ev| {
                            character_chosen.set(true);
                            character.set(event_target_value(&ev).parse().ok());
                        }
                        prop:value=move || character.get().map(|id| id.to_string()).unwrap_or_default()
                    >
                        <option value="">"Personne en particulier"</option>
                        {move || characters.get().into_iter().map(|c| view! {
                            <option value=c.id.to_string()>{c.name}</option>
                        }).collect_view()}
                    </select>
                </label>
            </Show>
            <Show when=move || private_allowed.get()>
                <label class="choice">
                    <input type="checkbox" bind:checked=private />
                    <span class="choice-text">
                        {match side {
                            DiceSide::Gm => "Lancer secret",
                            DiceSide::Player => "Lancer privé",
                        }}
                        <span class="choice-hint">
                            {match side {
                                DiceSide::Gm => "Vous seul voyez le résultat.",
                                DiceSide::Player => "Seuls vous et le maître du jeu voyez le résultat.",
                            }}
                        </span>
                    </span>
                </label>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Lancer"
                </button>
            </div>
        </form>
        <Show when=move || presets.with(|list| !list.is_empty())>
            <div class="dice-presets">
                <span class="field-label">"Lancers prédéfinis"</span>
                <div class="dice-preset-list">
                    {move || presets.get().into_iter().map(|preset: DicePreset| {
                        let DicePreset { name, expression: formula, for_players } = preset;
                        let title = (!for_players).then_some("Réservé au MJ : les joueurs ne voient pas ce bouton.");
                        let (reason, text) = (name.clone(), formula.clone());
                        view! {
                            <button
                                type="button"
                                class="button button-small dice-preset"
                                class:dice-preset-gm={!for_players}
                                title=title
                                disabled=move || busy.get()
                                on:click=move |_| send(text.clone(), reason.clone())
                            >
                                {name}
                                <code>{formula}</code>
                            </button>
                        }
                    }).collect_view()}
                </div>
            </div>
        </Show>
    }
}

/// Classe de forme d'un dé, selon son nombre de faces.
fn shape(sides: u32) -> &'static str {
    match sides {
        2 => "d2",
        4 => "d4",
        6 => "d6",
        8 => "d8",
        10 => "d10",
        12 => "d12",
        20 => "d20",
        100 => "d100",
        _ => "dx",
    }
}

fn die_class(die: &Die, sides: u32) -> String {
    let mut class = format!("die {}", shape(sides));
    if !die.kept {
        class.push_str(" die-dropped");
    }
    if die.extra {
        class.push_str(" die-extra");
    }
    match die.success {
        Some(true) => class.push_str(" die-success"),
        Some(false) => class.push_str(" die-failure"),
        None => {}
    }
    if die.kept && die.success.is_none() {
        if die.value == sides {
            class.push_str(" die-max");
        } else if die.value == 1 {
            class.push_str(" die-min");
        }
    }
    class
}

fn die_title(die: &Die, sides: u32) -> String {
    let mut title = format!("{} sur un d{sides}", die.value);
    if die.extra {
        title.push_str(", dé ajouté par l'explosion");
    }
    if !die.kept {
        title.push_str(", écarté");
    }
    match die.success {
        Some(true) => title.push_str(", réussite"),
        Some(false) => title.push_str(", échec"),
        None => {}
    }
    title
}

/// Le dernier lancer, en grand. Chaque nouveau résultat remonte ce composant,
/// ce qui rejoue l'animation des dés.
#[component]
fn RollResult(roll: DiceRollView) -> impl IntoView {
    let mut index = 0_u32;
    let terms = roll
        .roll
        .terms
        .iter()
        .enumerate()
        .map(|(position, term)| {
            let sign = (position > 0 || term.sign == Sign::Minus).then(|| {
                view! {
                    <span class="roll-sign">{if term.sign == Sign::Minus { "−" } else { "+" }}</span>
                }
            });
            let body = match &term.kind {
                RolledKind::Dice { dice, results } => results
                    .iter()
                    .map(|die| {
                        let style = format!("--i: {index}");
                        index += 1;
                        view! {
                            <span class=die_class(die, dice.sides) style=style title=die_title(die, dice.sides)>
                                <span class="die-value">{die.value}</span>
                            </span>
                        }
                    })
                    .collect_view()
                    .into_any(),
                RolledKind::Constant { value } => {
                    view! { <span class="roll-constant">{*value}</span> }.into_any()
                }
            };
            view! { {sign} {body} }
        })
        .collect_view();
    let successes =
        roll.roll.terms.iter().any(
            |term| matches!(&term.kind, RolledKind::Dice { dice, .. } if dice.success.is_some()),
        );
    view! {
        <div class="roll-result" role="status" aria-live="polite">
            <div class="roll-dice">{terms}</div>
            <div class="roll-total" style=format!("--n: {index}")>
                <span class="roll-total-value">{roll.roll.total}</span>
                {successes.then(|| view! { <span class="roll-total-unit">" réussite(s)"</span> })}
            </div>
            <div class="roll-caption">
                <code>{roll.roll.expression.clone()}</code>
                {(!roll.label.is_empty()).then(|| format!(" · {}", roll.label))}
                {(roll.visibility == RollVisibility::Private).then_some(" · privé")}
            </div>
        </div>
    }
}

/// Une ligne de l'historique de la table.
#[component]
fn RollEntry(roll: DiceRollView) -> impl IntoView {
    let who = match &roll.character_name {
        Some(character) => format!("{character} ({})", roll.roller_name),
        None => roll.roller_name.clone(),
    };
    let detail = roll
        .roll
        .terms
        .iter()
        .enumerate()
        .map(|(position, term)| {
            let sign = (position > 0 || term.sign == Sign::Minus)
                .then(|| if term.sign == Sign::Minus { " − " } else { " + " });
            let body = match &term.kind {
                RolledKind::Dice { dice, results } => {
                    let dice = *dice;
                    view! {
                        <span class="mini-dice">
                            {results.iter().map(|die| view! {
                                <span class="mini-die" class:mini-dropped={!die.kept} class:mini-success={die.success == Some(true)} title=die_title(die, dice.sides)>
                                    {die.value}
                                </span>
                            }).collect_view()}
                        </span>
                    }
                    .into_any()
                }
                RolledKind::Constant { value } => view! { <span>{*value}</span> }.into_any(),
            };
            view! { {sign} {body} }
        })
        .collect_view();
    let secret = roll.visibility == RollVisibility::Private;
    view! {
        <li class="roll-entry" class:roll-mine=roll.mine class:roll-by-gm=roll.by_gm>
            <div class="roll-entry-head">
                <span class="roll-who">{who}</span>
                {(!roll.label.is_empty()).then(|| view! { <span class="roll-label">{roll.label.clone()}</span> })}
                {secret.then(|| view! {
                    <span class="badge badge-private">{if roll.by_gm { "secret" } else { "privé" }}</span>
                })}
                <time class="roll-time" datetime=roll.created_at.to_rfc3339()>
                    {js::format_time(&roll.created_at.to_rfc3339())}
                </time>
            </div>
            <div class="roll-entry-body">
                <code class="roll-expression">{roll.roll.expression.clone()}</code>
                <span class="roll-detail">{detail}</span>
                <strong class="roll-entry-total">{roll.roll.total}</strong>
            </div>
        </li>
    }
}

/// Ligne de l'éditeur de lancers prédéfinis.
#[derive(Debug, Clone, Copy)]
struct PresetRow {
    key: u32,
    name: RwSignal<String>,
    expression: RwSignal<String>,
    for_players: RwSignal<bool>,
}

/// Règles de lancer du MJ : lancers prédéfinis et lancers privés des
/// joueurs.
#[component]
fn RulesPanel(campaign: CampaignId, rules: RwSignal<Option<DiceRules>>) -> impl IntoView {
    let auth = use_auth();
    let rows = RwSignal::new(Vec::<PresetRow>::new());
    let players_private = RwSignal::new(true);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let next_key = StoredValue::new(0_u32);
    // L'éditeur reprend les règles enregistrées une seule fois, puis après
    // chaque enregistrement : un rafraîchissement n'écrase pas une saisie.
    let filled = StoredValue::new(false);

    let new_row = move |preset: DicePreset| {
        let key = next_key.get_value();
        next_key.set_value(key + 1);
        PresetRow {
            key,
            name: RwSignal::new(preset.name),
            expression: RwSignal::new(preset.expression),
            for_players: RwSignal::new(preset.for_players),
        }
    };
    let fill = move |from: &DiceRules| {
        rows.set(from.presets.iter().cloned().map(new_row).collect());
        players_private.set(from.players_roll_privately);
    };
    // Les signaux des lignes sont rattachés au composant : créés sous l'Effect,
    // ils seraient libérés à sa réexécution suivante (règles rechargées).
    let owner = Owner::current();
    Effect::new(move |_| {
        rules.with(|current| {
            if let Some(current) = current
                && !filled.get_value()
            {
                filled.set_value(true);
                match &owner {
                    Some(owner) => owner.with(|| fill(current)),
                    None => fill(current),
                }
            }
        });
    });

    let add = move |_| {
        saved.set(false);
        rows.update(|list| {
            list.push(new_row(DicePreset {
                name: String::new(),
                expression: String::new(),
                for_players: true,
            }));
        });
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        saved.set(false);
        let draft = DiceRules {
            presets: rows.with_untracked(|list| {
                list.iter()
                    .map(|row| DicePreset {
                        name: row.name.get_untracked(),
                        expression: row.expression.get_untracked(),
                        for_players: row.for_players.get_untracked(),
                    })
                    .collect()
            }),
            players_roll_privately: players_private.get_untracked(),
        };
        let draft = match draft.normalized() {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            match api::put::<_, DiceRules>(&routes::campaign_dice_rules(campaign), &draft).await {
                Ok(stored) => {
                    fill(&stored);
                    rules.set(Some(stored));
                    saved.set(true);
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
            busy.set(false);
        });
    };

    // Erreur d'un champ d'une ligne, d'après sa position actuelle.
    let row_error = move |key: u32, part: &'static str| {
        move || {
            let position = rows.with(|list| list.iter().position(|row| row.key == key))?;
            let field = format!("presets.{position}.{part}");
            errors.with(|errors| {
                errors
                    .iter()
                    .find(|error| error.field == field)
                    .map(|error| error.message.clone())
            })
        }
    };

    view! {
        <div class="panel">
            <h2>"Règles de lancer"</h2>
            <Show when=move || rules.with(Option::is_none)>
                <Loading />
            </Show>
            <form class="form" on:submit=submit>
                <p class="field-hint">
                    "Les lancers prédéfinis s'affichent en boutons, pour les lancer d'un clic. "
                    "Décochez « Joueurs » pour en garder un pour vous."
                </p>
                <ul class="preset-editor">
                    <For
                        each=move || rows.get()
                        key=|row| row.key
                        children=move |row: PresetRow| {
                            let name_error = row_error(row.key, "name");
                            let expression_error = row_error(row.key, "expression");
                            view! {
                                <li class="preset-row">
                                    <label class="field">
                                        <span class="field-label">"Nom"</span>
                                        <input
                                            type="text"
                                            class="input"
                                            class:invalid=move || name_error().is_some()
                                            placeholder="Attaque à l'épée"
                                            bind:value=row.name
                                        />
                                        {move || name_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                    </label>
                                    <label class="field">
                                        <span class="field-label">"Lancer"</span>
                                        <input
                                            type="text"
                                            class="input input-dice"
                                            class:invalid=move || expression_error().is_some()
                                            placeholder="1d20+5"
                                            spellcheck="false"
                                            bind:value=row.expression
                                        />
                                        {move || expression_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                    </label>
                                    <label class="choice preset-players">
                                        <input type="checkbox" bind:checked=row.for_players />
                                        <span class="choice-text">"Joueurs"</span>
                                    </label>
                                    <button
                                        type="button"
                                        class="button button-small"
                                        title="Retirer ce lancer"
                                        on:click=move |_| {
                                            saved.set(false);
                                            rows.update(|list| list.retain(|other| other.key != row.key));
                                        }
                                    >
                                        "Retirer"
                                    </button>
                                </li>
                            }
                        }
                    />
                </ul>
                {move || errors.with(|errors| {
                    errors.iter().find(|e| e.field == "presets").map(|e| view! {
                        <p class="field-error">{e.message.clone()}</p>
                    })
                })}
                <button type="button" class="button button-small" on:click=add>
                    "Ajouter un lancer prédéfini"
                </button>
                <label class="choice">
                    <input type="checkbox" bind:checked=players_private />
                    <span class="choice-text">
                        "Lancers privés des joueurs"
                        <span class="choice-hint">
                            "Un joueur peut lancer pour vous seul : les autres joueurs ne voient pas le résultat."
                        </span>
                    </span>
                </label>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <div class="form-actions">
                    <button type="submit" class="button button-primary" disabled=move || busy.get()>
                        "Enregistrer les règles"
                    </button>
                    <Show when=move || saved.get()>
                        <span class="save-state">"Enregistré"</span>
                    </Show>
                </div>
            </form>
        </div>
    }
}
