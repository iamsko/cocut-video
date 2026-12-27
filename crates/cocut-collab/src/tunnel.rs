//! Reaching a friend with no setup: an iroh (QUIC) connection dialled by public key, hole-punched
//! when it can be and relayed through iroh's public relays when it cannot.
//!
//! The tunnel only carries bytes. The host end forwards each connection to the local session
//! server; the guest end offers a local port that leads there. The session's own encryption and
//! invite token run inside it unchanged.

use iroh::endpoint::{Connection, presets};
use iroh::{Endpoint, EndpointId, SecretKey};
use std::net::{SocketAddr, TcpListener};
use std::thread;
use std::time::Duration;
use tokio::sync::oneshot;

const ALPN: &[u8] = b"cocut/session/1";
/// How long a guest tries to reach the host before giving up.
const DIAL: Duration = Duration::from_secs(30);

/// A running tunnel end. Dropping it closes the tunnel.
pub struct Tunnel {
    _stop: oneshot::Sender<()>,
}

/// Run `work` on its own thread and runtime until it ends or the tunnel is dropped.
fn run<F>(work: F) -> Result<Tunnel, String>
where
    F: std::future::Future<Output = Result<(), String>> + Send + 'static,
{
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
    let (stop, stopped) = oneshot::channel::<()>();
    thread::spawn(move || {
        rt.block_on(async {
            tokio::select! {
                _ = stopped => {}
                r = work => if let Err(e) = r { log::warn!("cocut tunnel: {e}") },
            }
        });
    });
    Ok(Tunnel { _stop: stop })
}

/// Pass bytes both ways between a QUIC stream and a local socket until either side closes.
async fn splice(conn: &Connection, sock: tokio::net::TcpStream, accept: bool) -> Result<(), String> {
    let (mut send, mut recv) = if accept { conn.accept_bi().await } else { conn.open_bi().await }.map_err(|e| e.to_string())?;
    let (mut r, mut w) = sock.into_split();
    tokio::select! {
        x = tokio::io::copy(&mut r, &mut send) => { x.map_err(|e| e.to_string())?; }
        x = tokio::io::copy(&mut recv, &mut w) => { x.map_err(|e| e.to_string())?; }
    }
    let _ = send.finish();
    Ok(())
}

/// Make the session server on `port` of this machine reachable. Returns the id friends dial;
/// connecting to the network happens in the background.
pub fn host(port: u16) -> Result<(Tunnel, String), String> {
    host_with_key(port, SecretKey::generate())
}

pub(crate) fn host_with_key(port: u16, key: SecretKey) -> Result<(Tunnel, String), String> {
    let id = key.public().to_string();
    let tunnel = run(async move {
        let ep = Endpoint::builder(presets::N0).secret_key(key).alpns(vec![ALPN.to_vec()]).bind().await.map_err(|e| e.to_string())?;
        while let Some(incoming) = ep.accept().await {
            tokio::spawn(async move {
                let Ok(conn) = incoming.await else { return };
                let Ok(sock) = tokio::net::TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).await else { return };
                let _ = splice(&conn, sock, true).await;
                conn.closed().await;
            });
        }
        Ok(())
    })?;
    Ok((tunnel, id))
}

/// A local address that leads to the host with this id.
pub fn join(id: &str) -> Result<(Tunnel, String), String> {
    let id: EndpointId = id.parse().map_err(|_| "link is incomplete or damaged".to_string())?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("cannot open a port: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?.to_string();
    let tunnel = run(async move {
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let (sock, _) = listener.accept().await.map_err(|e| e.to_string())?;
        // a failure drops `sock`, which the session reports as "could not join"
        let ep = Endpoint::bind(presets::N0).await.map_err(|e| e.to_string())?;
        let conn = tokio::time::timeout(DIAL, ep.connect(id, ALPN))
            .await
            .map_err(|_| "could not find your friend (are they still sharing?)".to_string())?
            .map_err(|e| e.to_string())?;
        splice(&conn, sock, false).await
    })?;
    Ok((tunnel, addr))
}
