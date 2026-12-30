use crate::{utils, Result, WsError};
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use tokio::{net::{TcpListener, TcpStream, ToSocketAddrs}, sync::mpsc};
use tokio_tungstenite::{
    tungstenite::{
        handshake::{client::Request, server::{ErrorResponse, Request as SrvReq, Response as SrvResp}},
        http::{HeaderValue, StatusCode},
        protocol::WebSocketConfig,
        client::IntoClientRequest, Message,
    },
    WebSocketStream,
};

pub const DEFAULT_MAX_MESSAGE: usize = 16 * 1024 * 1024;
const QUEUE: usize = 256;
const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    Text(String),
    Binary(Vec<u8>),
}

#[derive(Clone)]
pub struct WsSender(mpsc::Sender<WsMessage>);
impl WsSender {
    pub async fn send(&self, m: WsMessage) -> Result<()> { self.0.send(m).await.map_err(|_| WsError::Closed) }
    /// No bloquea: `Err(Full)` si el consumidor va lento.
    pub fn try_send(&self, m: WsMessage) -> Result<()> {
        self.0.try_send(m).map_err(|e| match e { mpsc::error::TrySendError::Full(_) => WsError::Full, _ => WsError::Closed })
    }
    pub fn is_closed(&self) -> bool { self.0.is_closed() }
}

/// Socket con IO en tareas propias: `recv` es cancel-safe y `send` no bloquea la lectura.
pub struct WsSocket {
    tx: WsSender,
    rx: mpsc::Receiver<WsMessage>,
    pub peer: Option<SocketAddr>,
    /// Subprotocolo negociado.
    pub protocol: Option<String>,
}

impl WsSocket {
    pub fn sender(&self) -> WsSender { self.tx.clone() }
    pub async fn send(&self, m: WsMessage) -> Result<()> { self.tx.send(m).await }
    pub async fn send_binary(&self, b: Vec<u8>) -> Result<()> { self.send(WsMessage::Binary(b)).await }
    pub async fn send_text(&self, s: impl Into<String>) -> Result<()> { self.send(WsMessage::Text(s.into())).await }
    /// `None` cuando el peer cerró o hubo un error de protocolo.
    pub async fn recv(&mut self) -> Option<WsMessage> { self.rx.recv().await }
    pub(crate) fn into_parts(self) -> (WsSender, mpsc::Receiver<WsMessage>) { (self.tx, self.rx) }
}

fn spawn_io<S>(ws: WebSocketStream<S>, peer: Option<SocketAddr>, protocol: Option<String>) -> WsSocket
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sink, mut stream) = ws.split();
    let (out_tx, mut out_rx) = mpsc::channel::<WsMessage>(QUEUE);
    let (in_tx, in_rx) = mpsc::channel::<WsMessage>(QUEUE);
    tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            let m = match m { WsMessage::Text(s) => Message::Text(s.into()), WsMessage::Binary(b) => Message::Binary(b.into()) };
            if sink.send(m).await.is_err() { return; }
        }
        let _ = sink.close().await; // todos los emisores soltados: cierre ordenado
    });
    tokio::spawn(async move {
        while let Some(Ok(m)) = stream.next().await {
            let m = match m {
                Message::Text(s) => WsMessage::Text(s.to_string()),
                Message::Binary(b) => WsMessage::Binary(b.to_vec()),
                Message::Close(_) => break,
                _ => continue, // ping/pong los gestiona tungstenite
            };
            if in_tx.send(m).await.is_err() { break; }
        }
    });
    WsSocket { tx: WsSender(out_tx), rx: in_rx, peer, protocol }
}

fn config(max: usize) -> WebSocketConfig {
    WebSocketConfig::default().max_message_size(Some(max)).max_frame_size(Some(max))
}

pub struct WsServer {
    listener: TcpListener,
    protocols: Vec<String>,
    origins: Vec<String>,
    max_message: usize,
}

