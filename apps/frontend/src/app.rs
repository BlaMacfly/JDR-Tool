//! Structure générale de l'interface : en-tête, navigation, pied de page.

use jdr_shared::{Health, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::{A, Route, Router, Routes};
use leptos_router::path;

use crate::api::{self, Load};
use crate::audio::Audio;
use crate::auth::Auth;
use crate::pages::backups::BackupsPage;
use crate::pages::campaign::CampaignPage;
use crate::pages::gm::GmSpace;
use crate::pages::help::HelpPage;
use crate::pages::home::Home;
use crate::pages::library::LibraryPage;
use crate::pages::map_bench::MapBenchPage;
use crate::pages::player::PlayerSpace;
use crate::pages::player_campaign::PlayerCampaignPage;
use crate::pages::preferences::PreferencesPage;
use crate::pages::settings::GmSettingsPage;

#[component]
pub fn App() -> impl IntoView {
    Auth::provide();
    Audio::provide();

    view! {
        <Router>
            <div class="app">
                <Header />
                <main class="app-main">
                    <Routes fallback=|| view! { <NotFound /> }>
                        <Route path=path!("/") view=Home />
                        <Route path=path!("/mj") view=GmSpace />
                        <Route path=path!("/mj/reglages") view=GmSettingsPage />
                        <Route path=path!("/mj/sauvegardes") view=BackupsPage />
                        <Route path=path!("/mj/packs") view=LibraryPage />
                        <Route path=path!("/mj/campagnes/:id") view=CampaignPage />
                        <Route path=path!("/joueur") view=PlayerSpace />
                        <Route path=path!("/joueur/campagnes/:id") view=PlayerCampaignPage />
                        <Route path=path!("/reglages") view=PreferencesPage />
                        <Route path=path!("/aide") view=HelpPage />
                        <Route path=path!("/banc/cartes") view=MapBenchPage />
                    </Routes>
                </main>
                <Footer />
            </div>
        </Router>
    }
}

#[component]
fn Header() -> impl IntoView {
    view! {
        <header class="app-header">
            <A href="/" attr:class="brand">
                <img class="brand-logo" src="/assets/logo-96.png" alt="" width="40" height="40" />
                <span class="brand-name">"JDR Tool"</span>
            </A>
            <nav class="app-nav" aria-label="Navigation principale">
                <A href="/mj">"Maître du jeu"</A>
                <A href="/joueur">"Joueur"</A>
                <A href="/reglages" attr:title="Son et réglages de cet appareil">"Réglages"</A>
                <A href="/aide" attr:title="Guides du maître du jeu et du joueur">"Aide"</A>
            </nav>
        </header>
    }
}

/// Pied de page : indique si le serveur répond, et sa version.
#[component]
fn Footer() -> impl IntoView {
    let health = RwSignal::new(Load::<Health>::Loading);
    spawn_local(async move {
        health.set(api::get(routes::HEALTH).await.into());
    });

    view! {
        <footer class="app-footer">
            {move || match health.get() {
                Load::Loading => view! { <span class="server-state">"Connexion au serveur…"</span> }.into_any(),
                Load::Ready(health) => view! {
                    <span class="server-state server-ok">
                        {format!("{} {} — serveur connecté", health.name, health.version)}
                    </span>
                }
                .into_any(),
                Load::Failed(error) => view! {
                    <span class="server-state server-down" role="alert">{error.message}</span>
                }
                .into_any(),
            }}
        </footer>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    view! {
        <section class="page page-narrow">
            <h1>"Page introuvable"</h1>
            <p class="lead">"Cette page n'existe pas dans le grimoire."</p>
            <A href="/" attr:class="button">"Retour à l'accueil"</A>
        </section>
    }
}
