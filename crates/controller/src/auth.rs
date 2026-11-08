use crate::error::{Error, Result};
use std::time::Duration;

/// Only token syntax from the current startup marker is accepted; addresses in logs are ignored.
pub fn token(logs: &str) -> Result<String> {
    for line in logs.lines().rev() {
        let Some(rest) = line.split_once("dsh web: ").map(|(_, rest)| rest) else {
            continue;
        };
        let Some(token) = rest.split_once("/?token=").map(|(_, token)| token.trim()) else {
            continue;
        };
        if (20..=256).contains(&token.len())
            && token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Ok(token.to_owned());
        }
        return Err(Error::new(
            "authentication",
            "The current container did not provide a valid startup token. Restart the sandbox.",
        ));
    }
    Err(Error::new(
        "authentication",
        "Waiting for the container to provide its startup token.",
    ))
}
pub fn url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/?token={token}")
}
pub fn same_origin(candidate: &reqwest::Url, port: u16) -> bool {
    candidate.scheme() == "http"
        && candidate.host_str() == Some("127.0.0.1")
        && candidate.port_or_known_default() == Some(port)
        && candidate.username().is_empty()
        && candidate.password().is_none()
}
/// Requires the real token exchange and authenticated HTML; a 401 healthcheck never passes.
pub async fn ready(port: u16, token: &str) -> Result<bool> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .cookie_store(true)
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Error::new("http", "Cannot initialize the readiness check."))?;
    let response = match client.get(url(port, token)).send().await {
        Ok(r) => r,
        Err(_) => return Ok(false),
    };
    if !response.status().is_redirection() {
        return Ok(false);
    }
    let Some(location) = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
    else {
        return Ok(false);
    };
    let next = response
        .url()
        .join(location)
        .map_err(|_| Error::new("authentication", "The authentication redirect is invalid."))?;
    if !same_origin(&next, port) {
        return Err(Error::new(
            "authentication",
            "The container redirected outside the selected loopback origin.",
        ));
    }
    let response = client.get(next).send().await.map_err(|_| {
        Error::new(
            "authentication",
            "Authenticated readiness failed. Restart the sandbox.",
        )
    })?;
    Ok(response.status().is_success()
        && response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|h| h.to_str().ok())
            .is_some_and(|h| h.starts_with("text/html")))
}
