# Agent operations

OctaCity packages are immutable agent bundles. The agent validates and runs an
operator-managed installation; it never enrolls, installs, or updates itself.
This separation keeps package and service-manager privileges outside job code.

## Verify a release

Download the platform archive and its `.sha256` file, then verify both the
checksum and GitHub build-provenance attestation before extracting it:

```shell
sha256sum --check octacity-agent-linux-amd64.tar.gz.sha256
gh attestation verify --repo OctaHive/OctaCity octacity-agent-linux-amd64.tar.gz
```

On macOS use `shasum -a 256 -c`; on Windows use `Get-FileHash` and compare the
lowercase SHA-256. After extraction, verify every line in the bundled
`SHA256SUMS` before copying files into their final locations.

The build-time Agent packager can include a separately built protected-reader
worker with `--protected-reader <binary>` and
`--protected-reader-platform linux-x86_64|linux-aarch64`. Both options are
required together. The worker is stored below its own guest-platform directory
in `workers/protected-reader`, with its platform and SHA-256 in a separate
worker `manifest.json`. Both that manifest and the executable are covered by
the archive's `SHA256SUMS`; the main product manifest retains its existing
component contract. A macOS Agent archive can therefore
carry a Linux ARM64 worker for its VM without treating that worker as a macOS
executable. Packaging the bytes does not qualify or enable controlled Jobs;
installed inventory and the selected backend's physical contracts must still
pass. Archives without these options retain their ordinary layout.

The optional `protected_reader` configuration freezes a dedicated
`release_root`, relative `entrypoint`, binary `platform`, immutable `tool` and
`executable` references, and the resource/output tuple for the reader operation.
Its distribution must be separate from work, state, cache, Octa, source-plugin
and enrollment-credential directories and must contain no configured workload
identity tokens. Model requests cannot supply a replacement executable,
source root, credentials or network settings. Omitting the configuration keeps
ordinary Agent behavior unchanged. Validating this metadata alone does not
enable controlled Jobs: verified binary inventory, supervised execution and
the qualified Job attachment remain required.

Octa is a separate product and release. Verify its archive and provenance in
the same way, then install its complete runner, capability manifest, plugin
directory, and `Octa.lock` below the configured `octa_release_root`.

An Octa task plugin may declare a compatible external executable without
making that provider part of the Agent protocol. Configure such tools under
`tool_executables` by product identity, exact version, Octa runtime platform,
absolute path, and SHA-256. At startup the Agent re-hashes the executable and
matches it to the installed Octa compatibility metadata and plugin lock before
discovering source plugins or contacting the coordinator. The executable must
be a real executable file outside Agent job-writable roots and must not be
writable by an untrusted local user. Omitting a tool keeps its plugin
capability unavailable while leaving ordinary CI/CD execution valid.

An independently pinned runtime companion may opt into a `guest_filename`
under `tool_executables`. The verified inventory checks that it is a single safe
filename and does not collide with another selected executable. Omitted names
retain their opaque `tool-N` paths; named companions do not renumber those paths.
This metadata grants no execution authority: JobSpec v3 must still select each
companion's exact identity, version and digest in its executable permissions.

JobSpec v1/v2 do not carry a per-Job tool selector. A configured executable is
therefore projected into every execution accepted by that Agent, although only
the release-locked plugin knows its environment selector. Run such a
configuration as a dedicated Agent and Pool restricted to the intended
Projects, and do not install ambient model credentials for that service
identity. Signed per-Job selection belongs to the Factory Permission Set in
JobSpec v3; the existing protocol is not reinterpreted.

Private Factory credential values are installed separately from the public
Agent configuration. `factory_credential_profiles` maps an operator-selected
logical name to an absolute private JSON file, for example:

```toml
factory_credential_profiles = { model_service = "/run/octacity-private/model-service.json" }
```

Each file contains a bounded object of named string values. Duplicate names,
non-string values, invalid files, symlinks, and access by other local users are
rejected when Factory execution is enabled. Keep the files in an owner-private
directory outside work, state, cache, and installed distributions. The Agent
loads no profile values when `factory_permissions` is absent; ordinary CI/CD
does not need these optional files or their parent directories when references
are normalized absolute paths. References cannot name job or installation
storage; enabling Factory applies full canonical and private-file
validation before loading any values. `octacity-agent validate` checks the same
enabled installation as daemon startup without contacting a model provider.
Invalid private-profile references produce a stable diagnostic without disclosing
the file or parent-directory path, JSON contents, or credential values.