impl WsServer {
    pub async fn bind(addr: impl ToSocketAddrs) -> Result<Self> {
        Ok(Self { listener: TcpListener::bind(addr).await?, protocols: vec![], origins: vec!["*".into()], max_message: DEFAULT_MAX_MESSAGE })
    }
    /// Subprotocolos aceptados (p. ej. `["mqtt"]`). Si el cliente ofrece alguno, debe coincidir uno.
    pub fn protocols(mut self, p: impl IntoIterator<Item = impl Into<String>>) -> Self { self.protocols = p.into_iter().map(Into::into).collect(); self }
    /// Orígenes permitidos para clientes de navegador (`*` = todos). Sin header Origin siempre se acepta.
    pub fn allowed_origins(mut self, o: impl IntoIterator<Item = impl Into<String>>) -> Self { self.origins = o.into_iter().map(Into::into).collect(); self }
    pub fn max_message(mut self, n: usize) -> Self { self.max_message = n.min(DEFAULT_MAX_MESSAGE); self }
    pub fn local_addr(&self) -> Result<SocketAddr> { Ok(self.listener.local_addr()?) }

    /// Acepta la conexión TCP sin hacer aún el handshake (permite paralelizarlo en tareas).
    pub async fn accept_raw(&self) -> Result<(TcpStream, SocketAddr)> {
        let (tcp, peer) = self.listener.accept().await?;
        tcp.set_nodelay(true)?;
        Ok((tcp, peer))
    }

    /// Handshake WebSocket con timeout, validando origen y subprotocolo.
    pub async fn upgrade(&self, tcp: TcpStream, peer: SocketAddr) -> Result<WsSocket> {
        let (protos, origins) = (self.protocols.clone(), self.origins.clone());
        let mut chosen: Option<String> = None;
        let chosen_ref = &mut chosen;
        let cb = |req: &SrvReq, mut resp: SrvResp| -> std::result::Result<SrvResp, ErrorResponse> {
            let reject = |code: StatusCode, why: &str| {
                let mut r = ErrorResponse::new(Some(why.to_string()));
                *r.status_mut() = code;
                r
            };
            let origin = req.headers().get("origin").and_then(|v| v.to_str().ok());
            if !utils::origin_allowed(origin, &origins) { return Err(reject(StatusCode::FORBIDDEN, "origin no permitido")); }
            if let Some(offered) = req.headers().get("sec-websocket-protocol").and_then(|v| v.to_str().ok()) {
                if !protos.is_empty() {
                    let Some(p) = utils::pick_protocol(offered, &protos) else { return Err(reject(StatusCode::BAD_REQUEST, "subprotocolo no soportado")) };
                    resp.headers_mut().insert("sec-websocket-protocol", HeaderValue::from_str(p).unwrap());
                    *chosen_ref = Some(p.to_string());
                }
            }
            Ok(resp)
        };
        let hs = tokio_tungstenite::accept_hdr_async_with_config(tcp, cb, Some(config(self.max_message)));
        let ws = tokio::time::timeout(HANDSHAKE_TIMEOUT, hs).await.map_err(|_| WsError::HandshakeTimeout)??;
        Ok(spawn_io(ws, Some(peer), chosen))
    }

    pub async fn accept(&self) -> Result<WsSocket> {
        let (tcp, peer) = self.accept_raw().await?;
        self.upgrade(tcp, peer).await
    }
}

pub struct WsClient;
impl WsClient {
    pub async fn connect(url: &str, protocols: &[&str]) -> Result<WsSocket> { Self::connect_with(url, protocols, DEFAULT_MAX_MESSAGE).await }

