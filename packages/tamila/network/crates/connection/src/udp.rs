//! Datagramas: `[magic 0xA7][ver 1][flags u8][seq u32 LE][payload]`.
//! Sin retransmisión: detecta duplicados y reordenamientos extremos, el resto es del protocolo superior.
use crate::{ConnError, Result};
use std::{collections::HashMap, net::SocketAddr};
use tokio::net::{ToSocketAddrs, UdpSocket};

const MAGIC: u8 = 0xA7;
const VER: u8 = 1;
const HDR: usize = 7;
/// Cabe en un MTU de 1280 (IPv6 mínimo) con cabeceras IP/UDP.
pub const MAX_PAYLOAD: usize = 1200;
const MAX_PEERS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Datagram {
    pub seq: u32,
    pub flags: u8,
    pub payload: Vec<u8>,
}

/// Ventana deslizante de 64 secuencias (aritmética módulo 2^32).
#[derive(Debug, Default, Clone)]
pub struct ReplayWindow {
    highest: u32,
    mask: u64,
    started: bool,
}
impl ReplayWindow {
    pub fn new() -> Self { Self::default() }
    /// `true` si `seq` es nueva y se acepta; `false` si es duplicada o demasiado antigua.
    pub fn accept(&mut self, seq: u32) -> bool {
        if !self.started {
            *self = Self { highest: seq, mask: 1, started: true };
            return true;
        }
        let diff = seq.wrapping_sub(self.highest) as i32;
        if diff > 0 {
            let shift = diff as u32;
            self.mask = if shift >= 64 { 1 } else { (self.mask << shift) | 1 };
            self.highest = seq;
            true
        } else {
            let age = self.highest.wrapping_sub(seq);
            if age >= 64 || self.mask & (1 << age) != 0 { return false; }
            self.mask |= 1 << age;
            true
        }
    }
}

pub struct UdpChannel {
    sock: UdpSocket,
    peer: Option<SocketAddr>,
    seq: u32,
    windows: HashMap<SocketAddr, ReplayWindow>,
    dropped: u64,
}

impl UdpChannel {
    pub async fn bind(addr: impl ToSocketAddrs) -> Result<Self> {
        Ok(Self { sock: UdpSocket::bind(addr).await?, peer: None, seq: 0, windows: HashMap::new(), dropped: 0 })
    }
    /// Fija el peer por defecto (y filtra el tráfico de otros orígenes).
    pub async fn connect(&mut self, peer: impl ToSocketAddrs) -> Result<()> {
        self.sock.connect(peer).await?;
        self.peer = Some(self.sock.peer_addr()?);
        Ok(())
    }
    pub fn local_addr(&self) -> Result<SocketAddr> { Ok(self.sock.local_addr()?) }
    /// Datagramas descartados por magic/versión/tamaño inválidos o por replay.
    pub fn dropped(&self) -> u64 { self.dropped }

    fn frame(&mut self, flags: u8, payload: &[u8]) -> Result<Vec<u8>> {
        if payload.len() > MAX_PAYLOAD { return Err(ConnError::DatagramTooLarge(payload.len(), MAX_PAYLOAD)); }
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let mut b = Vec::with_capacity(HDR + payload.len());
        b.extend_from_slice(&[MAGIC, VER, flags]);
        b.extend_from_slice(&seq.to_le_bytes());
        b.extend_from_slice(payload);
        Ok(b)
    }

    pub async fn send(&mut self, flags: u8, payload: &[u8]) -> Result<()> {
        if self.peer.is_none() { return Err(ConnError::NoPeer); }
        let b = self.frame(flags, payload)?;
        self.sock.send(&b).await?;
        Ok(())
    }
    pub async fn send_to(&mut self, addr: SocketAddr, flags: u8, payload: &[u8]) -> Result<()> {
        let b = self.frame(flags, payload)?;
        self.sock.send_to(&b, addr).await?;
        Ok(())
    }

