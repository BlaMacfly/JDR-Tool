//! Fiche complète d'un personnage dans l'interface : saisie (tous les champs
//! pour le MJ, ceux qu'il ouvre pour le joueur), affichage, et choix des
//! champs ouverts aux joueurs.

use jdr_core::{CharacterSheet, FieldError, SheetField, SheetFields, SheetSection, SheetValue};
use leptos::prelude::*;

use crate::components::{TextArea, TextField};

const FIELD_COUNT: usize = SheetField::ALL.len();

/// Champ rangé dans la fiche (pas le nom, le concept, la présentation ni le
/// portrait, gardés à part).
fn in_sheet(field: SheetField) -> bool {
    CharacterSheet::default().value(field).is_some()
}

/// Tous les champs de la fiche.
pub fn every_field() -> SheetFields {
    SheetField::ALL.into_iter().collect()
}

/// Saisie de la fiche : un texte par champ.
#[derive(Debug, Clone, Copy)]
pub struct SheetInputs([RwSignal<String>; FIELD_COUNT]);

impl SheetInputs {
    /// À créer au montage du composant, pas sous un `Effect` (ses signaux y
    /// seraient libérés à la réexécution suivante).
    pub fn new(sheet: &CharacterSheet) -> Self {
        Self(std::array::from_fn(|index| {
            RwSignal::new(sheet.field_text(SheetField::ALL[index]).unwrap_or_default())
        }))
    }

    pub fn input(self, field: SheetField) -> RwSignal<String> {
        self.0[field as usize]
    }

    /// Reprend les valeurs d'une fiche (après un enregistrement).
    pub fn set(self, sheet: &CharacterSheet) {
        for field in SheetField::ALL {
            if let Some(text) = sheet.field_text(field) {
                self.input(field).set(text);
            }
        }
    }

    /// La fiche saisie, à partir de `base` pour ce qui n'est pas saisi. Les
    /// nombres illisibles sont signalés ; le reste est validé par le cœur.
    pub fn read(self, base: &CharacterSheet) -> Result<CharacterSheet, Vec<FieldError>> {
        let mut sheet = base.clone();
        let mut errors = Vec::new();
        for field in SheetField::ALL.into_iter().filter(|field| in_sheet(*field)) {
            let text = self.input(field).get_untracked();
            if let Err(message) = sheet.set_field_text(field, &text) {
                errors.push(FieldError {
                    field: field.error_key().into(),
                    message,
                });
            }
        }
        if errors.is_empty() {
            Ok(sheet)
        } else {
            Err(errors)
        }
    }

    /// La saisie diffère de `sheet` (suivi réactif).
    pub fn differs(self, sheet: &CharacterSheet) -> bool {
        SheetField::ALL.into_iter().any(|field| {
            sheet
                .field_text(field)
                .is_some_and(|text| self.input(field).with(|value| *value != text))
        })
    }
}

fn field_input(
    field: SheetField,
    inputs: SheetInputs,
    errors: RwSignal<Vec<FieldError>>,
) -> AnyView {
    let value = inputs.input(field);
    let label = field.label();
    let name = field.error_key();
    match CharacterSheet::default().value(field) {
        Some(SheetValue::Text(_)) => view! {
            <div class="sheet-wide">
                <TextArea label=label name=name value=value errors=errors rows=4 />
            </div>
        }
        .into_any(),
        Some(SheetValue::List(_)) => view! {
            <TextArea label=label name=name value=value errors=errors rows=3 hint="Un élément par ligne." />
        }
        .into_any(),
        Some(SheetValue::Number(_)) => view! {
            <TextField label=label name=name value=value errors=errors placeholder="—" />
        }
        .into_any(),
        _ => view! { <TextField label=label name=name value=value errors=errors /> }.into_any(),
    }
}

