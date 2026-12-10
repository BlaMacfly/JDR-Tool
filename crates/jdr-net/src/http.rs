//! HTTP/1.1 sur des flux QUIC : une connexion HTTP par flux bidirectionnel.

use hyper::body::Incoming;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::io::Join;

/// Un flux QUIC vu comme une connexion d'octets.
pub(crate) fn stream_io(
    send: SendStream,
    recv: RecvStream,
) -> TokioIo<Join<RecvStream, SendStream>> {
    TokioIo::new(tokio::io::join(recv, send))
}

/// Envoie une requête sur un nouveau flux de la connexion.
pub(crate) async fn send<B>(
    connection: &Connection,
    request: Request<B>,
) -> Result<Response<Incoming>, String>
where
    B: hyper::body::Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let (send, recv) = connection
        .open_bi()
        .await
        .map_err(|error| error.to_string())?;
    let (mut sender, driver) = hyper::client::conn::http1::handshake(stream_io(send, recv))
        .await
        .map_err(|error| error.to_string())?;
    tokio::spawn(async move {
        if let Err(error) = driver.with_upgrades().await {
            tracing::debug!(%error, "flux HTTP du tunnel interrompu");
        }
    });
    sender
        .send_request(request)
        .await
        .map_err(|error| error.to_string())
}
