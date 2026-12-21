//! Blocking HTTP with resumable downloads (Range requests) and retries.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::process::{CancelToken, Cancelled, is_cancelled_error};

const ATTEMPTS: u32 = 6;
const BUF: usize = 1 << 20;

/// Non-success HTTP status. 4xx (except 408/429) is not retried.
#[derive(Debug, thiserror::Error)]
#[error("HTTP {status} for {url}")]
pub struct HttpStatusError {
    pub status: u16,
    pub url: String,
}

impl HttpStatusError {
    fn is_permanent(&self) -> bool {
        (400..500).contains(&self.status) && self.status != 408 && self.status != 429
    }
}

fn is_permanent(e: &anyhow::Error) -> bool {
    is_cancelled_error(e)
        || e.downcast_ref::<HttpStatusError>()
            .is_some_and(HttpStatusError::is_permanent)
}

pub fn is_not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HttpStatusError>()
        .is_some_and(|h| h.status == 404)
}

#[derive(Debug, Clone, Default)]
pub struct RemoteInfo {
    pub size: Option<u64>,
    pub last_modified: Option<String>,
}

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
    retry_delay: Duration,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

/// `<base>/<file>`.
pub fn join_url(base: &str, file: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), file)
}

/// Path with `suffix` appended to the file name.
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

impl Http {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(format!("blastapp/{}", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build();
        Self {
            agent: config.into(),
            retry_delay: Duration::from_secs(2),
        }
    }

    #[cfg(test)]
    pub fn with_retry_delay(mut self, d: Duration) -> Self {
        self.retry_delay = d;
        self
    }

    /// Runs `f` until it succeeds, fails permanently, or attempts run out.
    fn retry<T>(&self, cancel: &CancelToken, mut f: impl FnMut() -> Result<T>) -> Result<T> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            match f() {
                Ok(v) => return Ok(v),
                Err(e) if is_permanent(&e) || attempt >= ATTEMPTS => return Err(e),
                Err(_) => {
                    let wait = self.retry_delay * 2u32.pow(attempt - 1).min(30);
                    sleep_cancellable(wait, cancel)?;
                }
            }
        }
    }

    fn get_text_once(&self, url: &str) -> Result<String> {
        let resp = self
            .agent
            .get(url)
            .call()
            .with_context(|| format!("requesting {url}"))?;
        check_status(resp.status().as_u16(), url)?;
        resp.into_body()
            .read_to_string()
            .with_context(|| format!("reading {url}"))
    }

    /// Fetches a small text resource (metadata, checksum file).
    pub fn get_text(&self, url: &str, cancel: &CancelToken) -> Result<String> {
        self.retry(cancel, || self.get_text_once(url))
    }

    pub fn head(&self, url: &str, cancel: &CancelToken) -> Result<RemoteInfo> {
        self.retry(cancel, || {
            let resp = self
                .agent
                .head(url)
                .call()
                .with_context(|| format!("requesting {url}"))?;
            check_status(resp.status().as_u16(), url)?;
            let h = resp.headers();
            Ok(RemoteInfo {
                size: header(h, "content-length").and_then(|v| v.parse().ok()),
                last_modified: header(h, "last-modified"),
            })
        })
    }

    /// Downloads `url` to `dest`, resuming from `dest.part` when present. Does nothing if `dest`
    /// already exists. `on_bytes` receives byte deltas: the size of an existing partial file
    /// first, then received data (negative when a partial file is discarded).
    pub fn download(
        &self,
        url: &str,
        dest: &Path,
        on_bytes: &(dyn Fn(i64) + Sync),
        cancel: &CancelToken,
    ) -> Result<()> {
        if let Ok(m) = fs::metadata(dest) {
            on_bytes(m.len() as i64);
            return Ok(());
        }
        let part = with_suffix(dest, ".part");
        let existing = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        on_bytes(existing as i64);
        self.retry(cancel, || self.download_once(url, &part, on_bytes, cancel))?;
        fs::rename(&part, dest)
            .with_context(|| format!("moving {} to {}", part.display(), dest.display()))
    }

    fn download_once(
        &self,
        url: &str,
        part: &Path,
        on_bytes: &(dyn Fn(i64) + Sync),
        cancel: &CancelToken,
    ) -> Result<()> {
        cancel.check()?;
        let mut offset = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        let mut req = self.agent.get(url);
        if offset > 0 {
            req = req.header("Range", format!("bytes={offset}-"));
        }
        let resp = req.call().with_context(|| format!("requesting {url}"))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let length: Option<u64> = header(&headers, "content-length").and_then(|v| v.parse().ok());
        let file = match status {
            206 => {
                let start = header(&headers, "content-range").and_then(|v| content_range_start(&v));
                if start != Some(offset) {
                    discard(part, &mut offset, on_bytes)?;
                    bail!("unexpected Content-Range from {url}");
                }
                OpenOptions::new().append(true).open(part)?
            }
            200 => {
                if offset > 0 {
                    // Server ignored the Range request: start over.
                    on_bytes(-(offset as i64));
                    offset = 0;
                }
                File::create(part).with_context(|| format!("creating {}", part.display()))?
            }
            416 if offset > 0 => {
                drop(resp);
                let remote = self.head(url, cancel)?;
                if remote.size == Some(offset) {
                    return Ok(());
                }
                discard(part, &mut offset, on_bytes)?;
                bail!("partial download of {url} does not match the server copy; restarting");
            }
            s => {
                return Err(HttpStatusError {
                    status: s,
                    url: url.into(),
                }
                .into());
            }
        };
        let expected = length.map(|l| l + offset);
        let mut reader = resp.into_body().into_reader();
        let mut writer = BufWriter::with_capacity(BUF, file);
        let mut buf = vec![0u8; BUF / 4];
        let mut total = offset;
        loop {
            if cancel.is_cancelled() {
                writer.flush()?;
                bail!(Cancelled);
            }
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    writer.flush()?;
                    return Err(e).with_context(|| format!("downloading {url}"));
                }
            };
            writer
                .write_all(&buf[..n])
                .with_context(|| format!("writing {}", part.display()))?;
            total += n as u64;
            on_bytes(n as i64);
        }
        writer.flush()?;
        if let Some(exp) = expected
            && total != exp
        {
            bail!("connection closed early while downloading {url} ({total} of {exp} bytes)");
        }
        Ok(())
    }
}

