//! MQTT 3.1.1 para mensajería interna del editor (telemetría, eventos de plugins, logs).
//!
//! Alcance: QoS 0 y 1, retained, will, wildcards `+`/`#`. QoS 2 no se soporta (se rechaza al
//! publicar y se degrada a QoS 1 al suscribir, como permite la especificación).
//! - este módulo: [`Packet`], codec incremental, validación de topics y [`Router`] (núcleo del broker, sin IO).
//! - [`ws_impl`]: cliente y broker sobre WebSocket (subprotocolo `mqtt`).
pub mod ws_impl;

use std::collections::{BTreeMap, HashMap};

#[derive(Debug, thiserror::Error)]
pub enum MqttError {
    #[error("paquete malformado: {0}")]
    Malformed(&'static str),
    #[error("paquete demasiado grande: {0} > {1}")]
    TooLarge(usize, usize),
    #[error("no soportado: {0}")]
    Unsupported(&'static str),
    #[error("websocket: {0}")]
    Ws(#[from] tamila_ws::WsError),
    #[error("protocolo: {0}")]
    Protocol(String),
    #[error("conexión rechazada (código {0})")]
    Refused(u8),
    #[error("conexión cerrada")]
    Closed,
    #[error("tiempo de espera agotado")]
    Timeout,
}
pub type Result<T> = std::result::Result<T, MqttError>;

pub const MAX_REMAINING: usize = 268_435_455;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum QoS { AtMostOnce = 0, AtLeastOnce = 1 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Will { pub topic: String, pub payload: Vec<u8>, pub qos: QoS, pub retain: bool }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connect {
    pub client_id: String,
    pub keep_alive: u16,
    pub clean_session: bool,
    pub username: Option<String>,
    pub password: Option<Vec<u8>>,
    pub will: Option<Will>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publish {
    pub dup: bool,
    pub qos: QoS,
    pub retain: bool,
    pub topic: String,
    pub packet_id: Option<u16>,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet {
    Connect(Connect),
    ConnAck { session_present: bool, code: u8 },
    Publish(Publish),
    PubAck(u16),
    Subscribe { id: u16, filters: Vec<(String, QoS)> },
    SubAck { id: u16, codes: Vec<u8> },
    Unsubscribe { id: u16, filters: Vec<String> },
    UnsubAck(u16),
    PingReq,
    PingResp,
    Disconnect,
}

// ---------- validación de topics ----------

pub fn validate_topic_name(t: &str) -> Result<()> {
    if t.is_empty() || t.len() > 65535 { return Err(MqttError::Malformed("topic vacío o demasiado largo")); }
    if t.contains(['+', '#', '\0']) { return Err(MqttError::Malformed("topic con wildcard o NUL")); }
    Ok(())
}

pub fn validate_topic_filter(f: &str) -> Result<()> {
    if f.is_empty() || f.len() > 65535 || f.contains('\0') { return Err(MqttError::Malformed("filtro inválido")); }
    let levels: Vec<&str> = f.split('/').collect();
    for (i, l) in levels.iter().enumerate() {
        if l.contains('#') && (*l != "#" || i != levels.len() - 1) { return Err(MqttError::Malformed("'#' solo como último nivel completo")); }
        if l.contains('+') && *l != "+" { return Err(MqttError::Malformed("'+' debe ocupar un nivel completo")); }
    }
    Ok(())
}

/// ¿El filtro casa con el topic? `$`-topics no casan con wildcards en el primer nivel.
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    if topic.starts_with('$') && (filter.starts_with('+') || filter.starts_with('#')) { return false; }
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

// ---------- codec ----------

fn put_str(out: &mut Vec<u8>, s: &str) -> Result<()> {
    if s.len() > 65535 { return Err(MqttError::Malformed("string > 65535")); }
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}
fn put_bin(out: &mut Vec<u8>, b: &[u8]) -> Result<()> {
    if b.len() > 65535 { return Err(MqttError::Malformed("campo binario > 65535")); }
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
    Ok(())
}

pub fn encode(p: &Packet) -> Result<Vec<u8>> {
    let (first, body): (u8, Vec<u8>) = match p {
        Packet::Connect(c) => {
            let mut b = Vec::new();
            put_str(&mut b, "MQTT")?;
            b.push(4);
            let mut fl = 0u8;
            if c.clean_session { fl |= 0x02; }
            if let Some(w) = &c.will { fl |= 0x04 | ((w.qos as u8) << 3) | if w.retain { 0x20 } else { 0 }; }
            if c.password.is_some() && c.username.is_none() { return Err(MqttError::Malformed("password sin username")); }
            if c.username.is_some() { fl |= 0x80; }
            if c.password.is_some() { fl |= 0x40; }
            b.push(fl);
            b.extend_from_slice(&c.keep_alive.to_be_bytes());
            put_str(&mut b, &c.client_id)?;
            if let Some(w) = &c.will { validate_topic_name(&w.topic)?; put_str(&mut b, &w.topic)?; put_bin(&mut b, &w.payload)?; }
            if let Some(u) = &c.username { put_str(&mut b, u)?; }
            if let Some(pw) = &c.password { put_bin(&mut b, pw)?; }
            (0x10, b)
        }
        Packet::ConnAck { session_present, code } => (0x20, vec![*session_present as u8, *code]),
        Packet::Publish(m) => {
            validate_topic_name(&m.topic)?;
            let mut b = Vec::new();
            put_str(&mut b, &m.topic)?;
            match (m.qos, m.packet_id) {
                (QoS::AtMostOnce, None) => {}
                (QoS::AtLeastOnce, Some(id)) if id != 0 => b.extend_from_slice(&id.to_be_bytes()),
                _ => return Err(MqttError::Malformed("packet id inconsistente con QoS")),
            }
            b.extend_from_slice(&m.payload);
            (0x30 | ((m.dup as u8) << 3) | ((m.qos as u8) << 1) | m.retain as u8, b)
        }
        Packet::PubAck(id) => (0x40, id.to_be_bytes().to_vec()),
        Packet::Subscribe { id, filters } => {
            if filters.is_empty() || *id == 0 { return Err(MqttError::Malformed("SUBSCRIBE vacío o id 0")); }
            let mut b = id.to_be_bytes().to_vec();
            for (f, q) in filters { validate_topic_filter(f)?; put_str(&mut b, f)?; b.push(*q as u8); }
            (0x82, b)
        }
        Packet::SubAck { id, codes } => { let mut b = id.to_be_bytes().to_vec(); b.extend_from_slice(codes); (0x90, b) }
        Packet::Unsubscribe { id, filters } => {
            if filters.is_empty() || *id == 0 { return Err(MqttError::Malformed("UNSUBSCRIBE vacío o id 0")); }
            let mut b = id.to_be_bytes().to_vec();
            for f in filters { put_str(&mut b, f)?; }
            (0xA2, b)
        }
        Packet::UnsubAck(id) => (0xB0, id.to_be_bytes().to_vec()),
        Packet::PingReq => (0xC0, vec![]),
        Packet::PingResp => (0xD0, vec![]),
        Packet::Disconnect => (0xE0, vec![]),
    };
    if body.len() > MAX_REMAINING { return Err(MqttError::TooLarge(body.len(), MAX_REMAINING)); }
    let mut out = Vec::with_capacity(body.len() + 5);
    out.push(first);
    let mut n = body.len();
    loop {
        let mut byte = (n % 128) as u8;
        n /= 128;
        if n > 0 { byte |= 0x80; }
        out.push(byte);
        if n == 0 { break; }
    }
    out.extend_from_slice(&body);
    Ok(out)
}

struct Rd<'a> { b: &'a [u8], pos: usize }
impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.b.len() - self.pos < n { return Err(MqttError::Malformed("cuerpo truncado")); }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    fn u16(&mut self) -> Result<u16> { Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap())) }
    fn bin(&mut self) -> Result<&'a [u8]> { let n = self.u16()? as usize; self.take(n) }
    fn str(&mut self) -> Result<String> {
        let s = std::str::from_utf8(self.bin()?).map_err(|_| MqttError::Malformed("UTF-8 inválido"))?;
        if s.contains('\0') { return Err(MqttError::Malformed("NUL en string")); }
        Ok(s.to_string())
    }
    fn rest(&mut self) -> &'a [u8] { let s = &self.b[self.pos..]; self.pos = self.b.len(); s }
    fn done(&self) -> bool { self.pos == self.b.len() }
}

fn qos_of(v: u8) -> Result<QoS> {
    match v { 0 => Ok(QoS::AtMostOnce), 1 => Ok(QoS::AtLeastOnce), 2 => Err(MqttError::Unsupported("QoS 2")), _ => Err(MqttError::Malformed("QoS inválido")) }
}

/// Decodifica un paquete del inicio de `buf`. `Ok(None)` = faltan bytes; `Ok(Some((p, n)))` consume `n`.
pub fn decode(buf: &[u8], max_packet: usize) -> Result<Option<(Packet, usize)>> {
    if buf.is_empty() { return Ok(None); }
    let first = buf[0];
    let (mut rem, mut mult, mut i) = (0usize, 1usize, 1usize);
    loop {
        let Some(&b) = buf.get(i) else { return Ok(None) };
        rem += (b & 0x7F) as usize * mult;
        i += 1;
        if b & 0x80 == 0 { break; }
        mult *= 128;
        if i > 4 { return Err(MqttError::Malformed("remaining length > 4 bytes")); }
    }
    if rem > max_packet { return Err(MqttError::TooLarge(rem, max_packet)); }
    if buf.len() < i + rem { return Ok(None); }
    let mut r = Rd { b: &buf[i..i + rem], pos: 0 };
    let (ty, fl) = (first >> 4, first & 0x0F);
    let need_flags = |want: u8| if fl == want { Ok(()) } else { Err(MqttError::Malformed("flags de cabecera inválidos")) };
    let pkt = match ty {
        1 => {
            need_flags(0)?;
            if r.bin()? != b"MQTT" || r.u8()? != 4 { return Err(MqttError::Unsupported("solo MQTT 3.1.1")); }
            let f = r.u8()?;
            if f & 1 != 0 { return Err(MqttError::Malformed("bit reservado de CONNECT")); }
            let (user, pass, will_retain, will_qos, will) = (f & 0x80 != 0, f & 0x40 != 0, f & 0x20 != 0, (f >> 3) & 3, f & 0x04 != 0);
            if pass && !user { return Err(MqttError::Malformed("password sin username")); }
            if !will && (will_retain || will_qos != 0) { return Err(MqttError::Malformed("flags de will sin will")); }
            let keep_alive = r.u16()?;
            let client_id = r.str()?;
            let will = if will {
                let topic = r.str()?;
                validate_topic_name(&topic)?;
                Some(Will { topic, payload: r.bin()?.to_vec(), qos: qos_of(will_qos)?, retain: will_retain })
            } else { None };
            let username = if user { Some(r.str()?) } else { None };
            let password = if pass { Some(r.bin()?.to_vec()) } else { None };
            Packet::Connect(Connect { client_id, keep_alive, clean_session: f & 2 != 0, username, password, will })
        }
        2 => { need_flags(0)?; let (a, c) = (r.u8()?, r.u8()?); if a > 1 { return Err(MqttError::Malformed("CONNACK flags")); } Packet::ConnAck { session_present: a == 1, code: c } }
        3 => {
            let (dup, retain) = (fl & 8 != 0, fl & 1 != 0);
            let qos = qos_of((fl >> 1) & 3)?;
            let topic = r.str()?;
            validate_topic_name(&topic)?;
            let packet_id = if qos == QoS::AtLeastOnce {
                let id = r.u16()?;
                if id == 0 { return Err(MqttError::Malformed("packet id 0")); }
                Some(id)
            } else { None };
            Packet::Publish(Publish { dup, qos, retain, topic, packet_id, payload: r.rest().to_vec() })
        }
        4 => { need_flags(0)?; Packet::PubAck(r.u16()?) }
        8 => {
            need_flags(2)?;
            let id = r.u16()?;
            let mut filters = Vec::new();
            while !r.done() {
                let f = r.str()?;
                validate_topic_filter(&f)?;
                let q = r.u8()?;
                if q > 2 { return Err(MqttError::Malformed("QoS solicitado inválido")); }
                filters.push((f, if q == 0 { QoS::AtMostOnce } else { QoS::AtLeastOnce })); // QoS 2 se degrada
            }
            if filters.is_empty() || id == 0 { return Err(MqttError::Malformed("SUBSCRIBE vacío o id 0")); }
            Packet::Subscribe { id, filters }
        }
        9 => { need_flags(0)?; let id = r.u16()?; Packet::SubAck { id, codes: r.rest().to_vec() } }
        10 => {
            need_flags(2)?;
            let id = r.u16()?;
            let mut filters = Vec::new();
            while !r.done() { let f = r.str()?; validate_topic_filter(&f)?; filters.push(f); }
            if filters.is_empty() || id == 0 { return Err(MqttError::Malformed("UNSUBSCRIBE vacío o id 0")); }
            Packet::Unsubscribe { id, filters }
        }
        11 => { need_flags(0)?; Packet::UnsubAck(r.u16()?) }
        12 | 13 | 14 => {
            need_flags(0)?;
            if rem != 0 { return Err(MqttError::Malformed("paquete sin cuerpo con cuerpo")); }
            match ty { 12 => Packet::PingReq, 13 => Packet::PingResp, _ => Packet::Disconnect }
        }
        5..=7 => return Err(MqttError::Unsupported("QoS 2")),
        _ => return Err(MqttError::Malformed("tipo de paquete desconocido")),
    };
    if !r.done() { return Err(MqttError::Malformed("bytes sobrantes en el cuerpo")); }
    Ok(Some((pkt, i + rem)))
}

// ---------- router (núcleo del broker) ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub client: String,
    pub topic: String,
    pub payload: Vec<u8>,
    pub qos: QoS,
    pub retain: bool,
}

#[derive(Debug, Clone)]
struct Retained { payload: Vec<u8>, qos: QoS }

#[derive(Debug, Default)]
pub struct Router {
    subs: HashMap<String, Vec<(String, QoS)>>,
    retained: BTreeMap<String, Retained>,
    max_retained: usize,
}

impl Router {
    pub fn new(max_retained: usize) -> Self { Self { max_retained, ..Default::default() } }
    pub fn retained_count(&self) -> usize { self.retained.len() }
    pub fn subscription_count(&self, client: &str) -> usize { self.subs.get(client).map_or(0, Vec::len) }

