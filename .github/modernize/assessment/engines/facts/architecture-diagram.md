# Architecture Diagram

DSH Desktop runs the existing Harness application in a Podman sandbox, not directly on the desktop. The diagrams describe the implementation in this checkout; they are not a claim that every target platform has been validated.

## Application Architecture

<!-- mermaid-checked: no \n, no em-dash/en-dash, no {} in labels, subgraphs are id["label"], arrows are -->|"label"|, all subgraphs closed by end, ids unique -->
```mermaid
flowchart TD
    User1["User"]
    subgraph Desktop1["Desktop host - Tauri application"]
        Setup1["Setup and settings WebView"]
        Controller1["Rust lifecycle controller"]
        Product1["Harness product WebView"]
        Resources1["Packaged compose and image archives"]
        AppData1[("Settings and recovery backups")]
        Cache1[("Image archive cache")]
    end
    subgraph Runtime1["Rootless Podman - Linux containers"]
        Provider1["Explicit podman-compose provider"]
        subgraph Namespace1["Shared network namespace"]
            Port1["Guard-owned loopback publication"]
            Guard1["Guard container"]
            Firewall1["Namespace firewall"]
            Harness1["Harness container and web server"]
        end
        Routes1["Podman network and blackhole routes"]
        Volume1[("Persistent session volume")]
        Mount1[("Optional host folders")]
    end
    Public1["Public network services"]
    Private1["Private services with explicit exceptions"]
    Feed1["Signed update feed and image registry"]

    User1 -->|"controls"| Setup1
    User1 -->|"uses"| Product1
    Setup1 -->|"native commands"| Controller1
    Controller1 -->|"uses verified resources"| Resources1
    Controller1 -->|"stores settings and backups"| AppData1
    Controller1 -->|"stores recovery archives"| Cache1
    Controller1 -->|"starts and stops owned containers"| Provider1
    Feed1 -.->|"optional staged updates"| Controller1
    Provider1 -->|"creates"| Guard1
    Provider1 -->|"creates after guard is healthy"| Harness1
    Guard1 -->|"installs and verifies"| Firewall1
    Guard1 -->|"owns published port"| Port1
    Product1 -->|"authenticated loopback HTTP"| Port1
    Port1 -->|"forwards to web server"| Harness1
    Harness1 -->|"network traffic subject to"| Firewall1
    Firewall1 -->|"filtered egress"| Routes1
    Routes1 -->|"permitted public IPv4"| Public1
    Routes1 -->|"only allowed endpoints"| Private1
    Harness1 -->|"sessions"| Volume1
    Harness1 -.->|"optional read-write mapping"| Mount1
```

On macOS and Windows the Linux containers run in a dedicated app-owned Podman machine; Linux uses rootless local Podman. The product WebView and setup WebView have different permissions: only the bundled setup window can invoke native lifecycle commands. The product window is restricted to the selected loopback origin and has no Podman socket or native commands.

### Technology Stack Summary

| Layer             | Technology                         | Version                            | Purpose                                                    |
| ----------------- | ---------------------------------- | ---------------------------------- | ---------------------------------------------------------- |
| Desktop UI        | Tauri and TypeScript               | Tauri API 2.13.0; TypeScript 7.0.2 | Setup controls and separate product WebView                |
| Controller        | Rust and Tauri                     | Rust 1.99.1; Tauri 2               | Provisioning, lifecycle, policy, verification and recovery |
| Container runtime | Rootless Podman and podman-compose | Podman 6.1.x; podman-compose 1.6.0 | Run the isolated two-container stack                       |
| Network guard     | Python and nftables in Alpine      | Alpine 3.20 base                   | Install and verify namespace firewall rules                |
| Product           | DeepSeek Harness                   | Packaged container release         | Run the agent, tools and existing authenticated web UI     |
| Persistent data   | Podman named volume                | Per installation                   | Preserve sessions independently of containers and caches   |

### Data Storage & External Services

The harness stores sessions in an app-owned named volume. Settings and recovery backups live in the OS application-data directory; image recovery archives live in a separate cache. User-selected host folders can be mounted read-write at `/data` and named paths under `/mnt`, so their contents are intentionally accessible to the harness and its agent commands. Public model or tool services require network access. If configured, signed update metadata and GHCR supply staged container updates; local images and packaged archives are used for startup before an update check.

### Key Architectural Decisions

- **Guard is not a web proxy.** It owns the network attachment and published port, and installs nftables rules in the namespace shared with the harness. Traffic reaches the harness web server through the guard-owned port; the guard does not serve the product UI. See [source compose](../../../../../resources/source-compose.yml) and [guard implementation](../../../../../guard/guard.py).
- **Least privilege is split by role.** The guard receives only `CAP_NET_ADMIN` to manage its namespace firewall; the harness receives no added capabilities. Both have read-only root filesystems and resource limits. The controller checks effective restrictions before exposing the UI.
- **Network isolation is layered, not a promise of complete safety.** Firewall rules block protected private, link-local and carrier-grade ranges, and Podman blackhole routes provide another layer. Public IPv4 egress remains available. Explicit IP, protocol and port exceptions allow every process in the sandbox to reach those services. IPv6 is disabled and dropped. See [policy and compose renderer](../../../../../crates/controller/src/compose.rs).