fn discard(part: &Path, offset: &mut u64, on_bytes: &(dyn Fn(i64) + Sync)) -> Result<()> {
    if *offset > 0 {
        on_bytes(-(*offset as i64));
    }
    *offset = 0;
    match fs::remove_file(part) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn check_status(status: u16, url: &str) -> Result<()> {
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(HttpStatusError {
            status,
            url: url.into(),
        }
        .into())
    }
}

fn header(h: &ureq::http::HeaderMap, name: &str) -> Option<String> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
}

/// Start offset of `bytes <start>-<end>/<total>`.
fn content_range_start(v: &str) -> Option<u64> {
    v.strip_prefix("bytes ")?
        .split('-')
        .next()?
        .trim()
        .parse()
        .ok()
}

pub fn sleep_cancellable(d: Duration, cancel: &CancelToken) -> Result<()> {
    let step = Duration::from_millis(100);
    let mut left = d;
    while !left.is_zero() {
        cancel.check()?;
        let s = left.min(step);
        std::thread::sleep(s);
        left -= s;
    }
    cancel.check()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    /// Minimal HTTP/1.1 file server with Range support. `cut_after` limits the bytes sent per
    /// response for files whose name is in the map, to simulate dropped connections.
    pub struct TestServer {
        pub base: String,
        files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        pub cut_after: Arc<Mutex<HashMap<String, usize>>>,
        pub requests: Arc<AtomicUsize>,
    }

    impl TestServer {
        pub fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Default::default();
            let cut_after: Arc<Mutex<HashMap<String, usize>>> = Default::default();
            let requests = Arc::new(AtomicUsize::new(0));
            let (f, c, r) = (files.clone(), cut_after.clone(), requests.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (f, c, r) = (f.clone(), c.clone(), r.clone());
                    std::thread::spawn(move || serve(stream, &f, &c, &r));
                }
            });
            Self {
                base,
                files,
                cut_after,
                requests,
            }
        }

        pub fn put(&self, path: &str, data: impl Into<Vec<u8>>) {
            self.files.lock().unwrap().insert(path.into(), data.into());
        }

        pub fn url(&self, path: &str) -> String {
            format!("{}/{}", self.base, path)
        }
    }

    fn serve(
        mut stream: TcpStream,
        files: &Mutex<HashMap<String, Vec<u8>>>,
        cut: &Mutex<HashMap<String, usize>>,
        requests: &AtomicUsize,
    ) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts
                .next()
                .unwrap_or("/")
                .trim_start_matches('/')
                .to_string();
            let mut range = None;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 {
                    return;
                }
                let h = h.trim();
                if h.is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':')
                    && k.eq_ignore_ascii_case("range")
                {
                    range = v
                        .trim()
                        .strip_prefix("bytes=")
                        .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
                }
            }
            requests.fetch_add(1, Ordering::SeqCst);
            let data = files.lock().unwrap().get(&path).cloned();
            let Some(data) = data else {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                continue;
            };
            let head_only = method == "HEAD";
            let (status, body, extra) = match range {
                Some(start) if start >= data.len() => {
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\n\r\n",
                            data.len()
                        )
                        .as_bytes(),
                    );
                    continue;
                }
                Some(start) => (
                    "206 Partial Content",
                    &data[start..],
                    format!(
                        "Content-Range: bytes {start}-{}/{}\r\n",
                        data.len() - 1,
                        data.len()
                    ),
                ),
                None => ("200 OK", &data[..], String::new()),
            };
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nLast-Modified: Mon, 14 Dec 2026 00:00:00 GMT\r\n{extra}\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            if head_only {
                continue;
            }
            let limit = cut.lock().unwrap().get(&path).copied();
            match limit {
                Some(n) if n < body.len() => {
                    let _ = stream.write_all(&body[..n]);
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    return;
                }
                _ => {
                    let _ = stream.write_all(body);
                }
            }
        }
    }

    fn http() -> Http {
        Http::new().with_retry_delay(Duration::from_millis(10))
    }

    #[test]
    fn text_and_head() {
        let s = TestServer::start();
        s.put("a.md5", "abc");
        let c = CancelToken::new();
        assert_eq!(http().get_text(&s.url("a.md5"), &c).unwrap(), "abc");
        let info = http().head(&s.url("a.md5"), &c).unwrap();
        assert_eq!(info.size, Some(3));
        assert!(info.last_modified.is_some());
        let before = s.requests.load(Ordering::SeqCst);
        let e = http().get_text(&s.url("missing"), &c).unwrap_err();
        assert!(is_not_found(&e));
        // 404 is not retried.
        assert_eq!(s.requests.load(Ordering::SeqCst), before + 1);
    }

    #[test]
    fn resumes_after_dropped_connection() {
        let s = TestServer::start();
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        s.put("big.bin", data.clone());
        s.cut_after
            .lock()
            .unwrap()
            .insert("big.bin".into(), 100_000);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("big.bin");
        let seen = AtomicI64::new(0);
        let on = |d: i64| {
            seen.fetch_add(d, Ordering::SeqCst);
        };
        http()
            .download(&s.url("big.bin"), &dest, &on, &CancelToken::new())
            .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(seen.load(Ordering::SeqCst), data.len() as i64);
        assert!(!with_suffix(&dest, ".part").exists());
    }

    #[test]
    fn resumes_existing_partial_file() {
        let s = TestServer::start();
        let data: Vec<u8> = (0..50_000u32).map(|i| (i % 13) as u8).collect();
        s.put("f.bin", data.clone());
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let part = with_suffix(&dest, ".part");
        fs::write(&part, &data[..20_000]).unwrap();
        let seen = AtomicI64::new(0);
        let on = |d: i64| {
            seen.fetch_add(d, Ordering::SeqCst);
        };
        http()
            .download(&s.url("f.bin"), &dest, &on, &CancelToken::new())
            .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(seen.load(Ordering::SeqCst), data.len() as i64);

        // Complete partial file: server answers 416, size matches.
        fs::rename(&dest, &part).unwrap();
        http()
            .download(&s.url("f.bin"), &dest, &|_| {}, &CancelToken::new())
            .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);

        // Partial file larger than the remote one is discarded and downloaded again.
        fs::remove_file(&dest).unwrap();
        fs::write(&part, vec![0u8; 60_000]).unwrap();
        http()
            .download(&s.url("f.bin"), &dest, &|_| {}, &CancelToken::new())
            .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn cancel_keeps_partial() {
        let s = TestServer::start();
        s.put("f.bin", vec![7u8; 10_000]);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("f.bin");
        let c = CancelToken::new();
        c.cancel();
        let e = http()
            .download(&s.url("f.bin"), &dest, &|_| {}, &c)
            .unwrap_err();
        assert!(is_cancelled_error(&e));
        assert!(!dest.exists());
    }

    #[test]
    fn content_range() {
        assert_eq!(content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(content_range_start("bytes */200"), None);
    }
}
