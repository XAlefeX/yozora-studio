//! Servidor HTTP local (só 127.0.0.1) que entrega o arquivo do torrent ao mpv
//! com suporte a `Range` (seek). Cada stream tem um token aleatório na URL.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    /// 416 Range Not Satisfiable
    Unsatisfiable,
}

/// Interpreta `Range: bytes=…` para um arquivo de `size` bytes.
/// Devolve `(início, fim)` inclusivos. Só a primeira faixa é atendida.
pub fn parse_range(header: &str, size: u64) -> Result<(u64, u64), RangeError> {
    let spec = header.trim().strip_prefix("bytes=").ok_or(RangeError::Unsatisfiable)?;
    let first = spec.split(',').next().unwrap_or("").trim();
    let (a, b) = first.split_once('-').ok_or(RangeError::Unsatisfiable)?;
    if size == 0 {
        return Err(RangeError::Unsatisfiable);
    }
    let last = size - 1;
    let (start, end) = if a.trim().is_empty() {
        let n: u64 = b.trim().parse().map_err(|_| RangeError::Unsatisfiable)?;
        if n == 0 {
            return Err(RangeError::Unsatisfiable);
        }
        (size.saturating_sub(n), last)
    } else {
        let s: u64 = a.trim().parse().map_err(|_| RangeError::Unsatisfiable)?;
        let e = if b.trim().is_empty() {
            last
        } else {
            b.trim().parse::<u64>().map_err(|_| RangeError::Unsatisfiable)?.min(last)
        };
        (s, e)
    };
    if start > end || start > last {
        return Err(RangeError::Unsatisfiable);
    }
    Ok((start, end))
}

use std::collections::HashMap;
use std::io::SeekFrom;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use librqbit::ManagedTorrent;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Arquivo de um torrent servido ao player.
#[derive(Clone)]
pub struct StreamSource {
    pub torrent: Arc<ManagedTorrent>,
    pub file_id: usize,
    pub size: u64,
    pub name: String,
    /// Último byte entregue ao player.
    pub last_read: Arc<AtomicU64>,
}

type Sources = Arc<Mutex<HashMap<String, StreamSource>>>;

pub struct StreamServer {
    port: u16,
    sources: Sources,
}

impl StreamServer {
    /// Sobe o servidor em 127.0.0.1 numa porta livre.
    pub async fn start() -> std::io::Result<Arc<StreamServer>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let sources: Sources = Arc::default();
        let accept_sources = Arc::clone(&sources);
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { continue };
                let s = Arc::clone(&accept_sources);
                tokio::spawn(async move {
                    let _ = serve(sock, s).await;
                });
            }
        });
        Ok(Arc::new(StreamServer { port, sources }))
    }

    /// Registra a fonte e devolve `(token, url)`. O token aleatório impede que
    /// outros programas ou sites adivinhem a URL.
    pub fn register(&self, source: StreamSource) -> (String, String) {
        let token = format!("{:032x}", rand::random::<u128>());
        let safe: String = source
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
            .collect();
        let url = format!("http://127.0.0.1:{}/s/{token}/{safe}", self.port);
        if let Ok(mut g) = self.sources.lock() {
            g.insert(token.clone(), source);
        }
        (token, url)
    }

    pub fn unregister(&self, token: &str) {
        if let Ok(mut g) = self.sources.lock() {
            g.remove(token);
        }
    }
}

fn mime_for(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    match low.rsplit('.').next().unwrap_or("") {
        "mkv" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "ts" => "video/mp2t",
        _ => "application/octet-stream",
    }
}

async fn reply(sock: &mut TcpStream, status: &str, extra: &str) -> std::io::Result<()> {
    sock.write_all(format!("HTTP/1.1 {status}\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
        .await
}

async fn serve(mut sock: TcpStream, sources: Sources) -> std::io::Result<()> {
    let mut head = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        head.extend_from_slice(&tmp[..n]);
        if head.len() > 16 * 1024 {
            return reply(&mut sock, "431 Request Header Fields Too Large", "").await;
        }
    }
    let text = String::from_utf8_lossy(&head).to_string();
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let range = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("range"))
        .map(|(_, v)| v.trim().to_string());
    if method != "GET" && method != "HEAD" {
        return reply(&mut sock, "405 Method Not Allowed", "").await;
    }
    let token = path.strip_prefix("/s/").and_then(|r| r.split('/').next()).unwrap_or("");
    let Some(src) = sources.lock().ok().and_then(|g| g.get(token).cloned()) else {
        return reply(&mut sock, "404 Not Found", "").await;
    };
    let size = src.size;
    let (status, start, end) = match range.as_deref() {
        Some(r) => match parse_range(r, size) {
            Ok((s, e)) => ("206 Partial Content", s, e),
            Err(_) => {
                return reply(&mut sock, "416 Range Not Satisfiable", &format!("Content-Range: bytes */{size}\r\n")).await;
            }
        },
        None => ("200 OK", 0, size.saturating_sub(1)),
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    let mut headers = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        mime_for(&src.name)
    );
    if status.starts_with("206") {
        headers.push_str(&format!("Content-Range: bytes {start}-{end}/{size}\r\n"));
    }
    headers.push_str("\r\n");
    sock.write_all(headers.as_bytes()).await?;
    if method == "HEAD" || len == 0 {
        return Ok(());
    }
    let stream = src.torrent.clone().stream(src.file_id).await.map_err(std::io::Error::other)?;
    let mut stream = Box::pin(stream);
    stream.seek(SeekFrom::Start(start)).await?;
    let mut remaining = len;
    let mut chunk = vec![0u8; 256 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(chunk.len());
        let n = stream.read(&mut chunk[..want]).await?;
        if n == 0 {
            break;
        }
        // Se o player fechar a conexão (seek), o write falha e a tarefa termina.
        sock.write_all(&chunk[..n]).await?;
        remaining -= n as u64;
        src.last_read.store(start + (len - remaining), Ordering::Relaxed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_range_full() {
        assert_eq!(parse_range("bytes=100-199", 1000), Ok((100, 199)));
        assert_eq!(parse_range("bytes=500-2000", 1000), Ok((500, 999)), "fim além do arquivo é cortado");
    }

    #[test]
    fn parse_range_open_ended() {
        assert_eq!(parse_range("bytes=0-", 1000), Ok((0, 999)));
        assert_eq!(parse_range("bytes=990-", 1000), Ok((990, 999)));
    }

    #[test]
    fn parse_range_suffix() {
        assert_eq!(parse_range("bytes=-100", 1000), Ok((900, 999)));
        assert_eq!(parse_range("bytes=-5000", 1000), Ok((0, 999)));
    }

    #[test]
    fn parse_range_past_end_is_416() {
        assert_eq!(parse_range("bytes=1000-", 1000), Err(RangeError::Unsatisfiable));
        assert_eq!(parse_range("bytes=300-200", 1000), Err(RangeError::Unsatisfiable));
        assert_eq!(parse_range("items=0-1", 1000), Err(RangeError::Unsatisfiable));
        assert_eq!(parse_range("bytes=0-", 0), Err(RangeError::Unsatisfiable));
    }
}
