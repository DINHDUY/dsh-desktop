/** Setup interface copy, owned separately from the container product's locales. */
export const copy = {
  eyebrow: "Sandbox desktop",
  title: "DSH Desktop",
  subtitle: "Your sessions stay in a private sandbox volume.",
  start: "Start sandbox",
  restart: "Restart sandbox",
  stop: "Stop sandbox",
  cancel: "Cancel startup",
  updates: "Check container updates",
  nativeUpdate: "Update desktop app",
  background: "Keep sandbox running when the window closes",
  phases: {
    idle: "Ready to start",
    provisioning: "Preparing the runtime",
    importing: "Verifying packaged images",
    starting: "Starting your sandbox",
    ready: "Sandbox is running",
    stopping: "Stopping the sandbox",
    recovering: "Restoring the previous release and sessions",
    failed: "The sandbox needs attention",
  },
  updateStates: {
    "": "Container updates run after startup.",
    unconfigured: "Container updates have not been configured for this build.",
    current: "The container release is current.",
    downloading: "Preparing a container update in the background.",
    ready:
      "A container update is ready. Restart when your session is finished.",
    rolled_back:
      "The update failed. Your previous release and sessions were restored.",
    failed:
      "Container updates are unavailable. Your running session is unchanged.",
  },
  connectionError:
    "Cannot reach the desktop controller. Reopen the application to retry.",
  working: "Working…",
  networkIsolation: "Network isolation",
  networkIsolationIntro:
    "The sandbox cannot reach private networks. Add explicit exceptions only when you need them.",
  protectedRanges: "Protected blocked ranges",
  protectedNote: "Protected ranges always stay blocked and cannot be removed.",
  protectedBadge: "Protected",
  additionalBlocks: "Additional blocked ranges",
  addBlock: "Add blocked range",
  blockPlaceholder: "192.168.0.0/16",
  allowedHosts: "Allowed private hosts",
  addHost: "Add allowed host",
  hostPlaceholder: "192.168.1.50",
  labelPlaceholder: "Label (optional)",
  remove: "Remove",
  savePolicy: "Save network policy",
  resetPolicy: "Reset to secure defaults",
  allowlistWarning:
    "Every process and agent command inside the sandbox can contact an allowed host. Do not allow routers, storage administration, credential services, or other sensitive endpoints.",
  restartRequired:
    "The network policy changed. Restart the sandbox to apply it.",
  policyInvalid:
    "Enter additional ranges as canonical IPv4 CIDRs and allowed hosts as single IPv4 addresses.",
} as const;
