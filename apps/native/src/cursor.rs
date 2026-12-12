//! Curseur animé de l'application de bureau (Windows, Linux).
//!
//! Les images sont dessinées par `scripts/make-cursor.py` : une pointe en or
//! sertie d'une gemme arcanique, que parcourt un reflet irisé. Une fenêtre web
//! n'accepte pas de curseur animé (`.ani`) : le script injecté fait défiler les
//! images en changeant le curseur de la page, par pas de [`FRAME_MS`].
//!
//! Le curseur s'applique partout où la page n'en impose pas un autre : les
//! liens et boutons gardent la main, les champs de saisie la barre de texte,
//! la carte ses curseurs de déplacement. Le simple navigateur et Android
//! gardent le curseur du système.
//!
//! Coût : changer le curseur de la racine fait recalculer les styles de toute
//! la page (le curseur s'hérite), environ 3 ms par image pour 1 000 éléments
//! dans WebView2. L'animation ne tourne donc que pendant que la souris bouge
//! (et [`IDLE_MS`] après), jamais sur une page de plus de [`ELEMENTS_MAX`]
//! éléments, ni fenêtre cachée, ni quand le système demande de réduire les
//! animations : le curseur reste alors affiché, sans reflet.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// Durée d'une image de l'animation.
const FRAME_MS: u32 = 110;
/// L'animation s'arrête quand la souris ne bouge plus depuis ce délai.
const IDLE_MS: u32 = 2000;
/// Au-delà, l'animation coûterait trop cher (voir plus haut).
const ELEMENTS_MAX: u32 = 2500;
/// Point actif (la pointe), en pixels de l'image de 32 px.
const HOTSPOT: (u32, u32) = (1, 1);

macro_rules! frames {
    ($($n:literal),* $(,)?) => {
        [$((
            include_bytes!(concat!("../curseur/curseur-32-", $n, ".png")).as_slice(),
            include_bytes!(concat!("../curseur/curseur-64-", $n, ".png")).as_slice(),
        )),*]
    };
}

/// Chaque image en 32 px (écrans à 100 %) et en 64 px (écrans à 200 %).
const FRAMES: [(&[u8], &[u8]); 12] = frames!(
    "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11"
);

fn data_urls(size: usize) -> String {
    let urls: Vec<String> = FRAMES
        .iter()
        .map(|frame| {
            let png = if size == 32 { frame.0 } else { frame.1 };
            format!("data:image/png;base64,{}", STANDARD.encode(png))
        })
        .collect();
    serde_json::to_string(&urls).unwrap_or_else(|_| "[]".to_owned())
}

/// Script injecté dans chaque page de la fenêtre.
pub fn script() -> String {
    let (x, y) = HOTSPOT;
    format!(
        r#"(function () {{
  if (window.top !== window || !window.CSS || !CSS.supports) return;
  var small = {small};
  var large = {large};
  var hot = " {x} {y}, auto";
  var kind = CSS.supports("cursor", "image-set(url(" + small[0] + ") 1x)" + hot) ? "image-set"
    : CSS.supports("cursor", "-webkit-image-set(url(" + small[0] + ") 1x)" + hot) ? "-webkit-image-set"
    : null;
  var values = small.map(function (url, i) {{
    return kind
      ? kind + '(url("' + url + '") 1x, url("' + large[i] + '") 2x)' + hot
      : 'url("' + url + '")' + hot;
  }});
  var style = document.createElement("style");
  style.id = "jdr-curseur";
  // Spécificité nulle (:where) : toute règle de la page l'emporte.
  style.textContent =
    ":where(html){{cursor:" + values[0] + "}}" +
    ":where(input:not([type=checkbox],[type=radio],[type=range],[type=button]," +
    "[type=submit],[type=reset],[type=color],[type=file],[type=image]),textarea," +
    "[contenteditable]:not([contenteditable=false])){{cursor:text}}";
  function install() {{
    var root = document.head || document.documentElement;
    if (!root) return false;
    root.appendChild(style);
    return true;
  }}
  if (!install()) document.addEventListener("DOMContentLoaded", install);
  if (window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  var frame = 0;
  var moved = 0;
  var elements = document.getElementsByTagName("*");
  addEventListener("pointermove", function () {{ moved = Date.now(); }}, {{ passive: true }});
  setInterval(function () {{
    if (document.hidden || !document.documentElement) return;
    if (Date.now() - moved > {IDLE_MS} || elements.length > {ELEMENTS_MAX}) return;
    frame = (frame + 1) % values.length;
    document.documentElement.style.cursor = values[frame];
  }}, {FRAME_MS});
}})();"#,
        small = data_urls(32),
        large = data_urls(64),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_is_a_png_of_the_right_size() {
        for (small, large) in FRAMES {
            for (png, size) in [(small, 32u32), (large, 64)] {
                assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
                // En-tête IHDR : largeur et hauteur.
                assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), size);
                assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), size);
            }
        }
        let script = script();
        assert_eq!(script.matches("data:image/png;base64,").count(), 24);
        assert!(script.contains(" 1 1, auto"));
    }
}