For native JSON-file credentials, an operator may add `access_check` to the
structured `factory_credential_profiles` reference. It contains an absolute
`program`, an `arguments` array (at most 32 entries, each at most 4096 bytes), and
`timeout_seconds` (1–120). The local command runs before the file is materialized
and before task startup, with no shell, task input or inherited environment;
stdin/stdout/stderr are closed or discarded. Its deadline is bounded by the Job
deadline and cancellation terminates its process group. Exit `75` (`EX_TEMPFAIL`)
means that the credential owner is busy, not unauthorized. The Agent retries
once per second within the original Job deadline, including contention when
acquiring the persistent credential lease. Cancellation interrupts the wait;
exhausting the deadline produces the ordinary timeout. Other nonzero exits or a
check timeout record `credential_access` preparation failure without exposing command output.
After success the Agent reads the refreshed private file. A concurrent rotation
before lease acquisition requires rereading the current credentials; an older
execution copy still cannot overwrite an operator replacement. The command belongs to
the operator configuration; signed Jobs can select a logical credential profile
but cannot provide a host command. The default stand installs this check through
`factory-stand-login`; `octacity-agent validate` validates configuration without
running the network check.

Installing a profile grants no Job authority. A signed Factory request must
select its exact logical name within the local permission ceiling, and the
immutable protected task must declare the selected variables as required
secrets. Values are injected only after those checks; they remain absent from
the public JobSpec and diagnostics. Loaded values and encoded file buffers are
erased when released. Keep this installation on the dedicated Agent/Pool
described above.

Writable Factory implementation and rework stages may additionally request a
trusted ChangeSet capture. Configure `change_set_capture` with the provider and
exact executable path, version, platform, and SHA-256. The Agent revalidates it
and invokes it outside the harness only after a successful runner; omitting it
rejects signed capture intent before source materialization while ordinary
CI/CD and Factory stages without capture remain available.

The signed capture instruction is the authority for allowed and forbidden
repository-relative paths, changed-file count, per-file and aggregate bytes,
empty changes, binary content, and the stable built-in secret detectors. The
Agent re-resolves the owned repository root and requires the candidate to have
the checked-out predecessor as its sole parent. Implementation starts from the
original exact base; rework starts from the previously accepted candidate,
while its new bundle remains self-contained above the original exact base. The
Agent rejects submodules and escaping symlinks and reads sizes and bytes from
the candidate Git objects. Repository hooks and
configuration cannot widen this policy. A violation is reported as a typed
secret-safe capture failure and produces no bundle or manifest eligible for
publication.

Successful capture components use the ordinary bounded Artifact publisher.
The signed Artifact count, aggregate-byte, and single-output ceilings must
therefore include the required bundle and manifest plus the optional patch.
The Agent snapshots and hashes the capture files again, publishes them under
reserved logical names, and does not report successful Job completion until
the coordinator has independently verified every upload. Exact retries reuse
the existing fenced upload identities; they do not allocate another logical
candidate.

The same configured Git tool reconstructs accepted candidates for validation,
evaluation, and rework. These Jobs fetch the original exact base through the
source plugin and receive the accepted bundle and manifest as verified protected
inputs. The Agent imports the reserved bundle ref with hooks and ambient Git
configuration disabled, checks exact ancestry and a clean checkout, and never
uses a remote branch as candidate authority. Evaluation source is projected
read-only by both supported isolated backends; rework mutability is explicit in
the signed Factory mount policy.

With Microsandbox, factory writable mounts share one signed Job disk allowance. Materialized bytes
are deducted first; half the remaining growth is reserved for private `scratch`,
with the other half divided among `output` and approved writable source roots.
The SDK enforces these separate mount quotas, whose sum stays within the Job
allowance. Small allocations retain at least one MiB per root or fail before
startup. Ordinary non-Factory Jobs retain their single writable-root allocation.

## Install and enroll