    /// Espera el siguiente datagrama válido y nuevo; los inválidos/duplicados se descartan.
    pub async fn recv(&mut self) -> Result<(Datagram, SocketAddr)> {
        let mut buf = [0u8; HDR + MAX_PAYLOAD + 1];
        loop {
            let (n, from) = self.sock.recv_from(&mut buf).await?;
            if n < HDR || n > HDR + MAX_PAYLOAD || buf[0] != MAGIC || buf[1] != VER { self.dropped += 1; continue; }
            if let Some(p) = self.peer { if p != from { self.dropped += 1; continue; } }
            let seq = u32::from_le_bytes(buf[3..7].try_into().unwrap());
            if !self.windows.contains_key(&from) && self.windows.len() >= MAX_PEERS { self.dropped += 1; continue; }
            if !self.windows.entry(from).or_default().accept(seq) { self.dropped += 1; continue; }
            return Ok((Datagram { seq, flags: buf[2], payload: buf[HDR..n].to_vec() }, from));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn replay_window_semantics() {
        let mut w = ReplayWindow::new();
        assert!(w.accept(100));
        assert!(!w.accept(100), "duplicado");
        assert!(w.accept(98), "fuera de orden pero dentro de la ventana");
        assert!(!w.accept(98));
        assert!(w.accept(170));
        assert!(!w.accept(100), "ya fuera de la ventana de 64");
        assert!(w.accept(169));
        // wraparound
        let mut w = ReplayWindow::new();
        assert!(w.accept(u32::MAX - 1));
        assert!(w.accept(u32::MAX));
        assert!(w.accept(1));
        assert!(w.accept(0));
        assert!(!w.accept(u32::MAX));
    }

    #[tokio::test]
    async fn loopback_send_recv_and_filters() {
        let mut a = UdpChannel::bind("127.0.0.1:0").await.unwrap();
        let mut b = UdpChannel::bind("127.0.0.1:0").await.unwrap();
        let (aa, ba) = (a.local_addr().unwrap(), b.local_addr().unwrap());
        a.connect(ba).await.unwrap();
        b.connect(aa).await.unwrap();
        a.send(3, b"uno").await.unwrap();
        a.send(0, b"dos").await.unwrap();
        let (d1, from) = b.recv().await.unwrap();
        assert_eq!((d1.seq, d1.flags, &d1.payload[..], from), (0, 3, &b"uno"[..], aa));
        assert_eq!(b.recv().await.unwrap().0.seq, 1);
        assert!(matches!(a.send(0, &vec![0; MAX_PAYLOAD + 1]).await, Err(ConnError::DatagramTooLarge(..))));

        // basura cruda y replay: se descartan y el siguiente válido llega
        let raw = UdpChannel::bind("127.0.0.1:0").await.unwrap();
        let mut c = UdpChannel::bind("127.0.0.1:0").await.unwrap();
        let ca = c.local_addr().unwrap();
        raw.sock.send_to(b"garbage!!", ca).await.unwrap();
        let mut dg = vec![MAGIC, VER, 0];
        dg.extend_from_slice(&5u32.to_le_bytes());
        dg.extend_from_slice(b"x");
        raw.sock.send_to(&dg, ca).await.unwrap();
        raw.sock.send_to(&dg, ca).await.unwrap(); // replay
        dg[3..7].copy_from_slice(&6u32.to_le_bytes());
        raw.sock.send_to(&dg, ca).await.unwrap();
        let t = Duration::from_secs(2);
        assert_eq!(tokio::time::timeout(t, c.recv()).await.unwrap().unwrap().0.seq, 5);
        assert_eq!(tokio::time::timeout(t, c.recv()).await.unwrap().unwrap().0.seq, 6);
        assert_eq!(c.dropped(), 2);
        assert!(matches!(UdpChannel::bind("127.0.0.1:0").await.unwrap().send(0, b"x").await, Err(ConnError::NoPeer)));
    }
}
