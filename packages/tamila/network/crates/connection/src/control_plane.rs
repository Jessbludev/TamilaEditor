//! Plano de control: handshake (versión + digest de esquemas) y keepalive.
use crate::{tcp::Framed, ConnError, Result};
use rand_core::{OsRng, RngCore};
use std::time::{Duration, Instant};
use tamila_b3::Hash;
use tamila_proto::{negotiate, BufReader, BufWriter, Contract, ProtoError, Version, VersionRange, FLAG_REQUEST, FLAG_RESPONSE};
use tokio::io::{AsyncRead, AsyncWrite};

pub const PROTOCOL_RANGE: VersionRange = VersionRange::new(Version::new(1, 0), Version::new(1, 0));

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlMessage {
    Hello { versions: VersionRange, name: String, schema_digest: Hash },
    Welcome { version: Version, session_id: u64, name: String },
    Reject { reason: String },
    Ping { nonce: u64 },
    Pong { nonce: u64 },
    Close { code: u16, reason: String },
}

impl Contract for ControlMessage {
    const ID: u32 = 0x0001;
    const NAME: &'static str = "Control";
    const SCHEMA: &'static str =
        "Control{0:Hello{range,name:str,digest:h32},1:Welcome{ver,session:u64,name:str},2:Reject{str},3:Ping{u64},4:Pong{u64},5:Close{u16,str}}";

