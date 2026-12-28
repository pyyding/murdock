use anyhow::{Context as _, Result, bail};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub version: Version,
    pub commit: String,
    pub date: String,
    #[serde(default)]
    pub news: Vec<super::News>,
    pub files: BTreeMap<String, File>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl Manifest {
    pub fn verified(bytes: &[u8], signature: &str, key: &str) -> Result<Manifest> {
        let key = minisign_verify::PublicKey::from_base64(key.trim())
            .map_err(|e| anyhow::anyhow!("the built-in update key does not read: {e}"))?;
        let signature = minisign_verify::Signature::decode(signature)
            .map_err(|e| anyhow::anyhow!("the update's signature does not read: {e}"))?;
        key.verify(bytes, &signature, false)
            .map_err(|_| anyhow::anyhow!("the update is not signed by Murdock's key, so it was not used"))?;
        Self::read(bytes)
    }

    fn read(bytes: &[u8]) -> Result<Manifest> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let Format { format } = serde_json::from_slice(bytes).context("the update's manifest")?;
        if format != FORMAT {
            bail!("this version cannot read the newest release; download it from the website");
        }
        let manifest: Manifest = serde_json::from_slice(bytes).context("the update's manifest")?;
        for (name, file) in &manifest.files {
            if file.sha256.len() != 64 || !file.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("the update's manifest has no sha256 for {name}");
            }
            if file.size == 0 || file.size > super::MAX_ARCHIVE {
                bail!("the update's manifest gives {name} a size of {} bytes", file.size);
            }
            if !super::allowed_url(&file.url) {
                bail!("the update's manifest points {name} at {}, which is not https", file.url);
            }
        }
        Ok(manifest)
    }
}
