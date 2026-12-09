//! Écran d'accueil : choix entre l'espace du MJ et l'espace du joueur.

use leptos::prelude::*;
use leptos_router::components::A;

#[component]
pub fn Home() -> impl IntoView {
    view! {
        <section class="home">
            <img
                class="home-logo"
                src="/assets/logo-640.webp"
                alt="JDR Tool"
                width="352"
                height="352"
            />
            <p class="home-tagline">
                "Créez vos univers, menez vos campagnes, jouez ensemble."
            </p>

            <div class="home-doors">
                <A href="/mj" attr:class="door door-gm">
                    <span class="door-kicker">"Espace"</span>
                    <span class="door-title">"Maître du jeu"</span>
                    <span class="door-text">
                        "Créer et administrer vos campagnes, préparer vos univers."
                    </span>
                </A>
                <A href="/joueur" attr:class="door door-player">
                    <span class="door-kicker">"Espace"</span>
                    <span class="door-title">"Joueur"</span>
                    <span class="door-text">
                        "Rejoindre une campagne avec le code fourni par votre MJ."
                    </span>
                </A>
            </div>
        </section>
    }
}
