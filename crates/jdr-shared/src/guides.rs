//! Les guides d'utilisation (`docs/GUIDE_MJ.md`, `docs/GUIDE_JOUEUR.md`),
//! intégrés à l'interface à la compilation : la page « Aide » fonctionne hors
//! ligne et ne peut pas diverger des guides du dépôt.
//!
//! Le Markdown des guides est volontairement simple ; ce module en lit le
//! sous-ensemble utilisé (titres, paragraphes, listes, gras, code) et rend des
//! blocs que l'interface affiche sans jamais injecter de HTML.

/// Un guide de l'aide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guide {
    /// Le guide du maître du jeu.
    Gm,
    /// Le guide du joueur.
    Player,
}

impl Guide {
    /// Tous les guides, dans l'ordre de l'aide.
    pub const ALL: [Guide; 2] = [Guide::Gm, Guide::Player];

    /// Code du guide dans l'adresse de la page (`/aide?guide=…`).
    pub fn code(self) -> &'static str {
        match self {
            Guide::Gm => "mj",
            Guide::Player => "joueur",
        }
    }

    /// Le guide d'un code d'adresse ; le guide du MJ par défaut.
    pub fn from_code(code: &str) -> Guide {
        match code {
            "joueur" => Guide::Player,
            _ => Guide::Gm,
        }
    }

    /// Nom court, pour l'onglet de l'aide.
    pub fn label(self) -> &'static str {
        match self {
            Guide::Gm => "Maître du jeu",
            Guide::Player => "Joueur",
        }
    }

    /// Le texte Markdown du guide.
    pub fn source(self) -> &'static str {
        match self {
            Guide::Gm => include_str!("../../../docs/GUIDE_MJ.md"),
            Guide::Player => include_str!("../../../docs/GUIDE_JOUEUR.md"),
        }
    }

    /// Le guide découpé en blocs.
    pub fn blocks(self) -> Vec<Block> {
        parse(self.source())
    }
}

/// Un morceau de texte d'une ligne de paragraphe ou de liste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    /// Texte ordinaire.
    Text(String),
    /// Texte en gras (`**…**`).
    Strong(String),
    /// Code, commande ou exemple à saisir (`` `…` ``).
    Code(String),
}

/// Un bloc du guide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// Titre de niveau 1 à 3, avec un identifiant d'ancre unique.
    Heading { level: u8, id: String, text: String },
    /// Paragraphe.
    Paragraph(Vec<Inline>),
    /// Liste à puces, ou numérotée si `ordered`.
    List {
        ordered: bool,
        items: Vec<Vec<Inline>>,
    },
}

/// Lit le Markdown simple des guides.
pub fn parse(source: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<String> = Vec::new();
    // Liste en cours : numérotée ?, éléments (lignes de chaque élément).
    let mut list: Option<(bool, Vec<Vec<String>>)> = None;
    let mut ids: Vec<String> = Vec::new();

    fn flush_paragraph(blocks: &mut Vec<Block>, paragraph: &mut Vec<String>) {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(inlines(&paragraph.join(" "))));
            paragraph.clear();
        }
    }
    fn flush_list(blocks: &mut Vec<Block>, list: &mut Option<(bool, Vec<Vec<String>>)>) {
        if let Some((ordered, items)) = list.take() {
            blocks.push(Block::List {
                ordered,
                items: items
                    .iter()
                    .map(|lines| inlines(&lines.join(" ")))
                    .collect(),
            });
        }
    }

    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush_paragraph(&mut blocks, &mut paragraph);
            flush_list(&mut blocks, &mut list);
            continue;
        }

        if let Some((level, text)) = heading(trimmed) {
            flush_paragraph(&mut blocks, &mut paragraph);
            flush_list(&mut blocks, &mut list);
            let id = unique_id(&slug(text), &mut ids);
            blocks.push(Block::Heading {
                level,
                id,
                text: text.to_owned(),
            });
            continue;
        }

        let indented = line.starts_with(' ');
        if !indented && let Some((ordered, text)) = list_item(trimmed) {
            flush_paragraph(&mut blocks, &mut paragraph);
            match &mut list {
                Some((current, items)) if *current == ordered => items.push(vec![text.to_owned()]),
                _ => {
                    flush_list(&mut blocks, &mut list);
                    list = Some((ordered, vec![vec![text.to_owned()]]));
                }
            }
            continue;
        }

        // Suite d'un élément de liste (ligne indentée), ou de paragraphe.
        match &mut list {
            Some((_, items)) if indented => {
                if let Some(last) = items.last_mut() {
                    last.push(trimmed.to_owned());
                }
            }
            _ => {
                flush_list(&mut blocks, &mut list);
                paragraph.push(trimmed.to_owned());
            }
        }
    }
    flush_paragraph(&mut blocks, &mut paragraph);
    flush_list(&mut blocks, &mut list);
    blocks
}

