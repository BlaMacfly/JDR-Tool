//! Application native JDR Tool (Windows, Linux, Android).
//!
//! Elle démarre le serveur JDR Tool sur la machine locale, puis affiche son
//! interface dans une fenêtre native. L'interface est exactement celle que
//! reçoit un navigateur : l'application n'a aucun chemin d'accès privilégié aux
//! données, tout passe par l'API du serveur.

use std::fs::{self, File, OpenOptions};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(desktop)]
mod cursor;

use jdr_server::{RunningServer, ServerConfig, StartError};
use tauri::{App, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

/// Port local utilisé de préférence.
///
/// Un port stable garde la même origine web (`http://127.0.0.1:17878`) d'un
/// lancement à l'autre, donc les mêmes réglages enregistrés par l'interface.
/// S'il est déjà pris, le système en attribue un autre.
const PREFERRED_PORT: u16 = 17878;

/// Taille au-delà de laquelle le journal est vidé au démarrage.
const LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Serveur local, conservé jusqu'à la fermeture de l'application.
struct LocalServer(Mutex<Option<RunningServer>>);

/// Dossier de données de l'application.
fn data_dir(app: &App) -> Result<PathBuf, String> {
    // Bureau : même dossier, et même variable d'environnement, que le binaire
    // `jdr-server`, pour que les deux partagent les mêmes campagnes.
    #[cfg(desktop)]
    {
        let _ = app;
        if let Some(dir) = std::env::var_os("JDR_DATA_DIR").filter(|dir| !dir.is_empty()) {
            return Ok(PathBuf::from(dir));
        }
        jdr_server::default_data_dir().ok_or_else(|| {
            "Impossible de déterminer le dossier de données de l'utilisateur.".to_owned()
        })
    }
    // Android : dossier privé attribué par le système à l'application.
    #[cfg(mobile)]
    {
        app.path()
            .app_data_dir()
            .map(|dir| dir.join("data"))
            .map_err(|error| format!("Dossier de données de l'application introuvable : {error}"))
    }
}

/// Écrit les journaux dans `jdr-tool.log`, à côté de la base de données : une
/// application fenêtrée n'a pas de console où les afficher.
fn init_logging(data_dir: &Path) {
    let open = || -> std::io::Result<File> {
        fs::create_dir_all(data_dir)?;
        let path = data_dir.join("jdr-tool.log");
        let oversized = fs::metadata(&path).is_ok_and(|meta| meta.len() > LOG_MAX_BYTES);
        OpenOptions::new()
            .create(true)
            .write(true)
            .append(!oversized)
            .truncate(oversized)
            .open(path)
    };

    // Sans journal, l'application fonctionne quand même.
    if let Ok(file) = open() {
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .try_init();
    }
}

/// Démarre le serveur local, sur le port préféré s'il est libre.
async fn start_local_server(data_dir: PathBuf) -> Result<RunningServer, String> {
    let config = |port| ServerConfig {
        bind: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        data_dir: data_dir.clone(),
        database_url: None,
        local_gm_login: true,
        share_ip: jdr_server::SHARE_ON_ALL_INTERFACES,
        tls: jdr_server::Tls::None,
        redirect_http: None,
    };

    match jdr_server::start(config(PREFERRED_PORT)).await {
        Ok(server) => Ok(server),
        Err(StartError::Bind { .. }) => {
            tracing::info!("port {PREFERRED_PORT} occupé : attribution d'un port libre");
            jdr_server::start(config(0))
                .await
                .map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Ouvre la fenêtre principale sur l'adresse donnée.
fn open_window(app: &App, url: WebviewUrl, init_script: Option<String>) -> tauri::Result<()> {
    let mut builder = WebviewWindowBuilder::new(app, "main", url);
    #[cfg(desktop)]
    {
        builder = builder
            .title("JDR Tool")
            .inner_size(1280.0, 820.0)
            .min_inner_size(420.0, 560.0);
    }
    if let Some(script) = init_script {
        builder = builder.initialization_script(script.as_str());
    }
    builder.build()?;
    Ok(())
}

/// Script injecté dans chaque page de la fenêtre.
///
/// Une partie rejointe (tunnel vers l'application d'un MJ) ou un serveur ouvert
/// par son adresse s'affichent dans cette même fenêtre, sous une autre
/// origine : leurs pages viennent du serveur du MJ, qui ne sait rien de cette
/// application. Le script y ajoute un bouton « Mon application » pour revenir
/// ici ; il ne fait rien sur les pages de l'application elle-même.
///
/// Le bouton révèle à la page distante l'adresse locale de l'application
/// (`127.0.0.1` et son port, celui par défaut le plus souvent) : le serveur
/// local refuse de toute façon les requêtes venues d'une autre origine.
fn return_button_script(home: &str) -> String {
    let home = home.trim_end_matches('/');
    // `serde_json` produit un littéral de chaîne JavaScript correctement échappé.
    let literal = serde_json::to_string(home).unwrap_or_else(|_| "\"\"".to_owned());
    format!(
        r#"(function () {{
  var home = {literal};
  if (window.top !== window || location.origin === home) return;
  if (location.protocol !== "http:" && location.protocol !== "https:") return;
  function add() {{
    if (document.getElementById("jdr-retour-application")) return;
    var link = document.createElement("a");
    link.id = "jdr-retour-application";
    link.href = home + "/";
    link.textContent = "\u21a9 Mon application";
    link.title = "Revenir à mon application JDR Tool";
    link.style.cssText = "position:fixed;right:12px;bottom:12px;z-index:2147483647;" +
      "padding:8px 14px;border-radius:999px;background:rgba(11,14,26,.92);" +
      "color:#e8e2d0;border:1px solid #b8955a;font:600 14px/1.2 system-ui,sans-serif;" +
      "text-decoration:none;box-shadow:0 2px 8px rgba(0,0,0,.5)";
    document.body.appendChild(link);
  }}
  if (document.body) add(); else document.addEventListener("DOMContentLoaded", add);
}})();"#
    )
}

/// Affiche la page de secours expliquant pourquoi l'application n'a pas démarré.
fn open_error_window(app: &App, message: &str) -> tauri::Result<()> {
    tracing::error!("démarrage impossible : {message}");
    // `serde_json` produit un littéral de chaîne JavaScript correctement échappé.
    let literal = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".to_owned());
    let script = format!("window.__JDR_STARTUP_ERROR__ = {literal};");
    open_window(app, WebviewUrl::App("index.html".into()), Some(script))
}

fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = match data_dir(app) {
        Ok(dir) => dir,
        Err(message) => return Ok(open_error_window(app, &message)?),
    };
    init_logging(&data_dir);

    match tauri::async_runtime::block_on(start_local_server(data_dir)) {
        Ok(server) => {
            #[allow(unused_mut)]
            let mut script = return_button_script(&server.url());
            // Bureau : curseur animé de JDR Tool (Android n'a pas de curseur).
            #[cfg(desktop)]
            script.push_str(&cursor::script());
            let url = server.url().parse()?;
            app.manage(LocalServer(Mutex::new(Some(server))));
            open_window(app, WebviewUrl::External(url), Some(script))?;
        }
        Err(message) => open_error_window(app, &message)?,
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Bureau : une seule instance. Un second lancement (double-clic sur le
    // raccourci alors que l'application est ouverte) ramène la fenêtre déjà
    // ouverte au lieu de démarrer un second serveur ; le plugin doit être
    // enregistré le premier.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }));
    builder
        .setup(setup)
        .build(tauri::generate_context!())
        .expect("échec de l'initialisation de l'application")
        .run(|handle, event| {
            if let RunEvent::Exit = event {
                // Arrêt propre : termine les requêtes en cours et ferme la base.
                let server = handle
                    .try_state::<LocalServer>()
                    .and_then(|state| state.0.lock().ok()?.take());
                if let Some(server) = server {
                    tauri::async_runtime::block_on(server.stop());
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_return_button_knows_the_way_home() {
        let script = return_button_script("http://127.0.0.1:17878/");
        assert!(
            script.contains(r#"var home = "http://127.0.0.1:17878";"#),
            "{script}"
        );
        assert!(script.contains("Mon application"));
        // Une adresse hostile ne sort pas de sa chaîne.
        let script = return_button_script(r#"http://x";alert(1);"#);
        assert!(
            script.contains(r#"var home = "http://x\";alert(1);";"#),
            "{script}"
        );
    }
}
