use crate::{
    error::{Error, Result},
    manifest::{Image, Release, archive_receipt, verify_archive, verify_oci},
    process::Runner,
    storage::Store,
};
use std::path::Path;

fn cached(path: &Path, image: &Image, platform: &str) -> Result<()> {
    let receipt_path = path.with_extension("receipt.json");
    let receipt: Image = if receipt_path.exists() {
        serde_json::from_slice(&std::fs::read(receipt_path).map_err(Error::io)?)
            .map_err(|_| Error::invalid("The recovery archive receipt is damaged."))?
    } else {
        image.clone()
    };
    if receipt.config_digest != image.config_digest || receipt.archive != image.archive {
        return Err(Error::invalid(
            "The recovery archive receipt has the wrong image identity.",
        ));
    }
    verify_archive(path, &receipt)?;
    verify_oci(path, image, platform)
}

pub async fn identity(runner: &Runner, image: &Image, platform: &str) -> Result<bool> {
    let exists = runner
        .podman(&["image", "exists", &image.config_digest], 30)
        .await;
    if exists.is_err() {
        // Verify connectivity before interpreting a failed existence query as absence.
        runner.json(&["info", "--format", "json"]).await?;
        return Ok(false);
    }
    let inspect = runner
        .json(&["image", "inspect", &image.config_digest])
        .await?;
    let first = inspect
        .get(0)
        .ok_or_else(|| Error::invalid("The image inspection response is empty."))?;
    let id = first["Id"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("sha256:");
    if format!("sha256:{id}") != image.config_digest
        || first["Os"].as_str() != Some("linux")
        || first["Architecture"].as_str() != platform.strip_prefix("linux/")
    {
        return Err(Error::invalid(
            "A runtime image has the wrong identity or architecture.",
        ));
    }
    Ok(true)
}
pub async fn ensure(
    runner: &Runner,
    store: &Store,
    resources: &Path,
    release: &Release,
    owner: &str,
) -> Result<()> {
    for (id, image) in &release.images {
        if !identity(runner, image, &release.platform).await? {
            let cached = store.archive(release, id);
            let bundled = resources.join(&release.version).join(&image.archive);
            let archive =
                if cached.exists() && self::cached(&cached, image, &release.platform).is_ok() {
                    cached
                } else {
                    bundled
                };
            if !archive.is_file() {
                if !image.registry.starts_with("ghcr.io/") {
                    return Err(Error::new(
                        "archive_missing",
                        "The image store and packaged recovery archive are unavailable. Repair the installation before restarting.",
                    ));
                }
                stage(runner, store, release, &store.settings()?).await?;
                if !identity(runner, image, &release.platform).await? {
                    return Err(Error::invalid(
                        "The registry recovery did not restore the declared image.",
                    ));
                }
            } else {
                let check_path = archive.clone();
                let check_image = if archive == store.archive(release, id)
                    && archive.with_extension("receipt.json").exists()
                {
                    serde_json::from_slice(
                        &std::fs::read(archive.with_extension("receipt.json"))
                            .map_err(Error::io)?,
                    )
                    .map_err(|_| Error::invalid("The recovery receipt is damaged."))?
                } else {
                    image.clone()
                };
                tokio::task::spawn_blocking(move || verify_archive(&check_path, &check_image))
                    .await
                    .map_err(|_| {
                        Error::new("archive", "Archive verification was interrupted.")
                    })??;
                verify_oci(&archive, image, &release.platform)?;
                runner
                    .podman(&["load", "--input", &archive.to_string_lossy()], 600)
                    .await?;
                if !identity(runner, image, &release.platform).await? {
                    return Err(Error::invalid(
                        "The imported archive does not contain its declared runtime image.",
                    ));
                }
            }
        }
        let tag = release.tag(owner, id);
        runner
            .podman(&["tag", &image.config_digest, &tag], 30)
            .await?;
        let inspect = runner.json(&["image", "inspect", &tag]).await?;
        if inspect[0]["Id"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches("sha256:")
            != image.config_digest.trim_start_matches("sha256:")
        {
            return Err(Error::invalid(
                "The app-owned release tag has an unexpected image identity.",
            ));
        }
    }
    Ok(())
}
/// Staging touches only new image/cache content; callers serialize against cache cleanup.
pub async fn stage(
    runner: &Runner,
    store: &Store,
    release: &Release,
    settings: &crate::storage::Settings,
) -> Result<()> {
    let (required, retained) = budget(release, settings);
    if retained > settings.cache_budget {
        return Err(Error::new(
            "disk_space",
            "The cache budget cannot retain this update and both recovery releases.",
        ));
    }
    store.space(required, settings.cache_budget)?;
    for (id, image) in &release.images {
        let target = store.archive(release, id);
        if target.exists()
            && cached(&target, image, &release.platform).is_ok()
            && identity(runner, image, &release.platform).await?
        {
            continue;
        }
        if !identity(runner, image, &release.platform).await? {
            runner
                .podman(
                    &["pull", "--platform", &release.platform, &image.registry],
                    1800,
                )
                .await?;
        }
        if !identity(runner, image, &release.platform).await? {
            return Err(Error::invalid(
                "A downloaded image did not match the signed release identity.",
            ));
        }
        let parent = target.parent().expect("archive parent");
        std::fs::create_dir_all(parent).map_err(Error::io)?;
        let temp = tempfile::NamedTempFile::new_in(parent).map_err(Error::io)?;
        runner
            .podman(
                &[
                    "save",
                    "--format",
                    "oci-archive",
                    "--output",
                    &temp.path().to_string_lossy(),
                    &image.config_digest,
                ],
                600,
            )
            .await?;
        verify_oci(temp.path(), image, &release.platform)?;
        let receipt = archive_receipt(temp.path(), image)?;
        temp.as_file().sync_all().map_err(Error::io)?;
        temp.persist(&target).map_err(|e| Error::io(e.error))?;
        crate::storage::atomic(
            &target.with_extension("receipt.json"),
            &serde_json::to_vec(&receipt)
                .map_err(|_| Error::invalid("Cannot encode the recovery image receipt."))?,
        )?;
    }
    Ok(())
}
/// Count shared image identities once across retained coherent releases.
pub fn budget(release: &Release, settings: &crate::storage::Settings) -> (u64, u64) {
    let mut all = std::collections::BTreeMap::new();
    for r in [&settings.active, &settings.previous, &settings.ready]
        .into_iter()
        .flatten()
        .chain(std::iter::once(release))
    {
        for image in r.images.values() {
            let entry = all
                .entry((&r.platform, &image.config_digest))
                .or_insert(0u64);
            *entry = (*entry).max(image.bytes);
        }
    }
    (
        release
            .images
            .values()
            .fold(0u64, |total, image| total.saturating_add(image.bytes)),
        all.values()
            .fold(0u64, |total, bytes| total.saturating_add(*bytes)),
    )
}
