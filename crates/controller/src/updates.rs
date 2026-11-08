use crate::{
    error::{Error, Result},
    manifest::Release,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateConfig {
    pub endpoint: Option<String>,
    pub public_key: Option<String>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub payload: String,
    pub signature: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub schema: u32,
    pub sequence: u64,
    pub releases: Vec<Release>,
}

pub fn verify(
    bytes: &[u8],
    key: &str,
    platform: &str,
    desktop: &str,
    highest: u64,
) -> Result<Release> {
    if bytes.len() > 1024 * 1024 {
        return Err(Error::invalid("Update metadata exceeds its size limit."));
    }
    let envelope: Envelope = serde_json::from_slice(bytes)
        .map_err(|_| Error::invalid("Invalid signed update metadata."))?;
    let payload = STANDARD
        .decode(&envelope.payload)
        .map_err(|_| Error::invalid("Invalid signed update payload."))?;
    let signature_bytes = STANDARD
        .decode(&envelope.signature)
        .map_err(|_| Error::invalid("Invalid update signature."))?;
    let key_bytes: [u8; 32] = STANDARD
        .decode(key)
        .map_err(|_| Error::invalid("Invalid embedded update key."))?
        .try_into()
        .map_err(|_| Error::invalid("Invalid embedded update key length."))?;
    let key = VerifyingKey::from_bytes(&key_bytes)
        .map_err(|_| Error::invalid("Invalid embedded update key."))?;
    let signature = Signature::from_slice(&signature_bytes)
        .map_err(|_| Error::invalid("Invalid update signature length."))?;
    key.verify_strict(&payload, &signature).map_err(|_| {
        Error::new(
            "update_signature",
            "The update signature is invalid. The running release is unchanged.",
        )
    })?;
    let channel: Channel = serde_json::from_slice(&payload)
        .map_err(|_| Error::invalid("Invalid release channel payload."))?;
    if channel.schema != 1 || channel.sequence < highest {
        return Err(Error::new(
            "update_downgrade",
            "An older or unsupported update was rejected. The running release is unchanged.",
        ));
    }
    if channel
        .releases
        .iter()
        .any(|r| r.sequence != channel.sequence)
    {
        return Err(Error::invalid(
            "The channel contains inconsistent release ordering.",
        ));
    }
    let platforms: std::collections::BTreeSet<_> = channel
        .releases
        .iter()
        .map(|r| r.platform.as_str())
        .collect();
    if platforms != std::collections::BTreeSet::from(["linux/amd64", "linux/arm64"])
        || channel.releases.len() != 2
    {
        return Err(Error::invalid(
            "The channel must contain exactly one release for each supported image architecture.",
        ));
    }
    let first = &channel.releases[0];
    for release in &channel.releases {
        release.validate(&release.platform, desktop, false)?;
        if release.version != first.version
            || release.desktop != first.desktop
            || release.compose_sha256 != first.compose_sha256
            || release.services.keys().ne(first.services.keys())
        {
            return Err(Error::invalid(
                "The channel mixes incompatible architecture releases.",
            ));
        }
    }
    let mut selected = channel
        .releases
        .into_iter()
        .filter(|r| r.platform == platform);
    let release = selected
        .next()
        .ok_or_else(|| Error::invalid("No update is available for this architecture."))?;
    if selected.next().is_some() {
        return Err(Error::invalid(
            "The channel contains duplicate architectures.",
        ));
    }
    release.validate(platform, desktop, false)?;
    Ok(release)
}

pub enum Check {
    Unchanged,
    Available(Box<Release>, Option<String>),
    Disabled,
}
pub async fn check(
    config: &UpdateConfig,
    etag: Option<&str>,
    platform: &str,
    desktop: &str,
    highest: u64,
) -> Result<Check> {
    let (Some(endpoint), Some(key)) = (&config.endpoint, &config.public_key) else {
        return Ok(Check::Disabled);
    };
    let url =
        reqwest::Url::parse(endpoint).map_err(|_| Error::invalid("Invalid update endpoint."))?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err(Error::invalid("Updates require a trusted HTTPS endpoint."));
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(|_| Error::new("update_network", "Cannot initialize update checking."))?;
    for attempt in 0..3 {
        let mut request = client.get(url.clone());
        if let Some(etag) = etag {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        match request.send().await {
            Ok(response) if response.status() == reqwest::StatusCode::NOT_MODIFIED => {
                return Ok(Check::Unchanged);
            }
            Ok(mut response) if response.status().is_success() => {
                let etag = response
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                if response.content_length().is_some_and(|n| n > 1024 * 1024) {
                    return Err(Error::invalid("Update metadata exceeds its size limit."));
                }
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await.map_err(|_| {
                    Error::new(
                        "update_network",
                        "Update metadata download was interrupted. Retry later.",
                    )
                })? {
                    if bytes.len() + chunk.len() > 1024 * 1024 {
                        return Err(Error::invalid("Update metadata exceeds its size limit."));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                return Ok(Check::Available(
                    Box::new(verify(&bytes, key, platform, desktop, highest)?),
                    etag,
                ));
            }
            Ok(response) if response.status().is_client_error() => break,
            Ok(_) | Err(_) => {
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(250 * (1 << attempt))).await;
                }
            }
        }
    }
    Err(Error::new(
        "update_network",
        "Container updates are unavailable. The current release is still usable; retry later.",
    ))
}
