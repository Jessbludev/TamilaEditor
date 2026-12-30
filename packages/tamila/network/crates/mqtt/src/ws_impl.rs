//! MQTT sobre WebSocket (subprotocolo `mqtt`): cliente y broker.
//!
//! Broker: sesiones no persistentes (al desconectar se descartan las suscripciones), QoS 1 sin
//! reintentos desde el broker, consumidores lentos pierden mensajes (cola acotada), `client_id`
//! duplicado expulsa a la conexión anterior, keep-alive aplicado a 1.5× según la especificación.
use crate::{decode, encode, Connect, Delivery, MqttError, Packet, Publish, QoS, Result, Router, Will};
use std::{collections::{HashMap, VecDeque}, net::SocketAddr, sync::{Arc, Mutex}, time::Duration};
use tamila_ws::{WsClient, WsMessage, WsSender, WsServer, WsSocket};
use tokio::sync::Notify;

const MAX_PACKET: usize = 1 << 20;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const ACK_TIMEOUT: Duration = Duration::from_secs(5);

async fn read_packet(sock: &mut WsSocket, buf: &mut Vec<u8>, max: usize) -> Result<Option<Packet>> {
    loop {
        if let Some((p, n)) = decode(buf, max)? {
            buf.drain(..n);
            return Ok(Some(p));
        }
        match sock.recv().await {
            Some(WsMessage::Binary(b)) => buf.extend_from_slice(&b),
            Some(WsMessage::Text(_)) => return Err(MqttError::Protocol("MQTT usa frames binarios".into())),
            None => return Ok(None),
        }
    }
}

// ---------------------------------------------------------------- cliente

#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub client_id: String,
    pub keep_alive: u16,
    pub clean_session: bool,
    pub username: Option<String>,
    pub password: Option<Vec<u8>>,
    pub will: Option<Will>,
}
impl ClientOptions {
    pub fn new(client_id: impl Into<String>) -> Self {
        Self { client_id: client_id.into(), keep_alive: 30, clean_session: true, username: None, password: None, will: None }
    }
}

pub struct MqttWsClient {
    sock: WsSocket,
    buf: Vec<u8>,
    pending: VecDeque<Packet>,
    next_id: u16,
}

impl MqttWsClient {
    pub async fn connect(url: &str, o: ClientOptions) -> Result<Self> {
        let sock = WsClient::connect(url, &["mqtt"]).await?;
        if sock.protocol.as_deref() != Some("mqtt") { return Err(MqttError::Protocol("el servidor no negoció el subprotocolo mqtt".into())); }
        let mut c = Self { sock, buf: Vec::new(), pending: VecDeque::new(), next_id: 0 };
        c.send(&Packet::Connect(Connect { client_id: o.client_id, keep_alive: o.keep_alive, clean_session: o.clean_session, username: o.username, password: o.password, will: o.will })).await?;
        match tokio::time::timeout(CONNECT_TIMEOUT, read_packet(&mut c.sock, &mut c.buf, MAX_PACKET)).await.map_err(|_| MqttError::Timeout)?? {
            Some(Packet::ConnAck { code: 0, .. }) => Ok(c),
            Some(Packet::ConnAck { code, .. }) => Err(MqttError::Refused(code)),
            Some(_) => Err(MqttError::Protocol("se esperaba CONNACK".into())),
            None => Err(MqttError::Closed),
        }
    }

    fn id(&mut self) -> u16 {
        self.next_id = self.next_id.wrapping_add(1);
        if self.next_id == 0 { self.next_id = 1; }
        self.next_id
    }

    pub async fn send(&self, p: &Packet) -> Result<()> { Ok(self.sock.send_binary(encode(p)?).await?) }

    /// Siguiente paquete (primero los apartados mientras se esperaba un ACK). `None` = conexión cerrada.
    pub async fn recv(&mut self) -> Result<Option<Packet>> {
        if let Some(p) = self.pending.pop_front() { return Ok(Some(p)); }
        read_packet(&mut self.sock, &mut self.buf, MAX_PACKET).await
    }