    fn encode(&self, w: &mut BufWriter) {
        match self {
            Self::Hello { versions, name, schema_digest } => { w.u8(0); versions.encode(w); w.str(name).raw(schema_digest.as_bytes()); }
            Self::Welcome { version, session_id, name } => { w.u8(1); version.encode(w); w.u64(*session_id).str(name); }
            Self::Reject { reason } => { w.u8(2).str(reason); }
            Self::Ping { nonce } => { w.u8(3).u64(*nonce); }
            Self::Pong { nonce } => { w.u8(4).u64(*nonce); }
            Self::Close { code, reason } => { w.u8(5).u16(*code).str(reason); }
        }
    }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> {
        Ok(match r.u8()? {
            0 => Self::Hello {
                versions: VersionRange::decode(r)?,
                name: r.str_max(128)?.to_string(),
                schema_digest: Hash::from_bytes(r.raw(32)?.try_into().unwrap()),
            },
            1 => Self::Welcome { version: Version::decode(r)?, session_id: r.u64()?, name: r.str_max(128)?.to_string() },
            2 => Self::Reject { reason: r.str_max(512)?.to_string() },
            3 => Self::Ping { nonce: r.u64()? },
            4 => Self::Pong { nonce: r.u64()? },
            5 => Self::Close { code: r.u16()?, reason: r.str_max(512)?.to_string() },
            t => return Err(ProtoError::BadTag(t)),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: u64,
    pub version: Version,
    pub peer_name: String,
}

async fn recv_control<S: AsyncRead + AsyncWrite + Unpin>(c: &mut Framed<S>, t: Duration) -> Result<ControlMessage> {
    let env = tokio::time::timeout(t, c.recv_envelope()).await.map_err(|_| ConnError::Timeout)??.ok_or(ConnError::Closed)?;
    Ok(env.open::<ControlMessage>()?)
}

/// `schema_digest`: `Registry::digest()` del lado local; `Hash::ZERO` desactiva la comprobación.
pub async fn client_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    c: &mut Framed<S>, name: &str, supported: VersionRange, schema_digest: Hash, timeout: Duration,
) -> Result<Session> {
    c.send(&ControlMessage::Hello { versions: supported, name: name.to_string(), schema_digest }, FLAG_REQUEST, 0).await?;
    match recv_control(c, timeout).await? {
        ControlMessage::Welcome { version, session_id, name } if supported.contains(version) => Ok(Session { id: session_id, version, peer_name: name }),
        ControlMessage::Welcome { version, .. } => Err(ConnError::Handshake(format!("el servidor eligió una versión no soportada: {version}"))),
        ControlMessage::Reject { reason } => Err(ConnError::Rejected(reason)),
        other => Err(ConnError::Handshake(format!("respuesta inesperada: {other:?}"))),
    }
}

pub async fn server_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    c: &mut Framed<S>, name: &str, supported: VersionRange, schema_digest: Hash, timeout: Duration,
) -> Result<Session> {
    let ControlMessage::Hello { versions, name: peer_name, schema_digest: theirs } = recv_control(c, timeout).await? else {
        let _ = c.send(&ControlMessage::Reject { reason: "se esperaba Hello".into() }, FLAG_RESPONSE, 0).await;
        return Err(ConnError::Handshake("el primer mensaje no fue Hello".into()));
    };
    let reject = |reason: String| ControlMessage::Reject { reason };
    if schema_digest != Hash::ZERO && theirs != Hash::ZERO && schema_digest != theirs {
        let _ = c.send(&reject("los esquemas de mensajes no coinciden".into()), FLAG_RESPONSE, 0).await;
        return Err(ConnError::Handshake("digest de esquemas distinto".into()));
    }
    let Some(version) = negotiate(&supported, &versions) else {
        let _ = c.send(&reject(format!("sin versión común (servidor: {}..{})", supported.min, supported.max)), FLAG_RESPONSE, 0).await;
        return Err(ConnError::Handshake("sin versión común".into()));
    };
    let mut id = OsRng.next_u64();
    if id == 0 { id = 1; }
    c.send(&ControlMessage::Welcome { version, session_id: id, name: name.to_string() }, FLAG_RESPONSE, 0).await?;
    Ok(Session { id, version, peer_name })
}

/// Máquina de estados de keepalive, con el tiempo inyectado (determinista y testeable).
#[derive(Debug)]
pub struct Keepalive {
    interval: Duration,
    timeout: Duration,
    last_rx: Instant,
    last_ping: Option<Instant>,
    outstanding: Option<(u64, Instant)>,
    rtt: Option<Duration>,
}

impl Keepalive {
    pub fn new(interval: Duration, timeout: Duration, now: Instant) -> Self {
        Self { interval, timeout, last_rx: now, last_ping: None, outstanding: None, rtt: None }
    }
    /// Llamar con cualquier tráfico recibido.
    pub fn on_receive(&mut self, now: Instant) { self.last_rx = now; }
    /// ¿Hay que enviar un `Ping` ahora?
    pub fn poll_ping(&mut self, now: Instant) -> Option<ControlMessage> {
        if self.outstanding.is_some() { return None; }
        let idle_since = self.last_ping.map_or(self.last_rx, |p| p.max(self.last_rx));
        if now.duration_since(idle_since) < self.interval { return None; }
        let nonce = OsRng.next_u64();
        self.outstanding = Some((nonce, now));
        self.last_ping = Some(now);
        Some(ControlMessage::Ping { nonce })
    }
    pub fn on_pong(&mut self, nonce: u64, now: Instant) -> bool {
        match self.outstanding {
            Some((n, sent)) if n == nonce => { self.rtt = Some(now.duration_since(sent)); self.outstanding = None; self.last_rx = now; true }
            _ => false,
        }
    }
    pub fn is_dead(&self, now: Instant) -> bool {
        self.outstanding.is_some_and(|(_, sent)| now.duration_since(sent) > self.timeout)
    }
    pub fn rtt(&self) -> Option<Duration> { self.rtt }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tcp::{connect, TcpServer};
    const T: Duration = Duration::from_secs(2);
    fn v(a: u16, b: u16) -> Version { Version::new(a, b) }

    #[test]
    fn control_messages_roundtrip() {
        let msgs = [
            ControlMessage::Hello { versions: PROTOCOL_RANGE, name: "editor".into(), schema_digest: tamila_b3::hash(b"s") },
            ControlMessage::Welcome { version: v(1, 0), session_id: 9, name: "srv".into() },
            ControlMessage::Reject { reason: "no".into() },
            ControlMessage::Ping { nonce: 1 }, ControlMessage::Pong { nonce: 2 },
            ControlMessage::Close { code: 1000, reason: "bye".into() },
        ];
        for m in msgs {
            let env = tamila_proto::Envelope::seal(&m, 0, 0);
            assert_eq!(tamila_proto::Envelope::from_bytes(&env.to_bytes()).unwrap().open::<ControlMessage>().unwrap(), m);
        }
        let bad = tamila_proto::Envelope { msg_id: 1, flags: 0, correlation: 0, payload: vec![99] };
        assert!(bad.open::<ControlMessage>().is_err());
    }