/// Saisie de la fiche, partie par partie. `fields` : les champs à proposer
/// (tous pour le MJ, ceux qu'il ouvre pour le joueur).
#[component]
pub fn SheetEditor(
    inputs: SheetInputs,
    errors: RwSignal<Vec<FieldError>>,
    #[prop(into)] fields: Signal<SheetFields>,
) -> impl IntoView {
    SheetSection::ALL
        .into_iter()
        .map(|section| {
            let shown = Memo::new(move |_| {
                let fields = fields.get();
                section
                    .fields()
                    .filter(|field| in_sheet(*field) && fields.contains(*field))
                    .collect::<Vec<_>>()
            });
            view! {
                <Show when=move || shown.with(|shown| !shown.is_empty())>
                    <fieldset class="sheet-section">
                        <legend>{section.label()}</legend>
                        <div class="sheet-grid">
                            {move || shown
                                .get()
                                .into_iter()
                                .map(|field| field_input(field, inputs, errors))
                                .collect_view()}
                        </div>
                    </fieldset>
                </Show>
            }
        })
        .collect_view()
}

/// « 12500 » → « 12 500 » (espace fine insécable).
fn grouped(number: i64) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(digit);
    }
    if number < 0 { format!("−{out}") } else { out }
}

/// La fiche en lecture : seules les informations renseignées.
#[component]
pub fn SheetView(#[prop(into)] sheet: Signal<CharacterSheet>) -> impl IntoView {
    move || {
        sheet.with(|sheet| {
            SheetSection::ALL
                .into_iter()
                .filter_map(|section| {
                    let items: Vec<AnyView> = section
                        .fields()
                        .filter_map(|field| {
                            let value = sheet.value(field)?;
                            if value.is_empty() {
                                return None;
                            }
                            let label = field.label();
                            Some(match value {
                                SheetValue::Line(text) => view! {
                                    <div class="sheet-item"><dt>{label}</dt><dd>{text.to_owned()}</dd></div>
                                }
                                .into_any(),
                                SheetValue::Number(number) => view! {
                                    <div class="sheet-item"><dt>{label}</dt><dd>{number.map(grouped)}</dd></div>
                                }
                                .into_any(),
                                SheetValue::Text(text) => view! {
                                    <div class="sheet-item sheet-wide">
                                        <dt>{label}</dt>
                                        <dd class="prose">{text.to_owned()}</dd>
                                    </div>
                                }
                                .into_any(),
                                SheetValue::List(list) => view! {
                                    <div class="sheet-item sheet-wide">
                                        <dt>{label}</dt>
                                        <dd>
                                            <ul class="chips">
                                                {list.iter().map(|item| view! { <li class="chip">{item.clone()}</li> }).collect_view()}
                                            </ul>
                                        </dd>
                                    </div>
                                }
                                .into_any(),
                            })
                        })
                        .collect();
                    (!items.is_empty()).then(|| {
                        view! {
                            <section class="sheet-view-section">
                                <h4>{section.label()}</h4>
                                <dl class="sheet-view">{items}</dl>
                            </section>
                        }
                    })
                })
                .collect_view()
        })
    }
}

/// Choix des champs que les joueurs peuvent modifier.
#[component]
pub fn PlayerFieldsPicker(fields: RwSignal<SheetFields>) -> impl IntoView {
    view! {
        <div class="field-picker">
            <div class="form-actions">
                <button type="button" class="button button-small" on:click=move |_| fields.set(every_field())>
                    "Tout ouvrir"
                </button>
                <button type="button" class="button button-small" on:click=move |_| fields.set(SheetFields::presentation())>
                    "Présentation seulement"
                </button>
            </div>
            {SheetSection::ALL
                .into_iter()
                .map(|section| view! {
                    <fieldset class="field-picker-section">
                        <legend>{section.label()}</legend>
                        <div class="field-picker-grid">
                            {section
                                .fields()
                                .map(|field| view! {
                                    <label class="field-picker-choice">
                                        <input
                                            type="checkbox"
                                            prop:checked=move || fields.get().contains(field)
                                            on:change=move |ev| {
                                                let on = event_target_checked(&ev);
                                                fields.update(|fields| fields.set(field, on));
                                            }
                                        />
                                        <span>{field.label()}</span>
                                    </label>
                                })
                                .collect_view()}
                        </div>
                    </fieldset>
                })
                .collect_view()}
        </div>
    }
}
