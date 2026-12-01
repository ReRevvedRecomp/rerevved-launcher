use crate::error::{Error, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;

pub enum Reply {
    NotModified,
    Body { bytes: Vec<u8>, etag: Option<String> },
}

/// The only network surface of the updater, so tests can serve a fake release.
pub trait Http: Send + Sync {
    fn get(&self, url: &str, etag: Option<&str>) -> Result<Reply>;

    fn download(
        &self,
        url: &str,
        dest: &Path,
        max_bytes: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()>;
}

pub struct Ureq {
    agent: ureq::Agent,
}

impl Ureq {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(30 * 60)))
            .user_agent("rerevved-launcher")
            .build();
        Ureq {
            agent: config.into(),
        }
    }

    fn request(&self, url: &str, etag: Option<&str>) -> Result<ureq::http::Response<ureq::Body>> {
        let mut request = self.agent.get(url);
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        request
            .call()
            .map_err(|e| Error::new(format!("Cannot reach GitHub: {e}")))
    }
}

fn status_error(status: u16) -> Error {
    Error::new(match status {
        403 | 429 => "GitHub refused the request (rate limit). Try again later.".to_string(),
        404 => "GitHub has no such release file.".to_string(),
        n => format!("GitHub answered with HTTP {n}."),
    })
}

impl Http for Ureq {
    fn get(&self, url: &str, etag: Option<&str>) -> Result<Reply> {
        let mut response = self.request(url, etag)?;
        let status = response.status().as_u16();
        if status == 304 {
            return Ok(Reply::NotModified);
        }
        if status != 200 {
            return Err(status_error(status));
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_TEXT_BYTES)
            .read_to_vec()
            .map_err(|e| Error::new(format!("Cannot read the GitHub reply: {e}")))?;
        Ok(Reply::Body { bytes, etag })
    }

    fn download(
        &self,
        url: &str,
        dest: &Path,
        max_bytes: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()> {
        let mut response = self.request(url, None)?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(status_error(status));
        }
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .map_err(|e| Error::io(format!("Cannot create {}", dest.display()), e))?;
        let mut reader = response.body_mut().with_config().limit(max_bytes).reader();
        let mut buffer = vec![0u8; 256 * 1024];
        let mut total = 0u64;
        loop {
            let n = reader
                .read(&mut buffer)
                .map_err(|e| Error::new(format!("The download was interrupted: {e}")))?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n])
                .map_err(|e| Error::io("Cannot write the download", e))?;
            total += n as u64;
            progress(total);
        }
        out.sync_all()
            .map_err(|e| Error::io("Cannot write the download", e))
    }
}
