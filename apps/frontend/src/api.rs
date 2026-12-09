//! Client de l'API du serveur.

use gloo_net::http::{Request, Response};
use jdr_core::FieldError;
use jdr_shared::ApiError;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Échec d'un appel au serveur, prêt à être affiché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientError {
    pub message: String,
    /// Erreurs par champ renvoyées par la validation du serveur.
    pub fields: Vec<FieldError>,
}

impl ClientError {
    fn message(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fields: vec![],
        }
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

fn with_body<B: Serialize>(
    builder: gloo_net::http::RequestBuilder,
    body: &B,
) -> Result<Request, ClientError> {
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
