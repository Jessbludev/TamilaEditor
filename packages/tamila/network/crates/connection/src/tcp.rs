use crate::{ConnError, Result};
use std::net::SocketAddr;
use tamila_proto::{Contract, Envelope};
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, net::{TcpListener, TcpStream, ToSocketAddrs}};

pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// Escribe `[len u32 BE][data]` en un único `write_all`.
pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, data: &[u8], max: usize) -> Result<()> {
    if data.len() > max { return Err(ConnError::FrameTooLarge(data.len(), max)); }
    let mut buf = Vec::with_capacity(4 + data.len());
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(data);
    w.write_all(&buf).await?;
    w.flush().await?;
    Ok(())
}

/// `Ok(None)` si el peer cerró limpiamente entre frames. El tamaño se valida ANTES de reservar memoria.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R, max: usize) -> Result<Option<Vec<u8>>> {
    let mut hdr = [0u8; 4];
    if r.read(&mut hdr[..1]).await? == 0 { return Ok(None); }
    r.read_exact(&mut hdr[1..]).await?;
    let len = u32::from_be_bytes(hdr) as usize;
    if len > max { return Err(ConnError::FrameTooLarge(len, max)); }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

pub struct Framed<S> {
    io: S,
    max_frame: usize,
}

pub type FramedTcp = Framed<TcpStream>;

impl<S: AsyncRead + AsyncWrite + Unpin> Framed<S> {
    pub fn new(io: S) -> Self { Self { io, max_frame: MAX_FRAME } }
    pub fn with_max_frame(mut self, max: usize) -> Self { self.max_frame = max.min(MAX_FRAME); self }
    pub fn into_inner(self) -> S { self.io }
    pub fn get_ref(&self) -> &S { &self.io }

    pub async fn send_frame(&mut self, data: &[u8]) -> Result<()> { write_frame(&mut self.io, data, self.max_frame).await }
    pub async fn recv_frame(&mut self) -> Result<Option<Vec<u8>>> { read_frame(&mut self.io, self.max_frame).await }

    pub async fn send_envelope(&mut self, e: &Envelope) -> Result<()> { self.send_frame(&e.to_bytes()).await }
    pub async fn recv_envelope(&mut self) -> Result<Option<Envelope>> {
        match self.recv_frame().await? {
            Some(b) => Ok(Some(Envelope::from_bytes(&b)?)),
            None => Ok(None),
        }
    }
    pub async fn send<C: Contract>(&mut self, msg: &C, flags: u8, correlation: u32) -> Result<()> {
        self.send_envelope(&Envelope::seal(msg, flags, correlation)).await
    }

    /// Divide en lector/escritor independientes (para tareas separadas; `recv_*` no es cancel-safe).
    pub fn split(self) -> (FrameReader<tokio::io::ReadHalf<S>>, FrameWriter<tokio::io::WriteHalf<S>>) {
        let max = self.max_frame;
        let (r, w) = tokio::io::split(self.io);
        (FrameReader { r, max }, FrameWriter { w, max })
    }
}

pub struct FrameReader<R> { r: R, max: usize }
impl<R: AsyncRead + Unpin> FrameReader<R> {
    pub async fn recv_frame(&mut self) -> Result<Option<Vec<u8>>> { read_frame(&mut self.r, self.max).await }
    pub async fn recv_envelope(&mut self) -> Result<Option<Envelope>> {
        Ok(match self.recv_frame().await? { Some(b) => Some(Envelope::from_bytes(&b)?), None => None })
    }
}
pub struct FrameWriter<W> { w: W, max: usize }
impl<W: AsyncWrite + Unpin> FrameWriter<W> {
    pub async fn send_frame(&mut self, d: &[u8]) -> Result<()> { write_frame(&mut self.w, d, self.max).await }
    pub async fn send_envelope(&mut self, e: &Envelope) -> Result<()> { self.send_frame(&e.to_bytes()).await }
}

pub async fn connect(addr: impl ToSocketAddrs) -> Result<FramedTcp> {
    let s = TcpStream::connect(addr).await?;
    s.set_nodelay(true)?;
    Ok(Framed::new(s))
}

pub struct TcpServer {
    listener: TcpListener,
}
impl TcpServer {
    pub async fn bind(addr: impl ToSocketAddrs) -> Result<Self> { Ok(Self { listener: TcpListener::bind(addr).await? }) }
    pub fn local_addr(&self) -> Result<SocketAddr> { Ok(self.listener.local_addr()?) }
    pub async fn accept(&self) -> Result<(FramedTcp, SocketAddr)> {
        let (s, a) = self.listener.accept().await?;
        s.set_nodelay(true)?;
        Ok((Framed::new(s), a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_roundtrip_over_real_tcp() {
        let srv = TcpServer::bind("127.0.0.1:0").await.unwrap();
        let addr = srv.local_addr().unwrap();
        let t = tokio::spawn(async move {
            let (mut c, _) = srv.accept().await.unwrap();
            while let Some(f) = c.recv_frame().await.unwrap() { c.send_frame(&f).await.unwrap(); }
        });
        let mut c = connect(addr).await.unwrap();
        for payload in [vec![], vec![1u8; 10], vec![7u8; 300_000]] {
            c.send_frame(&payload).await.unwrap();
            assert_eq!(c.recv_frame().await.unwrap().unwrap(), payload);
        }
        drop(c);
        t.await.unwrap();
    }

    #[tokio::test]
    async fn rejects_oversized_before_allocating() {
        let (a, b) = tokio::io::duplex(1024);
        let mut tx = Framed::new(a);
        let mut rx = Framed::new(b).with_max_frame(100);
        assert!(matches!(tx.send_frame(&vec![0; 101]).await, Ok(())), "el emisor sin límite estricto envía");
        assert!(matches!(rx.recv_frame().await, Err(ConnError::FrameTooLarge(101, 100))));
        // y el emisor con límite lo rechaza localmente
        let (c, _d) = tokio::io::duplex(64);
        assert!(matches!(Framed::new(c).with_max_frame(10).send_frame(&[0; 11]).await, Err(ConnError::FrameTooLarge(11, 10))));
    }

    #[tokio::test]
    async fn clean_eof_vs_truncated_frame() {
        let (a, b) = tokio::io::duplex(64);
        drop(a);
        assert!(Framed::new(b).recv_frame().await.unwrap().is_none());
        let (mut a, b) = tokio::io::duplex(64);
        a.write_all(&[0, 0, 0, 10, 1, 2, 3]).await.unwrap(); // promete 10, entrega 3
        drop(a);
        assert!(matches!(Framed::new(b).recv_frame().await, Err(ConnError::Io(_))));
    }

    #[tokio::test]
    async fn split_halves_work_independently() {
        let (a, b) = tokio::io::duplex(1024);
        let (mut r, _w) = Framed::new(a).split();
        let (_r2, mut w2) = Framed::new(b).split();
        w2.send_frame(b"hola").await.unwrap();
        assert_eq!(r.recv_frame().await.unwrap().unwrap(), b"hola");
    }
}
