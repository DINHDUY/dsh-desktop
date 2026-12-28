/** Setup interface copy, owned separately from the container product's locales. */
export const copy = {
  title: "DSH Desktop",
  subtitle: "Starting a protected workspace for your sessions.",
  opening: "Opening DSH Desktop…",
  start: "Start sandbox",
  restart: "Restart sandbox",
  stop: "Stop sandbox",
  cancel: "Cancel startup",
  tryAgain: "Try again",
  updates: "Check container updates",
  nativeUpdate: "Update desktop app",
  background: "Keep sandbox running when the window closes",
  /** One display state per lifecycle situation; status icon, color, title and
   * supporting message all derive from it, so headline and indicator agree. */
  states: {
    opening: {
      title: "Opening DSH Desktop…",
      supporting: "Connecting to the desktop service.",
    },
    provisioning: {
      title: "Getting your workspace ready",
      supporting:
        "Checking the secure runtime. This can take a few minutes the first time.",
    },
    importing: {
      title: "Preparing the app",
      supporting: "Verifying the files needed to run safely.",
    },
    starting: {
      title: "Almost ready",
      supporting: "Starting your protected workspace.",
    },
    running: {
      title: "Sandbox is running",
      supporting: "Your sessions are available and protected.",
    },
    stopping: {
      title: "Closing safely…",
      supporting: "Saving state and stopping the sandbox.",
    },
    recovering: {
      title: "Restoring your sessions",
      supporting:
        "Returning to the last working version. Do not close the app.",
    },
    failure: {
      title: "We couldn’t start DSH Desktop",
      supporting: "",
    },
    failureDefault: {
      title: "We couldn’t start DSH Desktop",
      supporting:
        "Your sessions were not deleted. Review details or try again.",
    },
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
  /** Short update summary shown next to the collapsed Updates section. */
  updateSummary: {
    "": "Startup",
    unconfigured: "No action needed",
    current: "Up to date",
    downloading: "Download in progress",
    ready: "Update ready",
    rolled_back: "Update rolled back",
    failed: "Couldn’t check",
  },
  connectionError:
    "Cannot reach the desktop controller. Reopen the application to retry.",
  working: "Working…",
  networkIsolation: "Network isolation",
  backgroundSection: "Background mode",
  policySummaryNote:
    "The sandbox cannot reach private networks. Add explicit exceptions only when you need them.",
  colAction: "Action",
  protectedRanges: "Protected blocked ranges",
  protectedNote: "Protected ranges always stay blocked and cannot be removed.",
  protectedBadge: "Protected",
  additionalBlocks: "Additional blocked ranges",
  addBlock: "Add blocked range",
  blockPlaceholder: "192.168.0.0/16",
  allowedEndpointServices: "Allowed private services",
  colRange: "Range",
  colAddress: "Address",
  colProtocol: "Protocol",
  colPorts: "Ports",
  colLabel: "Label",
  colStatus: "Status",
  endpointIntro:
    "Every listed service is a separate IP address, protocol and exact port. Ports you do not list stay blocked, even on an allowed address.",
  addEndpoint: "Add allowed service",
  endpointAddressPlaceholder: "192.168.1.50",
  endpointPortsPlaceholder: "443, 8443",
  protocolLabel: "Protocol",
  tcp: "TCP",
  udp: "UDP",
  labelPlaceholder: "Label (optional)",
  cgnatEndpointServices: "Shared tailnet / carrier-NAT endpoints",
  cgnatIntro:
    "Carrier-NAT space (100.64.0.0/10, including Tailscale addresses) stays blackholed. Here you may except a few individual services by address, protocol and exact port; the rest of the range stays blocked.",
  cgnatWarning:
    "Treat tailnet peers as trusted LAN devices: an allowed shared service can be contacted by any process or agent command in the sandbox. Use it only for endpoints you control.",
  cgnatEndpointPlaceholder: "100.68.97.86",
  addCgnatEndpoint: "Add shared endpoint",
  pendingMigration: "Pending migration",
  pendingMigrationIntro:
    "These exceptions came from an older all-ports list and stay disabled. Choose a protocol and explicit ports before any of them can be allowed; they were never converted to full access automatically.",
  pendingUnnecessary:
    "Public address: no exception needed, public internet access is already available.",
  pendingPromote: "Convert",
  remove: "Remove",
  savePolicy: "Save network policy",
  resetPolicy: "Reset to secure defaults",
  allowlistWarning:
    "Every process and agent command inside the sandbox can contact an allowed host. Do not allow routers, storage administration, credential services, or other sensitive endpoints.",
  restartRequired: "Settings changed. Restart the sandbox to apply them.",
  tabSandbox: "Sandbox",
  tabSettings: "Settings",
  steps: {
    podman: "Checking the Podman runtime",
    images: "Loading container images",
    policy: "Applying network isolation",
    session: "Preparing the session volume",
    containers: "Starting containers",
    isolation: "Verifying isolation",
    health: "Waiting for the application",
    ready: "Sandbox ready",
  },
  stepStates: {
    pending: "waiting",
    running: "running",
    done: "done",
    failed: "failed",
  },
  /** Plain-language summary of the active step, keyed by step id. */
  activities: {
    podman: "Checking the secure runtime",
    images: "Verifying required app files",
    policy: "Applying security settings",
    session: "Preparing your sessions",
    containers: "Starting the workspace",
    isolation: "Verifying protection",
    health: "Checking that the app is ready",
    ready: "Ready",
  },
  /** Plain-language cause of stable first-run failure codes. Unknown codes
   * fall back to the neutral failure copy above. */
  failures: {
    authorization_required: {
      title: "Finish installing Podman",
      supporting:
        "DSH Desktop needs this secure runtime to start. The installer was opened for you. Your sessions and settings are safe.",
    },
    provider_missing: {
      title: "Set up the compose helper",
      supporting:
        "DSH Desktop could not find its compose helper. Your sessions and settings are safe.",
    },
    connection_busy: {
      title: "Another Podman machine is using the slot",
      supporting:
        "Only one Podman machine can run at a time. Stopping the other one will pause another Podman workload on this computer. Your sessions are safe.",
    },
  },
  /** Plain-language intent of each recovery action. */
  recovery: {
    podmanInstall: "Continue installation",
    helperInstall: "Install compose helper",
    stopMachine: "Stop the other Podman machine",
  },
  sessionSafeUnknown:
    "Your sessions and settings are stored separately and were not touched.",
  startupDetails: "Startup details",
  stepsCompleted: (count: number) =>
    `${count} completed step${count === 1 ? "" : "s"}`,
  stepOfEight: (step: number) => `Step ${step} of 8`,
  startupProgressLabel: "Startup progress",
  updatesSection: "Updates",
  technicalDetails: "Technical details",
  whatHappened: "What happened",
  logs: "Technical details",
  logsPause: "Pause live updates",
  logsResume: "Resume live updates",
  logsClear: "Clear view",
  logsEmpty: "No container output yet.",
  logsCopy: "Copy diagnostics",
  logsCopied: "Diagnostics copied",
  logsNewMessages: "New messages",
  failedStepLabel: "Startup stopped at",
  minimizedHint:
    "When the sandbox is running, closing this window minimizes it to the status bar. Use the tray menu to reopen or quit.",
  dataMount: "Host folder mappings",
  dataMountInvalid:
    "Enter an existing absolute local directory. On macOS, choose one inside your home folder; on Windows, use a drive path such as C:\\Users\\name\\folder.",
  dataMountIntro:
    "Optionally share a local folder at /data and additional named folders under /mnt. Folder changes require a restart if the sandbox is running; otherwise they apply at the next start. On macOS, choose folders inside your home directory; on Windows, use local drive paths. The container keeps its own persistent session volume.",
  dataMountChecking: "Checking host-folder sharing support…",
  dataMountUnavailableIntro:
    "Host-folder sharing is unavailable on macOS and Windows because the app-managed Podman machine has sharing disabled. The sandbox continues to use its persistent session volume.",
  dataMountPlaceholder: "Absolute path to a local folder",
  dataMountChoose: "Choose folder",
  dataMountChooseTitle: "Choose a folder to mount at /data",
  dataMountChooseFailed:
    "The folder chooser could not be opened. Enter the folder path instead.",
  dataMountAdd: "Mount folder",
  dataMountChange: "Change folder",
  dataMountClear: "Remove mount",
  dataMountTable: "Host folder mappings",
  dataMountLocalColumn: "Local folder",
  dataMountContainerColumn: "Container path",
  dataMountStatusColumn: "Status",
  dataMountSaved: "Saved",
  dataMountActive: "Active",
  dataMountPendingState: "Saved — restart required",
  dataMountActiveNotice: "This folder is mounted in the running sandbox.",
  dataMountNone: "No host folder is mounted at /data.",
  dataMountStopped:
    "The sandbox is stopped. Saved mappings apply when it starts.",
  dataMountNotReady:
    "The sandbox is not ready; the current mount cannot be confirmed.",
  dataMountUnknown: "Cannot determine the current sandbox mount.",
  dataMountLoadFailed:
    "Could not load host-folder settings. Close and reopen this section to retry.",
  dataMountRemovedPending:
    "Removal is saved. Restart the sandbox to unmount the active folder.",
  dataMountUnavailableNone:
    "Host-folder sharing is unavailable. The container uses its session volume.",
  dataMountUnavailableSaved: "Saved — unavailable",
  dataMountPending: "Folder changes saved. Restart the sandbox to apply them.",
  dataMountRestart: "Restart now to apply",
  namedMountName: "Mount name",
  namedMountNamePlaceholder: "Name, e.g. projects",
  namedMountPath: "Local folder for named mount",
  namedMountChoose: "Choose additional folder",
  namedMountChooseTitle: "Choose an additional folder",
  namedMountAdd: "Add or update folder",
  namedMountInvalid:
    "Enter an existing absolute local folder and a name of up to 64 letters, numbers, dots, underscores or hyphens, starting with a letter or number.",
  namedMountRemovalPending: "Active — removal pending",
  namedMountUnavailable:
    "Additional folders require an updated desktop app. Restart the app after updating.",
  namedMountRemove: (name: string) => `Remove /mnt/${name}`,
  mountNotMapped: "Not mapped",
  mountUnsaved: "Unsaved edit",
  mountSavedPath: (path: string) => `Saved: ${path}`,
  mountCurrentPath: (path: string) => `Currently: ${path}`,
  mountLocalLabel: (target: string) => `Local folder for ${target}`,
  mountChooseLabel: (target: string) => `Choose folder for ${target}`,
  mountActionLabel: (target: string) => `Mount ${target}`,
  unmountActionLabel: (target: string) => `Unmount ${target}`,
  mountNewName: "New mount name",
  mountNewPath: "Local folder for new mount",
  mountNewAction: "Mount new folder",
  mountNewChoose: "Choose folder for new mount",
  mountNewClear: "Clear new mapping",
  mountNameExists: "That mount name already exists. Edit its row instead.",
  policyInvalid:
    "Enter additional ranges as canonical IPv4 CIDRs and services as a single IPv4 address, TCP or UDP, and explicit ports from 1 to 65535. Loopback, multicast, broadcast and link-local addresses can never be allowed; public addresses need no exception; shared carrier-NAT (100.64.0.0/10) services are only accepted by the dedicated shared-endpoint list, and private services only by the private list.",
} as const;