    #[tokio::test]
    async fn handshake_ok_over_tcp() {
        let srv = TcpServer::bind("127.0.0.1:0").await.unwrap();
        let addr = srv.local_addr().unwrap();
        let digest = tamila_b3::hash(b"schemas");
        let s = tokio::spawn(async move {
            let (mut c, _) = srv.accept().await.unwrap();
            server_handshake(&mut c, "tamila-server", VersionRange::new(v(1, 0), v(1, 3)), digest, T).await.unwrap()
        });
        let mut c = connect(addr).await.unwrap();
        let cs = client_handshake(&mut c, "tamila-editor", VersionRange::new(v(1, 1), v(1, 5)), digest, T).await.unwrap();
        let ss = s.await.unwrap();
        assert_eq!((cs.version, cs.id, cs.peer_name.as_str()), (v(1, 3), ss.id, "tamila-server"));
        assert_eq!(ss.peer_name, "tamila-editor");
        assert_ne!(ss.id, 0);
    }

    #[tokio::test]
    async fn handshake_rejections() {
        // versiones incompatibles
        let (a, b) = tokio::io::duplex(4096);
        let (mut ca, mut cb) = (Framed::new(a), Framed::new(b));
        let s = tokio::spawn(async move { server_handshake(&mut cb, "s", VersionRange::exactly(v(2, 0)), Hash::ZERO, T).await });
        let e = client_handshake(&mut ca, "c", VersionRange::exactly(v(1, 0)), Hash::ZERO, T).await.unwrap_err();
        assert!(matches!(e, ConnError::Rejected(r) if r.contains("versión")));
        assert!(s.await.unwrap().is_err());
        // esquemas distintos
        let (a, b) = tokio::io::duplex(4096);
        let (mut ca, mut cb) = (Framed::new(a), Framed::new(b));
        let s = tokio::spawn(async move { server_handshake(&mut cb, "s", PROTOCOL_RANGE, tamila_b3::hash(b"A"), T).await });
        let e = client_handshake(&mut ca, "c", PROTOCOL_RANGE, tamila_b3::hash(b"B"), T).await.unwrap_err();
        assert!(matches!(e, ConnError::Rejected(r) if r.contains("esquemas")));
        assert!(s.await.unwrap().is_err());
        // peer mudo → timeout
        let (a, _keep) = tokio::io::duplex(4096);
        let e = client_handshake(&mut Framed::new(a), "c", PROTOCOL_RANGE, Hash::ZERO, Duration::from_millis(50)).await.unwrap_err();
        assert!(matches!(e, ConnError::Timeout));
    }

    #[test]
    fn keepalive_state_machine() {
        let t0 = Instant::now();
        let mut k = Keepalive::new(Duration::from_secs(10), Duration::from_secs(5), t0);
        assert!(k.poll_ping(t0 + Duration::from_secs(9)).is_none());
        let ControlMessage::Ping { nonce } = k.poll_ping(t0 + Duration::from_secs(10)).unwrap() else { panic!() };
        assert!(k.poll_ping(t0 + Duration::from_secs(11)).is_none(), "ya hay un ping en vuelo");
        assert!(!k.is_dead(t0 + Duration::from_secs(14)));
        assert!(k.is_dead(t0 + Duration::from_secs(16)));
        assert!(!k.on_pong(nonce ^ 1, t0 + Duration::from_secs(12)), "nonce ajeno");
        assert!(k.on_pong(nonce, t0 + Duration::from_millis(10_040)));
        assert_eq!(k.rtt(), Some(Duration::from_millis(40)));
        assert!(!k.is_dead(t0 + Duration::from_secs(100)));
        k.on_receive(t0 + Duration::from_secs(20));
        assert!(k.poll_ping(t0 + Duration::from_secs(25)).is_none());
    }
}