Create a dedicated `octacity` service account with no interactive login. Keep
the following roots separate and owned by that account:

- an ephemeral, quota-backed `work_root`;
- persistent `state_root` and cache root;
- read-only Octa and source-plugin release roots;
- a private configuration directory containing the enrollment token.

Each archive contains a platform-specific `share/agent.example.toml`. Copy it
to the platform configuration path, replace every sample identity, origin,
key, and filesystem path, then restrict the file and its parent directory to
the service identity. The macOS and Windows examples intentionally advertise
no runtime until an operator configures a supported backend. The procedures below
run validation with the same identity and isolation settings as the service;
validating as an unrelated administrator would test the wrong ownership model.

The enrollment token authenticates agent registration. It is an opaque value
issued by the server in the form
`enrollment.<credential-uuid>.<base64url-secret>`; operators must copy it
without decoding or editing it. After successful registration the running
Agent promotes it in memory to the corresponding registration credential.
Server signing keys authenticate leased `JobSpec` documents and are
independent. Never place either value in a service environment variable or
command line.

Issue the credential on the trusted management network with
`POST /api/v1/agent-enrollments`. The request binds an exact Pool version and,
optionally, an exact operating-system/architecture pair; it also supplies 32
cryptographically random bytes as URL-safe unpadded base64. The server controls
the expiry using `agent_enrollment_lifetime_milliseconds`, persists only the
secret digest, and returns the full bearer only in this response. Repeating an
identical request with the same `Idempotency-Key` recovers the same bearer;
reusing that key for different input is rejected. See the complete example in
[Management REST v1](../reference/management-rest-v1.md#6-issue-a-one-time-enrollment-credential).

### Linux systemd

On a clean Linux host, create the service identity and private default roots
before copying the verified bundle and configuration:

```shell
sudo useradd --system --home-dir /var/lib/octacity --create-home --shell /usr/sbin/nologin octacity
sudo install -d -o octacity -g octacity -m 0700 /etc/octacity /var/lib/octacity/work /var/lib/octacity/state /var/lib/octacity/cache
sudo install -d -o root -g root -m 0755 /opt/octacity /opt/octacity/releases
```

Extract the verified archive into a root-owned version directory and create the
path used by the packaged service definition. Replace `VERSION` with the
verified release version:

```shell
VERSION=0.1.0
sudo install -d -o root -g root -m 0755 "/opt/octacity/releases/$VERSION"
sudo tar -xzf "octacity-agent-linux-amd64.tar.gz" -C "/opt/octacity/releases/$VERSION"
sudo ln -s "releases/$VERSION" /opt/octacity/.current-new
sudo mv -Tf /opt/octacity/.current-new /opt/octacity/current
```

Copy configuration and enrollment material into `/etc/octacity` as files owned
by `octacity:octacity` with mode `0600`, for example:

```shell
sudo install -o octacity -g octacity -m 0600 /opt/octacity/current/share/agent.example.toml /etc/octacity/agent.toml
sudo install -o octacity -g octacity -m 0600 ./enrollment-token /etc/octacity/enrollment-token
```

The systemd unit creates
`/var/lib/octacity` and `/run/octacity-identities` with mode `0700` on every
start; an external identity service may then populate the latter directory.

Install the packaged unit and exactly the runtime drop-ins that match the
validated configuration. For example, the default Linux Native configuration
uses:

```shell
sudo install -o root -g root -m 0644 /opt/octacity/current/share/systemd/octacity-agent.service /etc/systemd/system/octacity-agent.service
sudo install -d -o root -g root -m 0755 /etc/systemd/system/octacity-agent.service.d
sudo install -o root -g root -m 0644 /opt/octacity/current/share/systemd/native-runtime.conf /etc/systemd/system/octacity-agent.service.d/native-runtime.conf
```

Adjust only the declared writable paths when configured roots differ. Other
runtime-specific drop-ins belong below
`/etc/systemd/system/octacity-agent.service.d/`:

- `native-runtime.conf` delegates the service's own cgroup with the `cpu`,
  `io`, `memory`, and `pids` controllers while keeping the agent process in a
  non-delegated child subgroup;
- `microsandbox-runtime.conf` exposes KVM to the `octacity` account;
- `containerd-runtime.conf` grants the dedicated socket group access to the
  trusted system containerd daemon.

The packaged Native drop-in and `native_linux_cgroup_root` both use
`/sys/fs/cgroup/system.slice/octacity-agent.service`. systemd creates and owns
that path, delegates only the listed controllers, and places the agent process
in the `agent` subgroup so the parent can host per-job children. If the unit is
moved to another slice, change `native_linux_cgroup_root` and the drop-in's
`ReadWritePaths` together. Before enabling the containerd
drop-in, create the `octacity-containerd` group and configure the selected
containerd socket to be owned by that group with no access for other users.
The package deliberately does not alter daemon socket ownership.

Then run:

```shell
sudo systemctl daemon-reload
sudo systemctl enable --now octacity-agent.service
systemctl status octacity-agent.service
```

`ExecStartPre` runs `octacity-agent validate` as `octacity` inside the same
delegated service cgroup before the long-lived worker starts. This is required
for Native validation: running the command from an administrator shell would
neither have the service's cgroup nor test the service account's filesystem
access. Inspect `journalctl -u octacity-agent.service` if validation prevents
startup.

Native execution additionally requires the documented delegated cgroup v2 and
quota-backed work filesystem. OCI hypervisor execution requires access to its
hypervisor device. The currently tested OCI process backend uses a system
containerd daemon. Granting its dedicated socket group to the agent is an
explicit host-administrator trust decision because control of that daemon is
effectively host-root authority. Repository code receives neither that socket
nor the agent's host mount namespace. Rootless containerd is not claimed until
it passes the same retained backend contract with correct RootlessKit path and
cgroup mapping.

### macOS launchd

Direct Host execution needs no virtualization service. Apple VF isolation is
different: install Apple `container` 0.6 or newer, start its API service for
the same service identity that launches the Agent, install a `linux-aarch64`
Octa runner bundle, and put `work_root` plus `cache.root` on separate bounded
APFS volumes before enabling the commented `apple_vf` provider in
the [macOS configuration example](../reference/examples/agent.macos.example.toml).
The Agent fails startup rather than advertising the
route when the executable, service, guest release, or filesystem boundary is
unavailable.

Choose an unused system UID and GID below 500, then create the non-login account
and private roots. The checks deliberately fail instead of reusing an existing
identifier:

```shell
OCTACITY_UID=399
OCTACITY_GID=399
! dscl . -search /Users UniqueID "$OCTACITY_UID" | grep -q .
! dscl . -search /Groups PrimaryGroupID "$OCTACITY_GID" | grep -q .
sudo dscl . -create /Groups/octacity
sudo dscl . -create /Groups/octacity PrimaryGroupID "$OCTACITY_GID"
sudo dscl . -create /Users/octacity
sudo dscl . -create /Users/octacity UniqueID "$OCTACITY_UID"
sudo dscl . -create /Users/octacity PrimaryGroupID "$OCTACITY_GID"
sudo dscl . -create /Users/octacity NFSHomeDirectory /var/empty
sudo dscl . -create /Users/octacity UserShell /usr/bin/false
sudo install -d -o octacity -g octacity -m 0700 /etc/octacity /var/lib/octacity/work /var/lib/octacity/state /var/lib/octacity/cache
sudo install -d -o root -g wheel -m 0755 /opt/octacity /opt/octacity/releases
VERSION=0.1.0
sudo install -d -o root -g wheel -m 0755 "/opt/octacity/releases/$VERSION"
sudo tar -xzf octacity-agent-macos-arm64.tar.gz -C "/opt/octacity/releases/$VERSION"
sudo ln -s "releases/$VERSION" /opt/octacity/.current-new
sudo mv -hf /opt/octacity/.current-new /opt/octacity/current
sudo install -o octacity -g octacity -m 0600 /opt/octacity/current/share/agent.example.toml /etc/octacity/agent.toml
sudo install -o octacity -g octacity -m 0600 ./enrollment-token /etc/octacity/enrollment-token
sudo install -o octacity -g octacity -m 0600 /dev/null /var/log/octacity-agent.log
sudo -u octacity /opt/octacity/current/bin/octacity-agent validate /etc/octacity/agent.toml
sudo install -o root -g wheel -m 0644 /opt/octacity/current/share/launchd/com.octahive.octacity-agent.plist /Library/LaunchDaemons/com.octahive.octacity-agent.plist
sudo launchctl bootstrap system /Library/LaunchDaemons/com.octahive.octacity-agent.plist
sudo launchctl print system/com.octahive.octacity-agent
```

### Windows Service Control Manager

Extract below `%ProgramFiles%\OctaCity`, create separate protected roots below
`%ProgramData%\OctaCity`, and validate the administrator-owned installation
before registering the virtual service account. Substitute additional
workload-identity files if configured:

The Windows package supports direct Host execution, but its bundled example is
fail-closed: `allow_host_execution = false`, `enabled_runtime_modes = []`, and
`oci_engines = []`. It therefore registers no execution route until an
operator explicitly enables Host with a stable environment identity, a clean
`PATH`, unrestricted-network admission, exact Project policy, and an exact
Pool `execution_allowlist`. Host runs repository code as the service identity and
makes no isolation claim; prefer a qualified isolation or virtualization mode
for untrusted workloads.

```powershell
New-Item -ItemType Directory -Force "$env:ProgramData\OctaCity\config", "$env:ProgramData\OctaCity\work", "$env:ProgramData\OctaCity\state", "$env:ProgramData\OctaCity\cache" | Out-Null
Copy-Item "$env:ProgramFiles\OctaCity\share\agent.example.toml" "$env:ProgramData\OctaCity\config\agent.toml"
Copy-Item .\enrollment-token "$env:ProgramData\OctaCity\config\enrollment-token"
icacls "$env:ProgramData\OctaCity" /inheritance:r /grant:r "SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F"
& "$env:ProgramFiles\OctaCity\bin\octacity-agent.exe" validate "$env:ProgramData\OctaCity\config\agent.toml"
& "$env:ProgramFiles\OctaCity\share\windows\install-service.ps1" -ConfigPath "$env:ProgramData\OctaCity\config\agent.toml"
icacls "$env:ProgramData\OctaCity" /setowner "NT SERVICE\OctaCityAgent" /t /c
icacls "$env:ProgramData\OctaCity" /inheritance:r /grant:r "NT SERVICE\OctaCityAgent:(OI)(CI)F" "SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F" /t /c
Start-Service OctaCityAgent
if ((Get-Service OctaCityAgent).Status -ne "Running") { throw "OctaCityAgent failed runtime validation" }
Set-Service OctaCityAgent -StartupType Automatic
Get-Service OctaCityAgent
Get-WinEvent -FilterHashtable @{LogName='Application'; ProviderName='OctaCityAgent'} -MaxEvents 100
```

The installer registers the service with manual startup so its
virtual account can first receive access to the configuration, credential,
state, cache, and work roots. Its first start performs the same validation as
normal operation; only a running service is switched to automatic startup. Do
not grant a job-writable directory the right to replace the executable or
configuration. The registered command uses the agent's private SCM entry point;
SCM Stop and Shutdown controls trigger the same fenced graceful cancellation as
SIGTERM on Unix. Service-mode tracing is written to the Windows Application
Event Log under the configured service name; foreground `validate` and `run`
commands continue to write compact or JSON logs to stderr.

## Drain, rotate, and upgrade

Drain is a control-plane operation, not a privileged local agent command.
Use the management API's version-guarded Agent drain operation, or publish the
next Pool version with `graceful_drain` or `forced_drain`. Graceful drain lets
the current Lease finish; forced drain requests fenced cancellation. A draining agent
stops acquiring leases, finishes or cancels its active lease according to the
fenced directive, persists terminal delivery, and exits. Wait for the service
to stop before changing files.

To rotate the enrollment token, atomically replace the protected credential
file and restart the service. To rotate a server signing key, add the new key
beside the old one, restart and confirm registration, switch server signing,
then remove the old key in a second restart.

For Unix upgrades, verify and extract into a new directory below
`/opt/octacity/releases`, validate a configuration that points at the new Octa
release, drain and stop the old service, atomically replace the
`/opt/octacity/current` link, and start it. Both packaged Unix service
definitions execute through that link. Create `/opt/octacity/.current-new` as
a relative link to the new release and replace it with `mv -Tf` on Linux or
`mv -hf` on macOS; the macOS `-h` is required so BSD `mv` replaces rather than
follows the existing link. On Windows, drain and stop the service,
install the new versioned directory, update its `binPath` with `sc.exe config`,
validate, and restart. Keep the previous bundle until the new registration
and one job complete. Rollback uses the same drain/stop/switch/start sequence;
never replace binaries under a running agent.

The service-manager part of that sequence is explicit:

```shell
# Linux
sudo systemctl stop octacity-agent.service
sudo mv -Tf /opt/octacity/.current-new /opt/octacity/current
sudo systemctl start octacity-agent.service

# macOS
sudo launchctl bootout system/com.octahive.octacity-agent
sudo mv -hf /opt/octacity/.current-new /opt/octacity/current
sudo launchctl bootstrap system /Library/LaunchDaemons/com.octahive.octacity-agent.plist
```

On Windows, use a versioned `InstallRoot`; quote the complete SCM command so
paths containing spaces remain one argument:

```powershell
$ServiceName = "OctaCityAgent"
$InstallRoot = "$env:ProgramFiles\OctaCity-0.2.0"
$ConfigPath = "$env:ProgramData\OctaCity\config\agent.toml"
Stop-Service $ServiceName
(Get-Service $ServiceName).WaitForStatus("Stopped", [TimeSpan]::FromSeconds(300))
$BinaryPath = ('"{0}" --log-format json service --service-name "{1}" "{2}"' -f (Join-Path $InstallRoot "bin\octacity-agent.exe"), $ServiceName, $ConfigPath)
& sc.exe config $ServiceName binPath= $BinaryPath
if ($LASTEXITCODE -ne 0) { throw "failed to update the service command" }
& (Join-Path $InstallRoot "bin\octacity-agent.exe") validate $ConfigPath
Start-Service $ServiceName
```

## Restart, recovery, and removal

While a Job is completing, the Agent keeps the exact terminal request in its
private attempt state and continues lease heartbeats until acknowledgement.
Retryable transport failures, including HTTP 503 after the HTTP adapter exhausts
its per-request attempts, replay that same document after the configured
`retry_initial_delay_milliseconds`. They do not rerun the task, change its status,
or discard its completion identity. Lease fencing, expiry or shutdown interrupts
the wait; an authoritative `lease_fenced` or `lease_expired` completion response
is handled as loss of that attempt, allowing the worker to keep polling.
Permanent authentication and protocol errors still require operator action.

A Job deadline is recorded as completion reason `timed_out`, with execution
failure class. Its Job, Attempt and Build use their ordinary `failed` states.
The server persists those facts and downstream dependency changes atomically;
duplicate completion requests return the same retained result. A Factory Run
then observes the terminal Build and applies its configured failure policy. If
resource consumption is unavailable, it retains the existing explicit blocked
diagnostic rather than inventing zero consumption or continuing to wait for a
running Build. Recovery after an Agent process restart remains the interrupted
attempt cleanup described below; it does not resume execution or republish an
old completion under a new registration.

An installed command can opt in to the original Build deadline with an empty
`OCTACITY_BUILD_DEADLINE_UNIX_MS` variable in its sealed Octafile. The Agent
fills it in the runner's Start message so the command can reserve time for its
final report. The deadline includes time already spent on preparation and
runner startup. If the Agent cannot read the declaration, it starts the runner
without adding deadline metadata.

Restart an unchanged installation with the native service manager:

```shell
# Linux
sudo systemctl restart octacity-agent.service

# macOS
sudo launchctl bootout system/com.octahive.octacity-agent
sudo launchctl bootstrap system /Library/LaunchDaemons/com.octahive.octacity-agent.plist
```

On Windows run `Restart-Service OctaCityAgent` from an elevated PowerShell
session.

On every start the agent destroys backend-owned orphans before removing only
journal-proven interrupted workspaces. Unknown or corrupt state remains in
place and is reported for operator inspection. Repeated cleanup is safe.

When disk reserve policy is violated the agent reclaims inactive cache scopes
oldest-first, then advertises `accept_jobs = false` until the work and state
filesystems recover. It continues lease polling so coordinator drain and local
shutdown remain responsive, while rejecting any lease returned against that
admission state. Reservations are added when work, state, and cache roots
reside on the same mounted filesystem, so one pool of free bytes is never
counted more than once. The agent holds an exclusive process lock on the cache
root, so every simultaneously running agent needs a distinct configured root.
It does not delete unrecognized files or incomplete lifecycle state to
manufacture free space.

For removal, first apply the drain precondition above and archive diagnostics
required by policy. Then unregister the service with the platform command:

```shell
# Linux
sudo systemctl disable --now octacity-agent.service
sudo rm /etc/systemd/system/octacity-agent.service
sudo rm -r /etc/systemd/system/octacity-agent.service.d
sudo systemctl daemon-reload

# macOS
sudo launchctl bootout system/com.octahive.octacity-agent
sudo rm /Library/LaunchDaemons/com.octahive.octacity-agent.plist
```

On Windows run
`& "$env:ProgramFiles\OctaCity\share\windows\uninstall-service.ps1"
-StopTimeoutSeconds 300`. The timeout must exceed the configured graceful
cancel, cleanup, and durable completion budgets. systemd deliberately has no
second stop deadline because the validated agent policy already bounds those
operations. Remove work, state, cache, credentials, and installation roots
only after confirming no backend resources remain.


## Event delivery

Large test output is sent in requests of at most 512 KiB, counting the complete
encoded JSON rather than raw stdout/stderr bytes. The transport also respects a
smaller configured `coordinator_max_body_bytes`. Existing stand configurations
with `event_batch_max_bytes = 1048576` remain valid: the HTTP client sends a
contiguous prefix and the durable spool keeps the remainder until acknowledged.
No manual profile change is needed after updating the Agent and server.

An endpoint body-limit refusal is HTTP 413 / `request_too_large`, correlated by
the bounded idempotency header even when the JSON cannot be read. It is distinct
from a Job time or token limit. Neither error responses nor transport diagnostics
copy private output. Individual events exceeding the request bound are refused
locally; the existing spool/archive limits and retention still apply.

## Diagnostic archives

The Agent retains an owner-private diagnostic file at
`state_root/diagnostics/attempt-<local-hash>.jsonl` for each new leased attempt.
The header contains `format: octacity-attempt-diagnostics`, `version: 1`, Job ID,
attempt number and `coverage: observed_runner_events`. Locate the Job through
its Factory Run's Build/Job history, then match that ID and attempt in the local
archive header. The hash is an internal filename; lease IDs and fencing tokens
are excluded from archived envelopes. Files stay outside disposable workspaces
and the acknowledged-event spool. They can contain private project/test output;
keep them private and never attach them to developer inputs or public Issue facts.

Each event row preserves its stream sequence, observation time and original
`kind` payload, including the embedded runner schema/command/task identities.
Known-secret redaction occurs at the existing supervised runner boundary before
this copy is written. The archive does not copy host credential files, prompt
homes or ambient Codex sessions. It cannot recover native events the runner did
not emit, provider context or hidden reasoning. This is diagnostic history, not
ATIF.

On Unix, when an updated Octa Codex plugin commits its private stderr file,
the Agent can add a `codex_stderr` row to the same Job attempt archive before
cleaning the workspace. Its `message` contains up to 64 KiB of captured stderr
before redaction and JSON encoding. Octa marks a truncated capture in the text.
The Agent checks for known credentials again after execution. Keep this row
private because stderr can include repository and protected test details. It
stays in the Agent archive and is excluded from output publication, server
event delivery and inputs to later steps. A hard termination, an unavailable
credential snapshot or a full archive can leave the row absent.

The terminal row records the acknowledged Job status. `interrupted`, an absent
terminal row, or a partial final JSONL line means incomplete capture. Read only
complete lines after a crash. `truncated: true` means the per-attempt byte limit
was reached: the file contains a contiguous prefix of the observed records.
A persistence error is logged and never changes execution, lease or delivery
semantics. The archive can be unavailable if the disk cannot accept writes.

Defaults apply to existing configuration files after upgrading the Agent:

```toml
[diagnostics]
max_attempt_bytes = 16777216 # 16 MiB including metadata
max_total_bytes = 134217728 # 128 MiB per Agent state root
max_archives = 32
```

Before creating an archive, the Agent reserves room for its maximum size and
reclaims the oldest recognized archives as needed. An existing attempt directory
protects its archive, including attempts pending startup recovery. Foreign files,
links and unrecognized headers are left untouched. If active attempts occupy
the quota, archiving is skipped with a warning rather than deleting active data.
The Agent's existing exclusive state-root ownership and one-Job worker apply.
Disk admission also reserves the configured archive allocation. Resetting or
removing the Agent state root removes these local recovery files; they are not
a permanent backup. Native trace/provenance and future qualified ATIF bundles
use the ordinary independently authorized Build artifact path separately.


## Environment preparation refusals

Before the task request is sent, a backend failure can carry a closed diagnostic
code. The Agent retains it in `execution_not_started.reason`, with measured
preparation time. Cleanup wrappers preserve the original cause. No registry
response, URL, command, credential, native stderr or protected-test source enters
this field. Raw backend detail remains in the private Agent log.

The codes are `image_not_cached`, `image_registry`, `image_integrity`,
`image_cache`, `image_preparation` and `environment_timeout`. Generic historical
`environment` and credential-check causes remain valid. Positive startup proof
is required: an absent report or a partially sent task command cannot establish
that no task ran. A preparation timeout before runner IO is available retains
`environment_timeout` and still completes the Job as `timed_out`. This also covers
the remaining deadline expiring during installation verification, before the
backend is called. The supervisor retains the positive pre-task phase for that
early `StartupTimeout`. A timeout while
writing `Start` cannot prove that the task never ran, so it does not produce
`execution_not_started` evidence. Cancellation retains its control outcome.
The Server accepts timeout preparation accounting only with the matching
`environment_timeout` event in the acknowledged no-Start stream; a timeout flag
or missing report alone is insufficient. It records the cause with the stop
receipt and returns it in Run details as optional
`execution_failure.environment_failure`. Restoring
an old receipt preserves its identity and leaves unavailable detail absent.

The top-level Agent setting `require_cached_images` defaults to `false`, retaining
ordinary Microsandbox `IfMissing` behavior. The Factory stand sets it to `true`
and provides both archive roots through `retained_image_archives`. Primary and
validation workers keep separate Microsandbox caches. Each worker checks the Job's
exact image digest, guest platform and the consistency of cached defaults and
ordered layers with the verified OCI documents. The Agent checks other aliases
with the same digest when a cache entry is unusable. A matching entry under an
earlier tag can restore the full Job reference without reading the archive.
An unreadable cache alias still allows recovery from an archive for the exact
Job digest. If there is no matching archive, the cache error remains available.
Cache admission requires the materialized image filesystem. The Agent verifies
the VMDK's paths and extent ranges without writing a comparison file. As in the
SDK, `createType` and geometry values may be bare or enclosed in a single pair
of double quotes. When the descriptor is missing or incorrect, the SDK rebuilds
it from the verified layers.

The installer qualifies the selected guest. Historical images are restored on
demand from their original `image.docker.tar` and `image.json` when a Job needs
them. If a copy cannot be read, imported or verified, the Agent tries the next
retained copy for the same repository and digest within the original Job
deadline. Cancellation and destination cache failures stop preparation.
The importer checks space on the worker's image-cache filesystem for the
archive plus the configured reserves for storage roots on that same filesystem,
using the same calculation during installation and Job preparation.
If a copy fails that check or runs out of space during extraction, the next
copy is checked with the same reserves. When all copies are rejected, any
space error takes precedence in the preparation diagnostic.
Extraction runs in a temporary cache on the destination filesystem. Preparation
uses the original Job deadline through cache lookup, extraction and publication.
The worker stops and reaps extraction before returning a cancelled or timed-out
preparation. The installer and the worker verify content and platform before
publishing the pinned image.

A missing or invalid historical image stops the affected Job during environment
preparation. When the exact Job and its OCI runtime are still available, the Run
details include the immutable image alongside the preparation failure, including
a timeout. The details require permission to read the linked Build, Job and Job events.
Old Run receipts remain valid and continue to show their available evidence.