/// `# Titre`, `## Titre`, `### Titre`.
fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=3).contains(&hashes) {
        return None;
    }
    let text = line[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, text.trim()))
}

/// `- élément` ou `1. élément`.
fn list_item(line: &str) -> Option<(bool, &str)> {
    if let Some(text) = line.strip_prefix("- ") {
        return Some((false, text));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        return line[digits..].strip_prefix(". ").map(|text| (true, text));
    }
    None
}

/// Découpe le gras et le code d'une ligne. Un délimiteur sans fermeture reste
/// du texte.
fn inlines(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let found = if let Some(after) = rest.strip_prefix("**") {
            after
                .find("**")
                .map(|end| (Inline::Strong(after[..end].to_owned()), &after[end + 2..]))
        } else if let Some(after) = rest.strip_prefix('`') {
            after
                .find('`')
                .map(|end| (Inline::Code(after[..end].to_owned()), &after[end + 1..]))
        } else {
            None
        };
        match found {
            Some((inline, after)) => {
                if !plain.is_empty() {
                    out.push(Inline::Text(std::mem::take(&mut plain)));
                }
                out.push(inline);
                rest = after;
            }
            None => {
                let mut chars = rest.chars();
                if let Some(c) = chars.next() {
                    plain.push(c);
                }
                rest = chars.as_str();
            }
        }
    }
    if !plain.is_empty() {
        out.push(Inline::Text(plain));
    }
    out
}

/// Identifiant d'ancre : minuscules, lettres et chiffres, tirets.
fn slug(text: &str) -> String {
    let mut slug = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "section".to_owned()
    } else {
        slug.to_owned()
    }
}

fn unique_id(base: &str, taken: &mut Vec<String>) -> String {
    let mut id = base.to_owned();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    taken.push(id.clone());
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_headings_paragraphs_and_lists() {
        let blocks = parse(
            "# Titre\n\nUn **gras** et du `code`,\nsur deux lignes.\n\n- un\n  suite\n- deux\n\n1. premier\n2. second\n",
        );
        assert_eq!(
            blocks,
            vec![
                Block::Heading {
                    level: 1,
                    id: "titre".into(),
                    text: "Titre".into()
                },
                Block::Paragraph(vec![
                    Inline::Text("Un ".into()),
                    Inline::Strong("gras".into()),
                    Inline::Text(" et du ".into()),
                    Inline::Code("code".into()),
                    Inline::Text(", sur deux lignes.".into()),
                ]),
                Block::List {
                    ordered: false,
                    items: vec![
                        vec![Inline::Text("un suite".into())],
                        vec![Inline::Text("deux".into())]
                    ]
                },
                Block::List {
                    ordered: true,
                    items: vec![
                        vec![Inline::Text("premier".into())],
                        vec![Inline::Text("second".into())]
                    ]
                },
            ]
        );
    }

    #[test]
    fn an_unclosed_marker_stays_text() {
        assert_eq!(
            inlines("2 ** 3 et `ouvert"),
            vec![Inline::Text("2 ** 3 et `ouvert".into())]
        );
    }

    #[test]
    fn anchors_are_readable_and_unique() {
        assert_eq!(slug("L'univers et les cartes"), "l-univers-et-les-cartes");
        let mut taken = Vec::new();
        assert_eq!(unique_id("des", &mut taken), "des");
        assert_eq!(unique_id("des", &mut taken), "des-2");
    }

    /// Les guides réels se lisent entièrement : un titre de niveau 1 en tête,
    /// des sections, et aucun délimiteur de gras ou de code orphelin (qui
    /// trahirait une faute de frappe dans le Markdown).
    #[test]
    fn the_real_guides_parse_cleanly() {
        for guide in Guide::ALL {
            let blocks = guide.blocks();
            assert!(
                matches!(blocks.first(), Some(Block::Heading { level: 1, .. })),
                "{guide:?} : pas de titre en tête"
            );
            let sections = blocks
                .iter()
                .filter(|b| matches!(b, Block::Heading { level: 2, .. }))
                .count();
            assert!(sections >= 5, "{guide:?} : {sections} sections");
            let texts = blocks.iter().flat_map(|block| match block {
                Block::Paragraph(line) => vec![line.clone()],
                Block::List { items, .. } => items.clone(),
                Block::Heading { .. } => vec![],
            });
            for line in texts {
                for inline in line {
                    if let Inline::Text(text) = inline {
                        assert!(
                            !text.contains("**") && !text.contains('`'),
                            "{guide:?} : délimiteur orphelin dans « {text} »"
                        );
                    }
                }
            }
            assert_eq!(Guide::from_code(guide.code()), guide);
        }
    }
}