    async fn await_packet(&mut self, want: impl Fn(&Packet) -> bool) -> Result<Packet> {
        tokio::time::timeout(ACK_TIMEOUT, async {
            loop {
                match read_packet(&mut self.sock, &mut self.buf, MAX_PACKET).await? {
                    Some(p) if want(&p) => return Ok(p),
                    Some(p) => self.pending.push_back(p),
                    None => return Err(MqttError::Closed),
                }
            }
        }).await.map_err(|_| MqttError::Timeout)?
    }

    /// QoS 1 espera el PUBACK; QoS 0 retorna al encolar.
    pub async fn publish(&mut self, topic: &str, payload: &[u8], qos: QoS, retain: bool) -> Result<()> {
        let packet_id = (qos == QoS::AtLeastOnce).then(|| self.id());
        self.send(&Packet::Publish(Publish { dup: false, qos, retain, topic: topic.into(), packet_id, payload: payload.to_vec() })).await?;
        if let Some(id) = packet_id { self.await_packet(|p| *p == Packet::PubAck(id)).await?; }
        Ok(())
    }

    /// Devuelve los códigos de SUBACK (0/1 = QoS concedido, 0x80 = rechazado).
    pub async fn subscribe(&mut self, filters: &[(&str, QoS)]) -> Result<Vec<u8>> {
        let id = self.id();
        self.send(&Packet::Subscribe { id, filters: filters.iter().map(|(f, q)| (f.to_string(), *q)).collect() }).await?;
        match self.await_packet(|p| matches!(p, Packet::SubAck { id: i, .. } if *i == id)).await? {
            Packet::SubAck { codes, .. } => Ok(codes),
            _ => unreachable!(),
        }
    }

    pub async fn unsubscribe(&mut self, filters: &[&str]) -> Result<()> {
        let id = self.id();
        self.send(&Packet::Unsubscribe { id, filters: filters.iter().map(|f| f.to_string()).collect() }).await?;
        self.await_packet(|p| *p == Packet::UnsubAck(id)).await.map(|_| ())
    }

    pub async fn ping(&mut self) -> Result<()> {
        self.send(&Packet::PingReq).await?;
        self.await_packet(|p| *p == Packet::PingResp).await.map(|_| ())
    }

    /// Cierre limpio (el will NO se publica).
    pub async fn disconnect(self) -> Result<()> { self.send(&Packet::Disconnect).await }
}

// ---------------------------------------------------------------- broker

pub type Authenticator = Arc<dyn Fn(Option<&str>, Option<&[u8]>) -> bool + Send + Sync>;

struct ClientEntry {
    conn: u64,
    tx: WsSender,
    kick: Arc<Notify>,
}
struct State {
    router: Router,
    clients: HashMap<String, ClientEntry>,
    next_conn: u64,
    next_pid: u16,
}
impl State {
    fn pid(&mut self) -> u16 {
        self.next_pid = self.next_pid.wrapping_add(1);
        if self.next_pid == 0 { self.next_pid = 1; }
        self.next_pid
    }
}
type Shared = Arc<Mutex<State>>;

pub struct WsBroker {
    server: Arc<WsServer>,
    auth: Option<Authenticator>,
    max_retained: usize,
}

