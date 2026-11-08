/** Validate trusted build-time runtime locations before any configuration is written.
 * @param {object} runtime Parsed delivery metadata.
 * @param {string} platform Node's native OS identifier.
 * @returns {void} Throws when complete verified delivery has not been configured.
 */
export function validateDelivery(runtime, platform) {
  if (
    !runtime ||
    typeof runtime !== "object" ||
    !(runtime.tools || runtime.provider) ||
    (!runtime.podman && !runtime.tools) ||
    (platform !== "linux" && !runtime.machine)
  )
    throw new Error(
      "Runtime delivery requires complete native tools and a machine image on macOS/Windows",
    );
  for (const [name, artifact] of Object.entries(runtime)) {
    let url;
    try {
      url = new URL(artifact.url);
    } catch {
      throw new Error("Runtime distribution URL is invalid");
    }
    if (
      !["tools", "podman", "provider", "machine"].includes(name) ||
      Object.keys(artifact).some(
        (k) => !["url", "sha256", "filename"].includes(k),
      ) ||
      url.protocol !== "https:" ||
      url.username ||
      url.password ||
      !/^[0-9a-f]{64}$/u.test(artifact.sha256) ||
      !/^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,119}$/u.test(artifact.filename)
    )
      throw new Error(
        "Runtime delivery requires trusted HTTPS locations, checksums and safe filenames",
      );
  }
}
