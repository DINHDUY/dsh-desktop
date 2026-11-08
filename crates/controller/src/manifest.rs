use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub registry: String,
    pub config_digest: String,
    pub archive: String,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub schema: u32,
    pub sequence: u64,
    pub version: String,
    pub desktop: String,
    pub platform: String,
    pub compose: String,
    pub compose_sha256: String,
    pub services: BTreeMap<String, String>,
    pub images: BTreeMap<String, Image>,
}
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
pub fn hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
pub fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && value.len() <= 80
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
pub fn digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}
pub fn platform() -> Result<&'static str> {
    match std::env::consts::ARCH {
        "aarch64" => Ok("linux/arm64"),
        "x86_64" => Ok("linux/amd64"),
        _ => Err(Error::invalid(
            "This processor architecture is unsupported.",
        )),
    }
}
impl Release {
    pub fn validate(
        &self,
        expected_platform: &str,
        desktop_version: &str,
        development: bool,
    ) -> Result<()> {
        if self.schema != 1
            || self.platform != expected_platform
            || !identifier(&self.version)
            || self.sequence == 0
        {
            return Err(Error::invalid(
                "The release version or architecture is unsupported.",
            ));
        }
        let requirement = semver::VersionReq::parse(&self.desktop)
            .map_err(|_| Error::invalid("Invalid desktop compatibility requirement."))?;
        let current = semver::Version::parse(desktop_version)
            .map_err(|_| Error::invalid("Invalid desktop version."))?;
        if !requirement.matches(&current) {
            return Err(Error::invalid(
                "Install a compatible desktop version before this container update.",
            ));
        }
        if hash(self.compose.as_bytes()) != self.compose_sha256 {
            return Err(Error::invalid("The compose checksum does not match."));
        }
        if self.services.is_empty() || self.images.is_empty() {
            return Err(Error::invalid("The release has no runtime images."));
        }
        let used: BTreeSet<_> = self.services.values().collect();
        let available: BTreeSet<_> = self.images.keys().collect();
        if used != available || self.services.keys().any(|s| !identifier(s)) {
            return Err(Error::invalid(
                "Every service must have exactly one packaged runtime image.",
            ));
        }
        let mut archives = BTreeSet::new();
        for (id, image) in &self.images {
            if !identifier(id)
                || !digest(&image.config_digest)
                || !digest(&format!("sha256:{}", image.sha256))
                || image.bytes == 0
                || image.archive != format!("{id}.tar")
                || !archives.insert(&image.archive)
            {
                return Err(Error::invalid("Invalid archive identity or filename."));
            }
            let Some((repo, registry_digest)) = image.registry.rsplit_once('@') else {
                return Err(Error::invalid(
                    "Runtime images require immutable registry digests.",
                ));
            };
            if !digest(registry_digest)
                || (!development && (!repo.starts_with("ghcr.io/") || repo.split('/').count() < 3))
            {
                return Err(Error::invalid(
                    "Release images must use immutable GHCR references.",
                ));
            }
        }
        Ok(())
    }
    pub fn tag(&self, owner: &str, id: &str) -> String {
        format!("localhost/dsh-desktop-{owner}/{id}:{}", self.version)
    }
}
pub fn verify_archive(path: &Path, image: &Image) -> Result<()> {
    let mut file = std::fs::File::open(path).map_err(Error::io)?;
    if file.metadata().map_err(Error::io)?.len() != image.bytes {
        return Err(Error::invalid(
            "An image archive has the wrong size. Repair the installation or retry the download.",
        ));
    }
    let mut hasher = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf).map_err(Error::io)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    if hex(&hasher.finalize()) != image.sha256 {
        return Err(Error::invalid(
            "An image archive checksum does not match. Repair the installation or retry the download.",
        ));
    }
    Ok(())
}

/// Read OCI metadata without extracting paths or trusting archive names.
pub fn verify_oci(path: &Path, expected: &Image, platform: &str) -> Result<()> {
    let file = std::fs::File::open(path).map_err(Error::io)?;
    let mut archive = tar::Archive::new(file);
    let mut metadata = BTreeMap::new();
    for entry in archive.entries().map_err(Error::io)? {
        let mut entry = entry.map_err(Error::io)?;
        let path = entry
            .path()
            .map_err(Error::io)?
            .to_string_lossy()
            .into_owned();
        if (path == "index.json" || path.starts_with("blobs/sha256/"))
            && entry.size() <= 1024 * 1024
        {
            if metadata.len() > 256 {
                return Err(Error::invalid(
                    "The OCI archive contains too many metadata entries.",
                ));
            }
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(Error::io)?;
            metadata.insert(path, bytes);
        }
    }
    let parse = |path: &str| -> Result<serde_json::Value> {
        serde_json::from_slice(
            metadata
                .get(path)
                .ok_or_else(|| Error::invalid("OCI archive metadata is missing."))?,
        )
        .map_err(|_| Error::invalid("OCI archive metadata is invalid."))
    };
    let index = parse("index.json")?;
    let manifests = index["manifests"]
        .as_array()
        .ok_or_else(|| Error::invalid("OCI index is invalid."))?;
    if manifests.len() != 1 {
        return Err(Error::invalid(
            "Every runtime archive must contain exactly one platform image.",
        ));
    }
    let manifest_digest = manifests[0]["digest"]
        .as_str()
        .ok_or_else(|| Error::invalid("OCI manifest digest is missing."))?;
    if !digest(manifest_digest) {
        return Err(Error::invalid("OCI manifest digest is invalid."));
    }
    let manifest_path = format!("blobs/sha256/{}", &manifest_digest[7..]);
    let manifest = parse(&manifest_path)?;
    if format!("sha256:{}", hash(&metadata[&manifest_path])) != manifest_digest
        || manifest["config"]["digest"] != expected.config_digest
    {
        return Err(Error::invalid(
            "OCI archive image identity does not match its release.",
        ));
    }
    let config_path = format!("blobs/sha256/{}", &expected.config_digest[7..]);
    let config = parse(&config_path)?;
    if format!("sha256:{}", hash(&metadata[&config_path])) != expected.config_digest
        || config["os"] != "linux"
        || config["architecture"].as_str() != platform.strip_prefix("linux/")
    {
        return Err(Error::invalid(
            "OCI archive configuration or architecture is invalid.",
        ));
    }
    Ok(())
}
pub fn archive_receipt(path: &Path, expected: &Image) -> Result<Image> {
    let mut file = std::fs::File::open(path).map_err(Error::io)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer).map_err(Error::io)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let mut receipt = expected.clone();
    receipt.bytes = file.metadata().map_err(Error::io)?.len();
    receipt.sha256 = hex(&hasher.finalize());
    Ok(receipt)
}
pub fn file_checksum(path: &Path) -> Result<(u64, String)> {
    let mut file = std::fs::File::open(path).map_err(Error::io)?;
    let bytes = file.metadata().map_err(Error::io)?.len();
    let mut hasher = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer).map_err(Error::io)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok((bytes, hex(&hasher.finalize())))
}
