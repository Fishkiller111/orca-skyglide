# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.9.0-beta.x` | Yes (current public beta) |
| `< 0.9.0-beta.1` | No (upgrade to `0.9.0-beta.1`) |

---

## Security Architecture & Guarantees

`orca-skyglide` controls native macOS Accessibility and input APIs (`trusted-worker` execution profile). We treat desktop safety, secret isolation, and supply-chain verification as first-class invariants:

1. **Loopback-Only Authenticated Control Plane**:
   - `skyglide-daemon` binds exclusively to `127.0.0.1` (default port `17420`).
   - All privileged control routes (`/config`, `/stop`, `/events`, `/status`, `/history`, `/approval/respond`, `/overlay/test`, `/voice/dispatch`, `/voice/transcribe`) require a per-launch cryptographically random 192-bit `SKYGLIDE_CONTROL_TOKEN` passed via environment variable and sent as an HTTP `Authorization: Bearer` header—never via CLI argv.
2. **Encrypted Secret Storage**:
   - Optional planner and ASR API keys are stored via Orca `secrets:own` (OS Keychain / encrypted host store), pushed directly over loopback `POST /config`, never echoed in status responses, and never logged.
3. **Fail-Closed Desktop Guardrails**:
   - Default execution mode is `preview` (dry-run, zero UI mutations).
   - Hard refusal on `AXSecureTextField` password fields (never read or typed).
   - Destructive keywords (`delete`, `remove`, `send`, `pay`, `transfer`, etc.) and dangerous hotkeys (`cmd+q`, etc.) require explicit **Allow Once** approval in the floating Risk Approval HUD or Orca panel, and **fail closed** when no UI subscriber is attached.
   - Physical mouse movement immediately aborts active automation (`yielded_to_human`), complemented by global double-`Esc` emergency stop.
4. **Hardened First-Enable Binary Bootstrap (`plugin/src/bootstrap.ts`)**:
   - Strictly enforces `https://` release URLs (allowing `http://` only for explicit loopback hosts in local automated tests; embedded URL credentials rejected).
   - Computes Node `crypto.createHash('sha256')` over the downloaded `.tar.gz` and verifies against `SHA256SUMS.txt` **before** invoking `tar`. Any mismatch aborts immediately without extracting a single byte.
   - Inspects `tar -tzf` and `tar -tvzf` before extraction to reject absolute paths, `..` traversal segments, special devices, and escaping symlinks/hardlinks.
   - Verifies macOS code signatures (`codesign --verify --strict`) and installs atomically into `~/Library/Caches/orca-skyglide/bin/`, cleaning up `0700` staging directories in `finally`.

---

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report privately via **GitHub Security Advisories** (`https://github.com/Fishkiller111/orca-skyglide/security/advisories/new`) with:
- A clear description of the issue and affected component (`daemon/`, `overlay/`, `plugin/src/bootstrap.ts`, etc.)
- Minimal reproduction steps or proof-of-concept
- Affected macOS, Orca, and SkyGlide versions

We aim to acknowledge reports within 48 hours and coordinate a fix and advisory before public disclosure.
