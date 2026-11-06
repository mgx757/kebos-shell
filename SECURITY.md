# Security policy

## Reporting a vulnerability

Please report it privately, not in a public issue:

1. Open <https://github.com/saleh0x1/oluza-shell-releases/security/advisories/new>.
2. Describe the problem, the version, and the steps to reproduce it.

You'll get a reply within 7 days. Please give us time to release a fix before you publish details. Reports are credited in the release notes unless you prefer otherwise.

These count as vulnerabilities:

- getting past a check on the elevation pipe, or gaining elevation without UAC approval
- a secret reaching `projects.json`, a log or an IPC response
- text printed by a program running script in the window, opening something other than a web link, or making the app connect somewhere
- getting the app to read or delete a file outside its own folders
- installing an update with a bad signature (from the first release with updates)

These don't count: a program you ran doing something a program can do, and malware already running as your user. OLUZA Shell is not a sandbox. [The threat model](docs/security/threat-model.md) explains what it does and doesn't defend against.

## Supported versions

| Version | Supported |
| --- | --- |
| 1.0.x | Yes |
| Earlier than 1.0 | No. Please update |

Only the newest 1.0.x release gets fixes.
