# Security policy

## Supported versions

| Version         | Supported                                                  |
| --------------- | ---------------------------------------------------------- |
| 1.0.1 and later | ✅                                                         |
| 1.0.0           | ❌ withdrawn (insecure installer removed from the release) |

## Reporting a vulnerability

Please do not open public issues for security problems. Use GitHub's private
vulnerability reporting instead: open the **Security** tab of this repository,
choose **Report a vulnerability**, and describe the issue privately. If that
option is unavailable to you, contact the repository owner through their
GitHub profile.

Please include:

- affected version or commit,
- a description of the impact, and
- steps or a proof of concept if you have one.

## Response expectation

This is a solo-maintained project. The goal is an initial acknowledgement
within one week and a triage decision (or a request for more information)
shortly after. Fixes follow the project's release cadence described in
[docs/CONFIGURATION.md](docs/CONFIGURATION.md).

## Scope notes

- The desktop app runs an isolated Podman sandbox. Findings that require the
  attacker to already control the host are usually out of scope unless they
  break the isolation boundary (container escape, secret exposure, network
  policy bypass, or compromise of a signed update channel).
- Disclosed historical identifiers and the pre-rotation signing keys are
  treated as disclosed; do not report their prior existence, but do report any
  _new_ exposure of signing material.