    /// Registra filtros (reemplaza QoS si ya existía). Devuelve los códigos SUBACK y los retained a entregar.
    pub fn subscribe(&mut self, client: &str, filters: &[(String, QoS)]) -> (Vec<u8>, Vec<Delivery>) {
        let mut out = Vec::new();
        let list = self.subs.entry(client.to_string()).or_default();
        for (f, q) in filters {
            match list.iter_mut().find(|(g, _)| g == f) { Some(e) => e.1 = *q, None => list.push((f.clone(), *q)) }
            for (t, r) in self.retained.iter().filter(|(t, _)| topic_matches(f, t)) {
                out.push(Delivery { client: client.to_string(), topic: t.clone(), payload: r.payload.clone(), qos: r.qos.min(*q), retain: true });
            }
        }
        (filters.iter().map(|(_, q)| *q as u8).collect(), out)
    }
    pub fn unsubscribe(&mut self, client: &str, filters: &[String]) {
        if let Some(l) = self.subs.get_mut(client) { l.retain(|(f, _)| !filters.contains(f)); if l.is_empty() { self.subs.remove(client); } }
    }
    pub fn remove_client(&mut self, client: &str) { self.subs.remove(client); }

    /// Calcula entregas: una por cliente (el QoS más alto entre sus filtros coincidentes, limitado por el del publish).
    pub fn publish(&mut self, topic: &str, payload: &[u8], qos: QoS, retain: bool) -> Vec<Delivery> {
        if retain {
            if payload.is_empty() { self.retained.remove(topic); }
            else if self.retained.contains_key(topic) || self.retained.len() < self.max_retained {
                self.retained.insert(topic.to_string(), Retained { payload: payload.to_vec(), qos });
            }
        }
        let mut out: Vec<Delivery> = self.subs.iter().filter_map(|(c, l)| {
            l.iter().filter(|(f, _)| topic_matches(f, topic)).map(|(_, q)| *q).max()
                .map(|q| Delivery { client: c.clone(), topic: topic.to_string(), payload: payload.to_vec(), qos: q.min(qos), retain: false })
        }).collect();
        out.sort_by(|a, b| a.client.cmp(&b.client));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(p: Packet) {
        let b = encode(&p).unwrap();
        let (back, n) = decode(&b, 1 << 20).unwrap().unwrap();
        assert_eq!((back, n), (p, b.len()));
    }

    #[test]
    fn packets_roundtrip() {
        rt(Packet::Connect(Connect { client_id: "ed".into(), keep_alive: 30, clean_session: true, username: Some("u".into()), password: Some(b"p".to_vec()), will: Some(Will { topic: "w/t".into(), payload: b"bye".to_vec(), qos: QoS::AtLeastOnce, retain: true }) }));
        rt(Packet::Connect(Connect { client_id: String::new(), keep_alive: 0, clean_session: false, username: None, password: None, will: None }));
        rt(Packet::ConnAck { session_present: true, code: 0 });
        rt(Packet::Publish(Publish { dup: false, qos: QoS::AtMostOnce, retain: true, topic: "a/b".into(), packet_id: None, payload: vec![1; 300] }));
        rt(Packet::Publish(Publish { dup: true, qos: QoS::AtLeastOnce, retain: false, topic: "a".into(), packet_id: Some(7), payload: vec![] }));
        rt(Packet::PubAck(9));
        rt(Packet::Subscribe { id: 1, filters: vec![("a/+".into(), QoS::AtLeastOnce), ("#".into(), QoS::AtMostOnce)] });
        rt(Packet::SubAck { id: 1, codes: vec![0, 1, 0x80] });
        rt(Packet::Unsubscribe { id: 2, filters: vec!["a/+".into()] });
        rt(Packet::UnsubAck(2));
        for p in [Packet::PingReq, Packet::PingResp, Packet::Disconnect] { rt(p); }
        // payload grande: remaining length de 3 bytes
        rt(Packet::Publish(Publish { dup: false, qos: QoS::AtMostOnce, retain: false, topic: "big".into(), packet_id: None, payload: vec![0; 100_000] }));
    }

    #[test]
    fn incremental_decode_and_pipelining() {
        let a = encode(&Packet::PingReq).unwrap();
        let b = encode(&Packet::PubAck(5)).unwrap();
        let both = [a.clone(), b.clone()].concat();
        for n in 0..a.len() { assert!(decode(&both[..n], 1024).unwrap().is_none()); }
        let (p, used) = decode(&both, 1024).unwrap().unwrap();
        assert_eq!((p, used), (Packet::PingReq, a.len()));
        assert_eq!(decode(&both[used..], 1024).unwrap().unwrap().0, Packet::PubAck(5));
    }

    #[test]
    fn malformed_and_hostile() {
        assert!(decode(&[0x30, 0xFF, 0xFF, 0xFF, 0xFF, 0x01], 1 << 30).is_err(), "remaining length de 5 bytes");
        assert!(matches!(decode(&[0x30, 0x80, 0x80, 0x80, 0x01], 1000), Err(MqttError::TooLarge(..))));
        assert!(decode(&[0x00, 0x00], 10).is_err(), "tipo 0");
        assert!(decode(&[0xC0, 0x01, 0x00], 10).is_err(), "PINGREQ con cuerpo");
        assert!(decode(&[0x80, 0x03, 0, 1, 0], 10).is_err(), "SUBSCRIBE con flags 0 en vez de 2");
        assert!(matches!(decode(&[0x34, 0x05, 0, 1, b'a', 0, 1], 10), Err(MqttError::Unsupported(_))), "PUBLISH QoS 2");
        assert!(decode(&[0x32, 0x05, 0, 1, b'a', 0, 0], 10).is_err(), "packet id 0");
        let bad_utf8 = [0x30, 0x04, 0, 2, 0xFF, 0xFE];
        assert!(decode(&bad_utf8, 10).is_err());
        assert!(encode(&Packet::Publish(Publish { dup: false, qos: QoS::AtMostOnce, retain: false, topic: "a/#".into(), packet_id: None, payload: vec![] })).is_err());
        assert!(encode(&Packet::Publish(Publish { dup: false, qos: QoS::AtLeastOnce, retain: false, topic: "a".into(), packet_id: None, payload: vec![] })).is_err());
        // fuzz mínimo determinista: nunca panic
        let mut x = 0x9E37_79B9u32;
        for _ in 0..20_000 {
            let len = (x % 40) as usize;
            let buf: Vec<u8> = (0..len).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
            let _ = decode(&buf, 4096);
        }
    }

    #[test]
    fn topic_rules() {
        for (f, t, ok) in [
            ("a/b", "a/b", true), ("a/+", "a/x", true), ("a/+", "a/x/y", false), ("a/#", "a", true), ("a/#", "a/x/y", true),
            ("#", "any/thing", true), ("+/b", "a/b", true), ("a/b", "a", false), ("a", "a/b", false),
            ("#", "$SYS/x", false), ("+/x", "$SYS/x", false), ("$SYS/#", "$SYS/x", true),
        ] { assert_eq!(topic_matches(f, t), ok, "{f} vs {t}"); }
        for good in ["a", "a/b", "+", "#", "a/+/c", "a/#", "+/+"] { assert!(validate_topic_filter(good).is_ok(), "{good}"); }
        for bad in ["", "a/b#", "a#", "#/a", "a+/b", "a/+b", "a\0"] { assert!(validate_topic_filter(bad).is_err(), "{bad:?}"); }
        assert!(validate_topic_name("a/+").is_err() && validate_topic_name("").is_err() && validate_topic_name("a/b").is_ok());
    }

    #[test]
    fn router_delivery_and_retained() {
        let mut r = Router::new(10);
        r.subscribe("c1", &[("sensors/+/temp".into(), QoS::AtLeastOnce)]);
        r.subscribe("c2", &[("sensors/#".into(), QoS::AtMostOnce), ("sensors/a/temp".into(), QoS::AtLeastOnce)]);
        let d = r.publish("sensors/a/temp", b"21", QoS::AtLeastOnce, false);
        assert_eq!(d.iter().map(|x| (x.client.as_str(), x.qos)).collect::<Vec<_>>(), [("c1", QoS::AtLeastOnce), ("c2", QoS::AtLeastOnce)], "una entrega por cliente, QoS máximo");
        assert_eq!(r.publish("sensors/a/temp", b"21", QoS::AtMostOnce, false).iter().map(|x| x.qos).collect::<Vec<_>>(), [QoS::AtMostOnce; 2]);
        assert!(r.publish("other", b"x", QoS::AtMostOnce, false).is_empty());

        r.publish("cfg/theme", b"dark", QoS::AtLeastOnce, true);
        let (codes, ret) = r.subscribe("late", &[("cfg/#".into(), QoS::AtMostOnce)]);
        assert_eq!(codes, [0]);
        assert_eq!((ret.len(), ret[0].retain, ret[0].qos, &ret[0].payload[..]), (1, true, QoS::AtMostOnce, &b"dark"[..]));
        r.publish("cfg/theme", b"", QoS::AtMostOnce, true); // payload vacío borra
        assert_eq!(r.retained_count(), 0);
        r.unsubscribe("c1", &["sensors/+/temp".into()]);
        assert_eq!(r.subscription_count("c1"), 0);
        r.remove_client("c2");
        assert!(r.publish("sensors/a/temp", b"1", QoS::AtMostOnce, false).is_empty());
        // tope de retained
        let mut small = Router::new(1);
        small.publish("a", b"1", QoS::AtMostOnce, true);
        small.publish("b", b"2", QoS::AtMostOnce, true);
        small.publish("a", b"3", QoS::AtMostOnce, true);
        assert_eq!(small.retained_count(), 1);
    }
}
