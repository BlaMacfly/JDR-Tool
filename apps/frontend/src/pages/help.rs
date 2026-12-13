//! Aide : les guides du maître du jeu et du joueur, intégrés à l'interface
//! (voir `jdr_shared::guides`). Rendus bloc par bloc, sans HTML injecté.

use jdr_shared::guides::{Block, Guide, Inline};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;

#[component]
pub fn HelpPage() -> impl IntoView {
    let query = use_query_map();
    let guide =
        Memo::new(move |_| Guide::from_code(query.read().get("guide").as_deref().unwrap_or("")));

    view! {
        <section class="page help-page">
            <header class="page-header">
                <div>
                    <p class="kicker">"Aide"</p>
                    <h1>{move || title(guide.get())}</h1>
                </div>
            </header>

            <nav class="tabs" aria-label="Guides">
                {Guide::ALL
                    .into_iter()
                    .map(|choice| view! {
                        <a
                            class="tab"
                            href=format!("/aide?guide={}", choice.code())
                            aria-current=move || (guide.get() == choice).then_some("page")
                        >
                            {choice.label()}
                        </a>
                    })
                    .collect_view()}
            </nav>

            {move || {
                let blocks = guide.get().blocks();
                view! { <GuideView blocks /> }
            }}
        </section>
    }
}

/// Le titre de niveau 1 du guide, affiché en tête de page.
fn title(guide: Guide) -> String {
    guide
        .blocks()
        .into_iter()
        .find_map(|block| match block {
            Block::Heading { level: 1, text, .. } => Some(text),
            _ => None,
        })
        .unwrap_or_else(|| guide.label().to_owned())
}

#[component]
fn GuideView(blocks: Vec<Block>) -> impl IntoView {
    let sections: Vec<(String, String)> = blocks
        .iter()
        .filter_map(|block| match block {
            Block::Heading { level: 2, id, text } => Some((id.clone(), text.clone())),
            _ => None,
        })
        .collect();

    view! {
        <div class="help-layout">
            <nav class="panel help-toc" aria-label="Sommaire">
                <h2>"Sommaire"</h2>
                <ul>
                    {sections
                        .into_iter()
                        .map(|(id, text)| {
                            let target = id.clone();
                            view! {
                                <li>
                                    <a
                                        href=format!("#{id}")
                                        on:click=move |event| {
                                            // Le routeur ne fait pas défiler
                                            // vers une ancre : on s'en charge.
                                            event.prevent_default();
                                            if let Some(element) = document().get_element_by_id(&target) {
                                                element.scroll_into_view();
                                            }
                                        }
                                    >
                                        {text}
                                    </a>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            </nav>

            <article class="panel help-text">
                {blocks
                    .into_iter()
                    .filter(|block| !matches!(block, Block::Heading { level: 1, .. }))
                    .map(block_view)
                    .collect_view()}
            </article>
        </div>
    }
}

fn block_view(block: Block) -> AnyView {
    match block {
        Block::Heading { level: 2, id, text } => view! { <h2 id=id>{text}</h2> }.into_any(),
        Block::Heading { id, text, .. } => view! { <h3 id=id>{text}</h3> }.into_any(),
        Block::Paragraph(line) => view! { <p>{inline_views(line)}</p> }.into_any(),
        Block::List { ordered, items } => {
            let items = items
                .into_iter()
                .map(|line| view! { <li>{inline_views(line)}</li> })
                .collect_view();
            if ordered {
                view! { <ol>{items}</ol> }.into_any()
            } else {
                view! { <ul>{items}</ul> }.into_any()
            }
        }
    }
}

fn inline_views(line: Vec<Inline>) -> impl IntoView {
    line.into_iter()
        .map(|inline| match inline {
            Inline::Text(text) => text.into_any(),
            Inline::Strong(text) => view! { <strong>{text}</strong> }.into_any(),
            Inline::Code(text) => view! { <code>{text}</code> }.into_any(),
        })
        .collect_view()
}
