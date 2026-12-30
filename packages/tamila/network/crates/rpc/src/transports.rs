use crate::peer::{Transport, MAX_MESSAGE};
use std::process::Stdio;
use tamila_connection::tcp::Framed;
use tamila_ws::{WsMessage, WsSocket};
use tokio::{io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader}, process::{Child, Command}, sync::mpsc};

const QUEUE: usize = 256;

/// Dos extremos conectados en memoria.
pub fn memory_pair() -> (Transport, Transport) {
    let (a_tx, a_rx) = mpsc::channel(QUEUE);
    let (b_tx, b_rx) = mpsc::channel(QUEUE);
    (Transport { tx: a_tx, rx: b_rx }, Transport { tx: b_tx, rx: a_rx })
}

/// Un mensaje JSON por frame (`u32 BE + UTF-8`).
pub fn from_framed<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(framed: Framed<S>) -> Transport {
    let (mut r, mut w) = framed.split();
    let (out_tx, mut out_rx) = mpsc::channel::<String>(QUEUE);
    let (in_tx, in_rx) = mpsc::channel::<String>(QUEUE);
    tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await { if w.send_frame(m.as_bytes()).await.is_err() { break; } }
    });
    tokio::spawn(async move {
        while let Ok(Some(f)) = r.recv_frame().await {
            let Ok(s) = String::from_utf8(f) else { break };
            if in_tx.send(s).await.is_err() { break; }
        }
    });
    Transport { tx: out_tx, rx: in_rx }
}

/// Un mensaje JSON por frame de texto (los binarios se interpretan como UTF-8).
pub fn from_ws(mut sock: WsSocket) -> Transport {
    let (out_tx, mut out_rx) = mpsc::channel::<String>(QUEUE);
    let (in_tx, in_rx) = mpsc::channel::<String>(QUEUE);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                m = out_rx.recv() => match m {
                    Some(m) => if sock.send_text(m).await.is_err() { break },
                    None => break,
                },
                m = sock.recv() => {
                    let s = match m { Some(WsMessage::Text(s)) => s, Some(WsMessage::Binary(b)) => match String::from_utf8(b) { Ok(s) => s, Err(_) => break }, None => break };
                    if in_tx.send(s).await.is_err() { break; }
                }
            }
        }
    });
    Transport { tx: out_tx, rx: in_rx }
}

/// JSON delimitado por saltos de línea (transporte stdio de MCP). Los mensajes no pueden contener `\n`.
pub fn from_lines<R, W>(reader: R, mut writer: W) -> Transport
where R: AsyncRead + Unpin + Send + 'static, W: AsyncWrite + Unpin + Send + 'static {
    let (out_tx, mut out_rx) = mpsc::channel::<String>(QUEUE);
    let (in_tx, in_rx) = mpsc::channel::<String>(QUEUE);
    tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if m.contains('\n') { continue; } // serde_json::to_string nunca emite saltos de línea; defensa ante otros orígenes
            if writer.write_all(m.as_bytes()).await.is_err() || writer.write_all(b"\n").await.is_err() || writer.flush().await.is_err() { break; }
        }
    });
    tokio::spawn(async move {
        let mut rd = BufReader::new(reader);
        loop {
            let mut line = Vec::new();
            // tope por línea: evita que un peer hostil nos haga reservar memoria sin límite
            let n = match (&mut rd).take(MAX_MESSAGE as u64 + 1).read_until(b'\n', &mut line).await { Ok(n) => n, Err(_) => break };
            if n == 0 || (line.len() > MAX_MESSAGE && line.last() != Some(&b'\n')) { break; }
            while matches!(line.last(), Some(b'\n' | b'\r')) { line.pop(); }
            if line.is_empty() { continue; }
            let Ok(s) = String::from_utf8(line) else { break };
            if in_tx.send(s).await.is_err() { break; }
        }
    });
    Transport { tx: out_tx, rx: in_rx }
}

/// Este proceso actuando como servidor stdio.
pub fn stdio_self() -> Transport { from_lines(tokio::io::stdin(), tokio::io::stdout()) }

/// Lanza un proceso hijo y habla JSON por líneas con su stdin/stdout. El hijo se mata al soltar el `Child`.
pub fn spawn_child(program: &str, args: &[&str]) -> std::io::Result<(Transport, Child)> {
    let mut child = Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
    let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    Ok((from_lines(stdout, stdin), child))
}