impl WsBroker {
    pub async fn bind(addr: impl tokio::net::ToSocketAddrs) -> Result<Self> {
        Ok(Self { server: Arc::new(WsServer::bind(addr).await?.protocols(["mqtt"]).max_message(MAX_PACKET)), auth: None, max_retained: 10_000 })
    }
    /// Exige credenciales: `f(username, password) -> permitido`.
    pub fn authenticator(mut self, f: impl Fn(Option<&str>, Option<&[u8]>) -> bool + Send + Sync + 'static) -> Self { self.auth = Some(Arc::new(f)); self }
    pub fn max_retained(mut self, n: usize) -> Self { self.max_retained = n; self }
    pub fn local_addr(&self) -> Result<SocketAddr> { Ok(self.server.local_addr()?) }

    /// Bucle de aceptación; cada conexión corre en su propia tarea (incluido el handshake).
    pub async fn serve(self) -> Result<()> {
        let state: Shared = Arc::new(Mutex::new(State { router: Router::new(self.max_retained), clients: HashMap::new(), next_conn: 0, next_pid: 0 }));
        loop {
            let (tcp, peer) = self.server.accept_raw().await?;
            let (server, state, auth) = (self.server.clone(), state.clone(), self.auth.clone());
            tokio::spawn(async move {
                if let Ok(sock) = server.upgrade(tcp, peer).await { handle(state, sock, auth).await; }
            });
        }
    }
}

fn push(state: &Shared, ds: Vec<Delivery>) {
    let jobs: Vec<(WsSender, Vec<u8>)> = {
        let mut s = state.lock().unwrap();
        ds.into_iter().filter_map(|d| {
            let tx = s.clients.get(&d.client)?.tx.clone();
            let packet_id = (d.qos == QoS::AtLeastOnce).then(|| s.pid());
            let b = encode(&Packet::Publish(Publish { dup: false, qos: d.qos, retain: d.retain, topic: d.topic, packet_id, payload: d.payload })).ok()?;
            Some((tx, b))
        }).collect()
    };
    for (tx, b) in jobs { let _ = tx.try_send(WsMessage::Binary(b)); } // cola llena = consumidor lento: se descarta
}

async fn handle(state: Shared, mut sock: WsSocket, auth: Option<Authenticator>) {
    if sock.protocol.as_deref() != Some("mqtt") { return; }
    let mut buf = Vec::new();
    let Ok(Ok(Some(Packet::Connect(c)))) = tokio::time::timeout(CONNECT_TIMEOUT, read_packet(&mut sock, &mut buf, MAX_PACKET)).await else { return };
    let tx = sock.sender();
    let ack_tx = tx.clone();
    let ack = |code: u8| { let t = ack_tx.clone(); async move { let _ = t.send(WsMessage::Binary(encode(&Packet::ConnAck { session_present: false, code }).unwrap())).await; } };
    if let Some(a) = &auth {
        if !a(c.username.as_deref(), c.password.as_deref()) { ack(4).await; return; }
    }
    if c.client_id.is_empty() && !c.clean_session { ack(2).await; return; }

    let kick = Arc::new(Notify::new());
    let (id, conn) = {
        let mut s = state.lock().unwrap();
        s.next_conn += 1;
        let conn = s.next_conn;
        let id = if c.client_id.is_empty() { format!("auto-{conn}") } else { c.client_id.clone() };
        if let Some(old) = s.clients.insert(id.clone(), ClientEntry { conn, tx: tx.clone(), kick: kick.clone() }) {
            old.kick.notify_one(); // toma de sesión: expulsa a la conexión anterior
        }
        s.router.remove_client(&id); // sesión nueva y limpia
        (id, conn)
    };
    ack(0).await;

    let keep = (c.keep_alive > 0).then(|| Duration::from_millis(c.keep_alive as u64 * 1500));
    let mut clean = false;
    'conn: loop {
        // decodificar todo lo que haya en el buffer antes de volver a esperar
        loop {
            let pkt = match decode(&buf, MAX_PACKET) { Ok(Some((p, n))) => { buf.drain(..n); p } Ok(None) => break, Err(_) => break 'conn };
            match pkt {
                Packet::Publish(m) => {
                    if m.qos == QoS::AtLeastOnce {
                        let _ = tx.send(WsMessage::Binary(encode(&Packet::PubAck(m.packet_id.unwrap())).unwrap())).await;
                    }
                    let ds = state.lock().unwrap().router.publish(&m.topic, &m.payload, m.qos, m.retain);
                    push(&state, ds);
                }
                Packet::Subscribe { id: pid, filters } => {
                    let (codes, retained) = state.lock().unwrap().router.subscribe(&id, &filters);
                    let _ = tx.send(WsMessage::Binary(encode(&Packet::SubAck { id: pid, codes }).unwrap())).await;
                    push(&state, retained);
                }
                Packet::Unsubscribe { id: pid, filters } => {
                    state.lock().unwrap().router.unsubscribe(&id, &filters);
                    let _ = tx.send(WsMessage::Binary(encode(&Packet::UnsubAck(pid)).unwrap())).await;
                }
                Packet::PingReq => { let _ = tx.send(WsMessage::Binary(encode(&Packet::PingResp).unwrap())).await; }
                Packet::PubAck(_) => {}
                Packet::Disconnect => { clean = true; break 'conn; }
                _ => break 'conn, // CONNECT repetido o paquetes de servidor: violación de protocolo
            }
        }
        let next = async {
            match keep {
                Some(d) => tokio::time::timeout(d, sock.recv()).await.ok().flatten(),
                None => sock.recv().await,
            }
        };
        tokio::select! {
            _ = kick.notified() => break,
            m = next => match m {
                Some(WsMessage::Binary(b)) => buf.extend_from_slice(&b),
                _ => break, // cierre, texto o keep-alive vencido
            },
        }
    }

    // limpieza: solo si seguimos siendo la conexión vigente de este client_id
    let ds = {
        let mut s = state.lock().unwrap();
        if s.clients.get(&id).is_some_and(|e| e.conn == conn) {
            s.clients.remove(&id);
            s.router.remove_client(&id);
        }
        match (&c.will, clean) {
            (Some(w), false) => s.router.publish(&w.topic, &w.payload, w.qos, w.retain),
            _ => vec![],
        }
    };
    push(&state, ds);
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn start(auth: Option<&'static str>) -> String {
        let mut b = WsBroker::bind("127.0.0.1:0").await.unwrap();
        if let Some(pw) = auth { b = b.authenticator(move |u, p| u == Some("editor") && p == Some(pw.as_bytes())); }
        let url = format!("ws://{}/mqtt", b.local_addr().unwrap());
        tokio::spawn(b.serve());
        url
    }
    async fn recv(c: &mut MqttWsClient) -> Packet {
        tokio::time::timeout(Duration::from_secs(3), c.recv()).await.expect("timeout").unwrap().expect("cerrado")
    }
    fn publish_of(p: Packet) -> Publish { match p { Packet::Publish(m) => m, o => panic!("se esperaba Publish, llegó {o:?}") } }

    #[tokio::test]
    async fn pubsub_qos1_retained_unsubscribe() {
        let url = start(None).await;
        let mut a = MqttWsClient::connect(&url, ClientOptions::new("a")).await.unwrap();
        let mut b = MqttWsClient::connect(&url, ClientOptions::new("b")).await.unwrap();
        assert_eq!(a.subscribe(&[("t/#", QoS::AtLeastOnce), ("marker", QoS::AtMostOnce)]).await.unwrap(), [1, 0]);

        b.publish("t/x", b"hola", QoS::AtLeastOnce, false).await.unwrap();
        let m = publish_of(recv(&mut a).await);
        assert_eq!((m.topic.as_str(), &m.payload[..], m.qos, m.retain), ("t/x", &b"hola"[..], QoS::AtLeastOnce, false));
        assert!(m.packet_id.is_some());

        // retained: un suscriptor tardío lo recibe con la marca retain
        b.publish("cfg/theme", b"dark", QoS::AtMostOnce, true).await.unwrap();
        let mut c = MqttWsClient::connect(&url, ClientOptions::new("c")).await.unwrap();
        c.subscribe(&[("cfg/+", QoS::AtMostOnce)]).await.unwrap();
        let r = publish_of(recv(&mut c).await);
        assert_eq!((r.topic.as_str(), &r.payload[..], r.retain), ("cfg/theme", &b"dark"[..], true));

        // tras desuscribirse no llegan más mensajes de ese filtro (el marcador llega primero)
        a.unsubscribe(&["t/#"]).await.unwrap();
        b.publish("t/x", b"no", QoS::AtMostOnce, false).await.unwrap();
        b.publish("marker", b"m", QoS::AtMostOnce, false).await.unwrap();
        assert_eq!(publish_of(recv(&mut a).await).topic, "marker");
        a.ping().await.unwrap();
    }

    #[tokio::test]
    async fn will_on_abrupt_drop_but_not_on_clean_disconnect() {
        let url = start(None).await;
        let mut watcher = MqttWsClient::connect(&url, ClientOptions::new("watcher")).await.unwrap();
        watcher.subscribe(&[("status/#", QoS::AtMostOnce)]).await.unwrap();
        let will = |t: &str| Will { topic: t.into(), payload: b"offline".to_vec(), qos: QoS::AtMostOnce, retain: false };

        let mut clean = ClientOptions::new("clean");
        clean.will = Some(will("status/clean"));
        MqttWsClient::connect(&url, clean).await.unwrap().disconnect().await.unwrap();

        let mut abrupt = ClientOptions::new("abrupt");
        abrupt.will = Some(will("status/abrupt"));
        drop(MqttWsClient::connect(&url, abrupt).await.unwrap()); // sin DISCONNECT

        let m = publish_of(recv(&mut watcher).await);
        assert_eq!((m.topic.as_str(), &m.payload[..]), ("status/abrupt", &b"offline"[..]), "solo se publica el will de la desconexión abrupta");
    }

    #[tokio::test]
    async fn authentication() {
        let url = start(Some("s3cret")).await;
        let mut bad = ClientOptions::new("x");
        bad.username = Some("editor".into());
        bad.password = Some(b"wrong".to_vec());
        assert!(matches!(MqttWsClient::connect(&url, bad).await, Err(MqttError::Refused(4))));
        assert!(matches!(MqttWsClient::connect(&url, ClientOptions::new("anon")).await, Err(MqttError::Refused(4))));
        let mut ok = ClientOptions::new("x");
        ok.username = Some("editor".into());
        ok.password = Some(b"s3cret".to_vec());
        MqttWsClient::connect(&url, ok).await.unwrap().ping().await.unwrap();
    }

    #[tokio::test]
    async fn duplicate_client_id_takes_over_without_clobbering() {
        let url = start(None).await;
        let mut first = MqttWsClient::connect(&url, ClientOptions::new("dup")).await.unwrap();
        let mut second = MqttWsClient::connect(&url, ClientOptions::new("dup")).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_secs(3), first.recv()).await.unwrap().unwrap().is_none(), "la primera conexión fue expulsada");
        // la limpieza de la expulsada no debe borrar la sesión de la nueva
        second.subscribe(&[("x", QoS::AtMostOnce)]).await.unwrap();
        let mut p = MqttWsClient::connect(&url, ClientOptions::new("pub")).await.unwrap();
        p.publish("x", b"1", QoS::AtMostOnce, false).await.unwrap();
        assert_eq!(publish_of(recv(&mut second).await).topic, "x");
    }

    #[tokio::test]
    async fn protocol_violations_and_keepalive() {
        let url = start(None).await;
        // el primer paquete no es CONNECT
        let mut raw = WsClient::connect(&url, &["mqtt"]).await.unwrap();
        raw.send_binary(encode(&Packet::PingReq).unwrap()).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_secs(3), raw.recv()).await.unwrap().is_none());
        // basura tras un CONNECT válido
        let mut c = MqttWsClient::connect(&url, ClientOptions::new("g")).await.unwrap();
        c.sock.send_binary(vec![0x00, 0x00]).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_secs(3), c.recv()).await.unwrap().unwrap().is_none());
        // sin subprotocolo mqtt no se conecta
        assert!(WsClient::connect(&url, &["otro"]).await.is_err());
        // keep-alive de 1 s: sin tráfico, el broker corta a los ~1.5 s
        let mut o = ClientOptions::new("quiet");
        o.keep_alive = 1;
        let mut q = MqttWsClient::connect(&url, o).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_secs(4), q.recv()).await.unwrap().unwrap().is_none());
    }
}