## Component Relationships

<!-- mermaid-checked: no \n, no em-dash/en-dash, no {} in labels, subgraphs are id["label"], arrows are -->|"label"|, all subgraphs closed by end, ids unique -->
```mermaid
flowchart LR
    subgraph Presentation2["Presentation"]
        cSetup2["Setup window"]
        cProduct2["Product window"]
    end
    subgraph Control2["Native control"]
        cLifecycle2["Lifecycle controller"]
        cPolicy2["Policy compiler and compose renderer"]
        cAuth2["Authenticated readiness"]
        cUpdates2["Release staging and recovery"]
    end
    subgraph Infrastructure2["Sandbox infrastructure"]
        cProvider2["Podman and compose provider"]
        cGuard2["Guard container"]
        cRules2["Firewall and routes"]
        cHarness2["Harness container"]
        cVolume2[("Session volume")]
    end

    cSetup2 -->|"start stop restart settings"| cLifecycle2
    cLifecycle2 -->|"renders verified configuration"| cPolicy2
    cPolicy2 -->|"supplies policy and compose"| cProvider2
    cLifecycle2 -->|"orchestrates"| cProvider2
    cProvider2 -->|"starts first"| cGuard2
    cGuard2 -->|"installs and checks"| cRules2
    cProvider2 -->|"starts after guard health"| cHarness2
    cRules2 -->|"constrains shared namespace"| cHarness2
    cHarness2 -->|"reads and writes"| cVolume2
    cLifecycle2 -->|"checks current token and health"| cAuth2
    cAuth2 -->|"verifies loopback UI"| cHarness2
    cAuth2 -->|"readiness gates opening"| cProduct2
    cProduct2 -->|"authenticated web traffic"| cHarness2
    cLifecycle2 -->|"stages or activates"| cUpdates2
    cUpdates2 -->|"backs up and restores"| cVolume2
```

### Component Inventory

| Component                            | Layer          | Type                     | Responsibility                                                                       |
| ------------------------------------ | -------------- | ------------------------ | ------------------------------------------------------------------------------------ |
| Setup window                         | Presentation   | Bundled WebView          | User controls, status, settings and recovery; authorized to call native commands     |
| Product window                       | Presentation   | Restricted WebView       | Displays the existing Harness UI over authenticated loopback HTTP                    |
| Lifecycle controller                 | Native control | Rust controller          | Serializes operations, provisions the runtime, owns resources and verifies startup   |
| Policy compiler and compose renderer | Native control | Rust modules             | Validate settings, generate guard policy and render the app-owned stack              |
| Authenticated readiness              | Native control | Rust module              | Obtain the current startup token and verify a successful authenticated HTML response |
| Release staging and recovery         | Native control | Rust modules             | Stage coherent updates, back up sessions and restore data on failed activation       |
| Podman and compose provider          | Infrastructure | Runtime                  | Create and manage the app-owned containers, network and volume                       |
| Guard container                      | Infrastructure | Network policy installer | Own the shared namespace and port; install and self-check the firewall               |
| Harness container                    | Infrastructure | Application              | Run the Harness web server, agent and tools with restricted privileges               |
| Session volume                       | Infrastructure | Persistent storage       | Keep session data across container removal and recreation                            |

### What the sandbox controls do

1. **Start sandbox:** Discover or validate the rootless runtime, ensure the release images are available, select a loopback port and isolated subnet, render the policy and compose file, and prepare the session volume. Compose starts the guard first; only after its policy health check succeeds does it start the harness. The controller verifies effective isolation, waits for harness health, obtains the current startup token and tests authenticated access before opening the product window. A failed start attempts to stop owned containers and reports errors.
2. **Stop sandbox:** Stop and remove this installation's owned containers, with the harness and other dependents before the guard because they share its network namespace. Close the product window and return to setup. The persistent session volume, image cache and Podman machine are not deleted or stopped by this action.
3. **Restart sandbox:** Stop, then start again. This recreates the containers, obtains the new startup token, applies pending network or folder settings, and activates a fully staged container update if one is ready. Before an update activation, the controller backs up the session volume; if activation fails, recovery restores the matching data and previous release.
4. **Closing versus quitting:** In the current implementation, closing a window while the sandbox is ready hides it to the system tray; choosing Quit from the tray stops the owned sandbox. Consult the current [window lifecycle implementation](../../../../../src-tauri/src/main.rs) when changing it.

The exact startup and teardown paths are in the [lifecycle controller](../../../../../crates/controller/src/lifecycle.rs); the readiness exchange is in [authentication](../../../../../crates/controller/src/auth.rs). The [real Podman test](../../../../../crates/controller/tests/podman.rs) exercises authentication, restarts and persistent data, but its existence alone does not mean it was run for this document.
