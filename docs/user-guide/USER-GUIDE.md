# DSH Desktop User Guide

A friendly, step-by-step guide for using **DSH Desktop** — the desktop app that runs
DeepSeek Harness inside a protected sandbox on your computer.

Everything in this guide is based on the application as shipped (release 1.0.4,
December 2026). Screenshots were captured from the app itself.

---

## 1. What is DSH Desktop?

DeepSeek Harness is an AI assistant that can run commands and work with files for you.
DSH Desktop runs it inside an isolated, self-contained "sandbox" (a protected
container) instead of directly on your computer. This means:

- If the assistant makes a mistake, it can only affect the sandbox — not your personal
  files, passwords, or other apps.
- The app sets everything up for you: it installs the required secure runtime
  (Podman), loads the app files, and protects your network connections.
- Your chat sessions are saved safely and survive restarts.

The experience you use day to day is the same DeepSeek Harness web interface — it simply
opens automatically in its own window, already signed in.

## 2. Requirements

- **macOS 12 or newer.** Windows and Linux are supported by the app, but as of release
  1.0.4 the download page temporarily offers only the Apple Silicon Mac installer.
- An Apple Silicon Mac (the computers with an M1, M2, M3, or M4 chip) for the current
  release. The release notes say the other platforms were temporarily suspended.
- Internet connection for the first start, while the app verifies and sets up its
  secure runtime.

## 3. Download and install

1. Open the releases page in your web browser:
   **<https://github.com/DINHDUY/dsh-desktop/releases>**
2. At the top you will see the newest release, for example **“DSH Desktop 1.0.4”**
   marked *Latest*.
