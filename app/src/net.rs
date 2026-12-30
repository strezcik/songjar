//! Plain HTTP helpers. Nothing here sends anything about the user.
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::{fs, io::{Read, Write}, path::Path, sync::OnceLock, time::Duration};

pub fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .user_agent(concat!("Songjar/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .new_agent()
    })
}

/// Whether this computer can reach the internet at all.
pub fn online() -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    ["www.youtube.com:443", "github.com:443"].iter()
        .any(|a| a.to_socket_addrs().is_ok_and(|mut v| v.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok())))
}

pub fn get_json(url: &str) -> Result<serde_json::Value> {
    Ok(agent().get(url).call()?.body_mut().read_json()?)
}

/// Downloads to `dest`. The file only appears under its final name once it is complete
/// and, when `sha256` is given, once the checksum matches.
pub fn download(url: &str, dest: &Path, sha256: Option<&str>, mut progress: impl FnMut(u64, u64)) -> Result<()> {
    let mut res = agent().get(url).call().with_context(|| format!("couldn't download {url}"))?;
    let total = res.body().content_length().unwrap_or(0);
    let part = dest.with_extension("part");
    let mut out = fs::File::create(&part)?;
    let (mut hash, mut done, mut buf) = (Sha256::new(), 0u64, vec![0u8; 64 * 1024]);
    let mut body = res.body_mut().as_reader();
    loop {
        let n = body.read(&mut buf)?;
        if n == 0 { break }
        out.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    out.flush()?;
    drop(out);
    if total > 0 && done != total {
        let _ = fs::remove_file(&part);
        bail!("the download stopped early");
    }
    if let Some(want) = sha256 {
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if !got.eq_ignore_ascii_case(want) {
            let _ = fs::remove_file(&part);
            bail!("the checksum of {url} doesn't match, so it was thrown away");
        }
    }
    fs::rename(&part, dest)?;
    Ok(())
}
