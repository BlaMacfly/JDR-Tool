//! Client de l'API du serveur.

use std::time::Duration;

use gloo_net::http::{Request, RequestBuilder, Response};
use jdr_core::ambiance::check_music_size;
use jdr_core::export::IMPORT_MAX_BYTES;
use jdr_core::image::check_byte_size;
use jdr_core::{AudioFormat, FieldError, ImageError, ImageFormat, MusicError};
use jdr_shared::{ApiError, ErrorCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Intervalle de relecture des écrans qui suivent l'autre côté de la table,
/// quand le canal temps réel est coupé (voir [`crate::live`]).
pub const REFRESH_EVERY: Duration = Duration::from_secs(5);

/// Échec d'un appel au serveur, prêt à être affiché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientError {
    pub message: String,
    /// Catégorie d'erreur renvoyée par le serveur, s'il a répondu.
    pub code: Option<ErrorCode>,
    /// Erreurs par champ renvoyées par la validation du serveur.
    pub fields: Vec<FieldError>,
}

impl ClientError {
    pub fn message(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
            fields: vec![],
        }
    }

    /// Vrai si le serveur a refusé faute de session (déconnexion, session expirée).
    pub fn is_unauthorized(&self) -> bool {
        self.code == Some(ErrorCode::Unauthorized)
    }

    fn unreachable(error: gloo_net::Error) -> Self {
        Self::message(format!("Le serveur est injoignable ({error})."))
    }

    fn unreadable(error: gloo_net::Error) -> Self {
        Self::message(format!("Réponse du serveur illisible ({error})."))
    }
}

/// État d'une donnée chargée depuis le serveur.
#[derive(Debug, Clone, PartialEq)]
pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(ClientError),
}

impl<T> From<Result<T, ClientError>> for Load<T> {
    fn from(result: Result<T, ClientError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Failed(error),
        }
    }
}

/// Transforme une réponse d'erreur HTTP en `ClientError`.
async fn check(response: Response) -> Result<Response, ClientError> {
    if response.ok() {
        return Ok(response);
    }
    let status = response.status();
    match response.json::<ApiError>().await {
        Ok(error) => Err(ClientError {
            message: error.message,
            code: Some(error.code),
            fields: error.fields,
        }),
        Err(_) => Err(ClientError::message(format!(
            "Le serveur a répondu par une erreur {status}."
        ))),
    }
}

async fn send(request: Request) -> Result<Response, ClientError> {
    let response = request.send().await.map_err(ClientError::unreachable)?;
    check(response).await
}

async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ClientError> {
    response.json().await.map_err(ClientError::unreadable)
}