3. In the **Assets** list of that release, download the disk image for your computer.
   For an Apple Silicon Mac it is named like:

   ```text
   DSH-Desktop-1.0.4-darwin-aarch64-DSH.Desktop_1.0.4_aarch64.dmg
   ```

   (You can ignore any file ending in `.sig` — that is a signature file used by the
   app's update system, not by you.)
4. Double-click the downloaded `.dmg` file. A window opens showing the app icon.
5. Drag **DSH Desktop** into the **Applications** folder shown in that window.
6. Open your Applications folder (or Launchpad) and double-click **DSH Desktop** to
   start it.

## 4. First launch and setup

When you start the app for the first time, a small window called the **start window**
appears.

![The start window before the sandbox has started](images/01-start-window-first-launch.png)

1. Click **Start sandbox**.
2. The first start can take a few minutes: the app checks the secure runtime, verifies
   the app files, applies security settings, prepares your session storage, starts the
   workspace, and confirms that everything is protected.
3. If this is the first time DSH Desktop runs on your computer, it needs the free
   **Podman** runtime. The app opens the verified installer for you and shows a card
   like the one below. Click **Continue installation** and follow the prompts. Your
   sessions and settings are never at risk during this.

   ![The first-run screen asking to finish installing Podman](images/04-podman-install-required.png)

4. When startup finishes, the **DeepSeek Harness** window opens by itself, already
   signed in. You can close the start window — the sandbox keeps running.

> **Tip:** If you open the app a second time later, it does not start over; it simply
> brings the existing window back.

### The DeepSeek Harness window: your first key

The first time the Harness interface opens, it may show a short **Preview Notice**
(welcome message) and then an **“Add an API key to get started”** dialog:

- To use the official DeepSeek models, choose **Save and continue** and paste your
  DeepSeek API key, or
- Choose **Configure later** and add a key yourself at any time (see
  [section 7](#7-deepseek-harness--settings--models--custom-providers)).

## 5. The start window (the window that "flashes" when you launch the app)

Every time you launch DSH Desktop you may briefly see the start window. It is the app's
control panel and status display. It has two tabs: **Sandbox** and **Settings**.

### Sandbox tab

![The start window while the sandbox is starting](images/02-startup-progress.png)

- **Status card** — the big card at the top always tells you what the app is doing in
  plain words, for example *“Getting your workspace ready — Verifying required app
  files”* with a progress bar (*“Step 2 of 8”*), or *“Sandbox is running — Your
  sessions are available and protected.”*
- **Start sandbox / Restart sandbox / Stop sandbox** — the buttons available to you
  depend on what is happening. You normally press **Start sandbox** once, and use
  **Restart sandbox** after changing settings that need a restart.
- **Startup details** — a checklist of the eight startup steps, each marked
  *waiting, running, done,* or *failed*. Useful if something goes wrong.
- **Updates** — shows the state of container updates (for example *“The container
  release is current.”*). Buttons here let you **Check container updates** or
  **Update desktop app**. A downloaded container update activates at the next safe
  restart; if an update ever fails, the app automatically restores your previous
  working version and sessions.
- **Technical details** — a live log of what the app is doing, with buttons to pause
  or clear the view and a **Copy diagnostics** button for sharing details with support.
- **Status bar hint** — when the sandbox is running, closing this window hides it to
  the status bar (the tray). Use the tray menu to choose **Open DSH Desktop** or
  **Quit**. Choosing **Quit** is the only way to stop the sandbox completely; closing
  the window alone keeps it running.

![The start window when the sandbox is running](images/03-sandbox-running.png)

### Background mode

![The Settings tab with Background mode open](images/05-settings-background.png)

**Background mode → Keep sandbox running when the window closes.**
With this checked, closing the window leaves your sandbox and sessions running in the
background (the app moves to the status bar). Uncheck it if you prefer the app to
wind down when you close the window.

## 6. Settings tab, section by section

![Settings tab overview: Background mode, Network isolation, Host folder mappings](images/05-settings-background.png)

The **Settings** tab groups three collapsible sections. Click a section header to open
it.

### 6.1 Network isolation

![The Network isolation section expanded](images/06-settings-network-isolation.png)

The sandbox **cannot reach your home or office network** by default. It can reach the
public internet, but private addresses (like `192.168.x.x`) are blocked so that a
mistake — or a trick hidden in a web page the assistant reads — can never touch your
router, network storage, or other devices. This section lets you fine-tune that rule:

- **Protected blocked ranges** — the list of address ranges that are *always* blocked.
  These can never be removed.
- **Additional blocked ranges** — extra ranges you want blocked on top of the
  default list (for example `192.168.0.0/16`). Type the range and click **Add blocked
  range**.
- **Allowed private services** — the way to *allow* one specific device on your local
  network. Each entry is one IP address, one protocol (TCP or UDP), and the exact
  ports (for example `443, 8443`). Ports you do not list stay blocked even on an
  allowed address — up to 8 ports per entry. Click **Add allowed service** to add one.
  This is the setting you need for a local AI model — see
  [section 7](#7-deepseek-harness--settings--models--custom-providers).
- **Shared tailnet / carrier-NAT endpoints** — the same idea for a few individual
  addresses inside the special Tailscale-style range (`100.64.x.x`). The rest of that
  range stays blocked.
- The yellow warning is important: **anything you allow can be contacted by every
  program inside the sandbox**, including commands the assistant runs. Never allow
  routers, storage administration pages, or password services.
- **Save network policy** stores your changes; **Reset to secure defaults** removes all
  of your exceptions. Changed settings ask you to **restart the sandbox** before they
  take effect.

### 6.2 Host folder mappings

![The Host folder mappings section with a shared folder](images/07-settings-folders.png)

This section optionally shares a folder from your computer inside the sandbox:

- The row for **/data** lets you pick a local folder (with the folder button) that
  appears inside the sandbox at `/data`.
- On macOS, choose folders inside your home directory; on Windows, use a drive path
  such as `C:\Users\yourname\folder`.
- The **Status** column tells you whether the folder is currently *Active*, or if a
  change is *Saved — restart required*.
- If a version of the runtime that does not support folder sharing is in use, the app
  explains it here and simply keeps using its own safe session storage.

Your chat sessions themselves are always kept in the app's own protected storage and
are never deleted by changing these settings.

## 7. DeepSeek Harness › Settings › Models › Custom Providers

This section explains how to connect **local LLMs** — models that run on your own
computer or another machine you control (for example with Ollama or LM Studio) —
instead of, or in addition to, cloud providers.

The model settings live in the **DeepSeek Harness window** (not in the DSH Desktop
start window).

### 7.1 Understand the sandbox address rule first

The assistant runs *inside* the sandbox, so “this computer” for the assistant is the
sandbox, not your Mac:

- An address like `127.0.0.1` or `localhost` inside the sandbox refers to the sandbox
  itself — **not** to the program running on your Mac.
- Your local network addresses (like `192.168.x.x`) are blocked by default
  (see [section 6.1](#61-network-isolation)).

So a local model is reachable in two steps: **allow its address and port** in the
start window's Network isolation settings, then **add it as a custom provider** in the
Harness window.

### 7.2 Step 1 — Allow the model server in DSH Desktop

Example: you run a model server on your computer (or on another PC in your home) and
it listens on port `11434` (the default port used by Ollama). Use the address at which
that server is reachable from your network — for instance your computer's local IP
such as `192.168.1.50`.

1. Open the **DSH Desktop** start window → **Settings** tab → **Network isolation**.
2. Under **Allowed private services**, fill in:
   - **Address:** the server's IP, e.g. `192.168.1.50`
   - **Protocol:** TCP
   - **Ports:** `11434`
   - **Label (optional):** anything to remind you, e.g. `ollama`
3. Click **Add allowed service**, then **Save network policy**.
4. If prompted, click **Restart sandbox** (or use **Restart sandbox** on the Sandbox
   tab).

> Only allow the model server. Remember: every program in the sandbox can contact
> anything you allow. If your model server uses a Tailscale-style address
> (`100.64.x.x`), add it under **Shared tailnet / carrier-NAT endpoints** instead.

### 7.3 Step 2 — Add the provider in DeepSeek Harness

1. In the **DeepSeek Harness** window, open **Settings**, then choose **Models**.

   ![The Harness Models page with the DeepSeek card and Add model provider](images/providers-models-page.png)

2. Click **Add model provider**, then switch the card to **Custom model API**. This
   is the form for “a relay, a self-hosted server, or any other OpenAI- or
   Anthropic-compatible endpoint”.

   ![The Custom model API form](images/providers-custom-form.png)

3. Fill in the form (plain-language meaning of each field):

   | Field | What to enter |
   | --- | --- |
   | **Provider ID** | A short nickname in lowercase letters, digits, and dashes, starting with a letter — for example `ollama`. This name is permanent: requests and saved sessions remember it, so to rename a provider you must add a new one and delete the old one. |
   | **Display name** | A friendly name shown in the interface, e.g. `My local Ollama`. Editable later. |
   | **Base URL** | Where the model server lives, e.g. `http://192.168.1.50:11434/v1`. Use the address you allowed in step 7.2 — never `localhost`. Check your model server's documentation for the exact address (many local servers expose an OpenAI-compatible endpoint under `/v1`). |
   | **API protocol** | Pick the language your server speaks. The chooser offers **OpenAI Chat Completions**, **OpenAI Responses**, and **Anthropic Messages**. Most local servers (including Ollama's OpenAI-compatible mode) use **OpenAI Chat Completions**. |
   | **API key** | Many local servers do not check a key. Leave this field empty if yours does not require one. |
   | **Models** | The list of models the assistant may choose from. Click **Fetch available models** to ask the server what it offers and tick the ones you want — or click **Add model** and type the model name yourself (e.g. `qwen3:8b`). At least one model is required. |

4. Click **Create provider**.

### 7.4 Select and use your local model

Configured providers appear in the model picker of the chat window. Selecting a model
there also makes it the default for new sessions. If the model server is not running
or the address was not allowed, requests to that model fail — re-check steps 7.2 and
7.3.

Two helpful extras on the Models page:

- **Fetch available models** asks the endpoint which models it serves and opens a
  searchable picker; tick or untick models and choose **Update list**. If fetching
  fails or lists nothing, add model names by hand — that works just the same.
- Model changes apply to your **next request**; there is no server restart involved.

### 7.5 A note on the official DeepSeek provider

The same Models page handles the official DeepSeek service: the **DeepSeek** card has
a single **API key** field. Paste your key and click **Apply**. Keys are stored
securely and are shown back to you only in redacted form. Third-party services such
as Anthropic or OpenAI can be added from the same **Add model provider** dialog using
the **Third-party model provider** tab, which lists providers the app knows about.

## 8. Everyday habits

- **Working:** keep the DeepSeek Harness window open like any web app.
- **Pausing:** close the window; the sandbox keeps running in the background
  (status bar). Reopen it any time from the tray menu.
- **Stopping:** tray menu → **Quit**. This saves state and stops the sandbox. Your
  sessions remain saved.
- **Updates:** the start window's **Updates** section reports the status. Container
  updates are verified before use and activate at a safe restart; desktop app
  updates verify the download before touching the sandbox. If an update goes wrong,
  the app restores your last working version and sessions automatically.
- **Uninstalling:** removing the app does not remove your saved sessions or the
  secure runtime. Export or back up your sessions first if you need them.

---

*Questions or problems:* open the start window → **Technical details** → **Copy
diagnostics**, and share the copied text with whoever is helping you.