    pub async fn connect_with(url: &str, protocols: &[&str], max_message: usize) -> Result<WsSocket> {
        let u = utils::parse_ws_url(url)?;
        let mut req: Request = url.into_client_request()?;
        if !protocols.is_empty() {
            req.headers_mut().insert("sec-websocket-protocol", HeaderValue::from_str(&protocols.join(", ")).map_err(|_| WsError::BadUrl("subprotocolo inválido".into()))?);
        }
        let tcp = TcpStream::connect((u.host.as_str(), u.port)).await?;
        tcp.set_nodelay(true)?;
        let peer = tcp.peer_addr().ok();
        let (ws, resp) = tokio_tungstenite::client_async_with_config(req, tcp, Some(config(max_message.min(DEFAULT_MAX_MESSAGE)))).await?;
        let proto = resp.headers().get("sec-websocket-protocol").and_then(|v| v.to_str().ok()).map(str::to_string);
        Ok(spawn_io(ws, peer, proto))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    const T: Duration = Duration::from_secs(3);

    #[tokio::test]
    async fn echo_text_and_binary() {
        let srv = WsServer::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", srv.local_addr().unwrap());
        tokio::spawn(async move {
            let mut s = srv.accept().await.unwrap();
            while let Some(m) = s.recv().await { s.send(m).await.unwrap(); }
        });
        let mut c = WsClient::connect(&url, &[]).await.unwrap();
        c.send_text("hola").await.unwrap();
        c.send_binary(vec![1, 2, 3]).await.unwrap();
        assert_eq!(tokio::time::timeout(T, c.recv()).await.unwrap(), Some(WsMessage::Text("hola".into())));
        assert_eq!(tokio::time::timeout(T, c.recv()).await.unwrap(), Some(WsMessage::Binary(vec![1, 2, 3])));
        let big = vec![7u8; 200_000];
        c.send_binary(big.clone()).await.unwrap();
        assert_eq!(tokio::time::timeout(T, c.recv()).await.unwrap(), Some(WsMessage::Binary(big)));
    }

    #[tokio::test]
    async fn subprotocol_negotiation() {
        let srv = WsServer::bind("127.0.0.1:0").await.unwrap().protocols(["mqtt", "tamila.v1"]);
        let url = format!("ws://{}/", srv.local_addr().unwrap());
        let t = tokio::spawn(async move {
            let a = srv.accept().await.unwrap();
            let b = srv.accept().await;
            (a.protocol.clone(), b.is_err())
        });
        let c = WsClient::connect(&url, &["other", "tamila.v1"]).await.unwrap();
        assert_eq!(c.protocol.as_deref(), Some("tamila.v1"));
        assert!(WsClient::connect(&url, &["unknown"]).await.is_err(), "sin subprotocolo común se rechaza");
        assert_eq!(t.await.unwrap(), (Some("tamila.v1".to_string()), true));
    }

    #[tokio::test]
    async fn oversized_message_closes_connection() {
        let srv = WsServer::bind("127.0.0.1:0").await.unwrap().max_message(1000);
        let url = format!("ws://{}/", srv.local_addr().unwrap());
        let t = tokio::spawn(async move {
            let mut s = srv.accept().await.unwrap();
            s.recv().await
        });
        let c = WsClient::connect(&url, &[]).await.unwrap();
        c.send_binary(vec![0; 5000]).await.unwrap();
        assert_eq!(tokio::time::timeout(T, t).await.unwrap().unwrap(), None, "el servidor corta, no entrega el mensaje");
    }

    #[tokio::test]
    async fn origin_enforced() {
        let srv = WsServer::bind("127.0.0.1:0").await.unwrap().allowed_origins(["http://ok.local"]);
        let addr = srv.local_addr().unwrap();
        tokio::spawn(async move { loop { let _ = srv.accept().await; } });
        let mut req = format!("ws://{addr}/").into_client_request().unwrap();
        req.headers_mut().insert("origin", HeaderValue::from_static("http://evil.example"));
        let tcp = TcpStream::connect(addr).await.unwrap();
        assert!(tokio_tungstenite::client_async(req, tcp).await.is_err());
    }
}