fn with_body<B: Serialize>(builder: RequestBuilder, body: &B) -> Result<Request, ClientError> {
    builder.json(body).map_err(|error| {
        ClientError::message(format!("Requête impossible à construire ({error})."))
    })
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, ClientError> {
    let request = Request::get(path).build().map_err(|error| {
        ClientError::message(format!("Requête impossible à construire ({error})."))
    })?;
    decode(send(request).await?).await
}

pub async fn post<B: Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ClientError> {
    decode(send(with_body(Request::post(path), body)?).await?).await
}

pub async fn put<B: Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ClientError> {
    decode(send(with_body(Request::put(path), body)?).await?).await
}

pub async fn delete(path: &str) -> Result<(), ClientError> {
    let request = Request::delete(path).build().map_err(|error| {
        ClientError::message(format!("Requête impossible à construire ({error})."))
    })?;
    send(request).await.map(|_| ())
}

/// Envoie un corps JSON sans attendre de contenu en retour (réponse 204).
pub async fn send_json<B: Serialize>(builder: RequestBuilder, body: &B) -> Result<(), ClientError> {
    send(with_body(builder, body)?).await.map(|_| ())
}

pub async fn post_unit<B: Serialize>(path: &str, body: &B) -> Result<(), ClientError> {
    send_json(Request::post(path), body).await
}

pub async fn put_unit<B: Serialize>(path: &str, body: &B) -> Result<(), ClientError> {
    send_json(Request::put(path), body).await
}

pub async fn delete_with<B: Serialize>(path: &str, body: &B) -> Result<(), ClientError> {
    send_json(Request::delete(path), body).await
}

/// `DELETE` avec un corps JSON, quand le serveur renvoie l'état qui en résulte.
pub async fn delete_returning<B: Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ClientError> {
    decode(send(with_body(Request::delete(path), body)?).await?).await
}

/// Envoie une image choisie par l'utilisateur (`PUT`, le fichier tel quel en
/// corps, son type en `Content-Type`).
///
/// Le format et le poids sont vérifiés ici d'abord, pour répondre aussitôt
/// sans envoyer 10 Mo pour rien ; le serveur refait toutes les vérifications.
pub async fn upload_image<T: DeserializeOwned>(
    path: &str,
    file: &web_sys::File,
) -> Result<T, ClientError> {
    let media_type = file.type_();
    let format = ImageFormat::from_media_type(&media_type)
        .ok_or_else(|| ClientError::message(ImageError::UnsupportedFormat.to_string()))?;
    // La taille d'un `File` est un nombre JavaScript, entier et positif.
    check_byte_size(file.size() as u64).map_err(|error| ClientError::message(error.to_string()))?;
    let request = Request::put(path)
        .header("Content-Type", format.media_type())
        .body(file.clone())
        .map_err(|error| {
            ClientError::message(format!("Requête impossible à construire ({error})."))
        })?;
    let response = send(request).await.map_err(field_reason)?;
    decode(response).await
}

/// Envoie une musique choisie par l'utilisateur (`POST`, le fichier tel quel
/// en corps, son type en `Content-Type`). Le type vient du système, ou à
/// défaut de l'extension ; le serveur reconnaît le vrai format au contenu.
pub async fn upload_audio<T: DeserializeOwned>(
    path: &str,
    file: &web_sys::File,
) -> Result<T, ClientError> {
    let format = AudioFormat::from_media_type(&file.type_())
        .or_else(|| AudioFormat::from_file_name(&file.name()))
        .ok_or_else(|| ClientError::message(MusicError::UnsupportedFormat.to_string()))?;
    // La taille d'un `File` est un nombre JavaScript, entier et positif.
    check_music_size(file.size() as u64)
        .map_err(|error| ClientError::message(error.to_string()))?;
    let request = Request::post(path)
        .header("Content-Type", format.media_type())
        .body(file.clone())
        .map_err(|error| {
            ClientError::message(format!("Requête impossible à construire ({error})."))
        })?;
    let response = send(request).await.map_err(field_reason)?;
    decode(response).await
}

/// Envoie une image produite par l'interface (`PUT`, réponse 204) : une
/// tuile du fond d'une carte.
pub async fn put_blob(path: &str, blob: &web_sys::Blob) -> Result<(), ClientError> {
    let request = Request::put(path)
        .header("Content-Type", &blob.type_())
        .body(blob.clone())
        .map_err(|error| {
            ClientError::message(format!("Requête impossible à construire ({error})."))
        })?;
    send(request).await.map(|_| ()).map_err(field_reason)
}

/// Un refus qui porte sur le fichier envoyé (champ `image` ou `file`) : son
/// message est la vraie raison, à montrer telle quelle.
pub fn field_reason(error: ClientError) -> ClientError {
    match error.fields.first() {
        Some(field) => ClientError {
            message: field.message.clone(),
            ..error
        },
        None => error,
    }
}

/// Envoie un fichier JSON choisi par l'utilisateur (`POST`, le fichier tel
/// quel en corps) : l'import d'une campagne.
pub async fn upload_json_file<T: DeserializeOwned>(
    path: &str,
    file: &web_sys::File,
) -> Result<T, ClientError> {
    // La taille d'un `File` est un nombre JavaScript, entier et positif.
    if file.size() as u64 > IMPORT_MAX_BYTES {
        return Err(ClientError::message(format!(
            "Le fichier dépasse {} Mo.",
            IMPORT_MAX_BYTES / (1024 * 1024)
        )));
    }
    let request = Request::post(path)
        .header("Content-Type", "application/json")
        .body(file.clone())
        .map_err(|error| {
            ClientError::message(format!("Requête impossible à construire ({error})."))
        })?;
    let response = send(request).await.map_err(field_reason)?;
    decode(response).await
}
