#!/usr/bin/env bash
set -euo pipefail

MICROSANDBOX_VERSION=0.7.15
CONTAINERD_VERSION=2.4.1
WORKSPACE_BYTES=1073741824

fail() {
  echo "github-hosted OCI setup: $*" >&2
  exit 1
}

require_command() {
  command -v "$1" >/dev/null 2>&1 || fail "required command is missing: $1"
}

hosted_root() {
  local backend=$1
  : "${RUNNER_TEMP:?RUNNER_TEMP is required}"
  case "$backend" in
    containerd|microsandbox) printf '%s/octacity-hosted-%s\n' "$RUNNER_TEMP" "$backend" ;;
    *) fail "unsupported OCI backend: $backend" ;;
  esac
}

microsandbox_state_root() {
  local run_id=${GITHUB_RUN_ID:-local} attempt=${GITHUB_RUN_ATTEMPT:-1}
  [[ $run_id == local || $run_id =~ ^[1-9][0-9]{0,19}$ ]] \
    || fail "GITHUB_RUN_ID cannot identify a bounded Microsandbox state root"
  [[ $attempt =~ ^[1-9][0-9]{0,9}$ ]] \
    || fail "GITHUB_RUN_ATTEMPT cannot identify a bounded Microsandbox state root"
  printf '/tmp/ocm-%s-%s\n' "$run_id" "$attempt"
}

mark_microsandbox_state_root() {
  local root=$1
  printf 'microsandbox:%s:%s\n' "${GITHUB_RUN_ID:-local}" "${GITHUB_RUN_ATTEMPT:-1}" \
    >"$root/.octacity-msb-state"
  chmod 0600 "$root/.octacity-msb-state"
}

validated_microsandbox_state_root() {
  local root expected temp_real root_real marker owner mode
  expected=$(microsandbox_state_root)
  [[ -d $expected && ! -L $expected ]] || fail "Microsandbox state root is absent or symbolic: $expected"
  temp_real=$(realpath -e /tmp)
  root_real=$(realpath -e "$expected")
  [[ $(dirname "$root_real") == "$temp_real" && $(basename "$root_real") == "$(basename "$expected")" ]] \
    || fail "refusing a Microsandbox state root outside the system temporary directory: $root_real"
  owner=$(stat -c %u "$root_real")
  mode=$(stat -c %a "$root_real")
  [[ $owner == "$(id -u)" && $mode == 700 ]] \
    || fail "Microsandbox state root has unsafe ownership or permissions: $root_real"
  marker=$root_real/.octacity-msb-state
  [[ -f $marker && ! -L $marker ]] || fail "Microsandbox state root has no ownership marker: $root_real"
  [[ $(<"$marker") == "microsandbox:${GITHUB_RUN_ID:-local}:${GITHUB_RUN_ATTEMPT:-1}" ]] \
    || fail "Microsandbox state root ownership marker is invalid: $root_real"
  printf '%s\n' "$root_real"
}

mark_root() {
  local backend=$1 root=$2
  printf '%s\n' "$backend" >"$root/.octacity-hosted-oci"
  chmod 0600 "$root/.octacity-hosted-oci"
}

validated_root() {
  local backend=$1 root expected_name runner_temp_real root_real marker
  root=$(hosted_root "$backend")
  [[ -d $root && ! -L $root ]] || fail "staging root is absent or symbolic: $root"
  runner_temp_real=$(realpath -e "$RUNNER_TEMP")
  root_real=$(realpath -e "$root")
  expected_name="octacity-hosted-$backend"
  [[ $(dirname "$root_real") == "$runner_temp_real" && $(basename "$root_real") == "$expected_name" ]] \
    || fail "refusing an OCI root outside the runner temporary directory: $root_real"
  marker=$root_real/.octacity-hosted-oci
  [[ -f $marker && ! -L $marker && $(<"$marker") == "$backend" ]] \
    || fail "staging root has no valid ownership marker: $root_real"
  printf '%s\n' "$root_real"
}

write_environment() {
  : "${GITHUB_ENV:?GITHUB_ENV is required}"
  printf '%s\n' "$@" >>"$GITHUB_ENV"
}

provision_workspace() {
  local root=$1 path size label
  for path in work cache; do
    if [[ $path == work ]]; then
      size=$WORKSPACE_BYTES
    else
      size=16777216
    fi
    label="octacity-oci-$path"
    mkdir -p "$root/$path"
    sudo mount --types tmpfs --options "size=$size,nosuid,nodev" "$label" "$root/$path"
    sudo chown "$(id -u):$(id -g)" "$root/$path"
    chmod 0700 "$root/$path"
  done
}

stage_release() {
  local root=$1 version=$2 revision=$3 asset_arch runtime_platform
  repo_root=$(git rev-parse --show-toplevel 2>/dev/null) || fail "run from the OctaCity checkout"
  # shellcheck source=github-hosted-release.sh
  source "$repo_root/tools/runner/github-hosted-release.sh"
  read -r asset_arch runtime_platform < <(octacity_hosted_platform_metadata)
  octacity_stage_octa_release "$root" "$version" "$revision" "$asset_arch" "$runtime_platform"
}

wait_for_containerd() {
  local ctr=$1 socket=$2 log=$3
  for _ in {1..60}; do
    if sudo "$ctr" --address "$socket" version >/dev/null 2>&1; then
      sudo chown "$(id -u):$(id -g)" "$socket"
      "$ctr" --address "$socket" version >/dev/null 2>&1 && return 0
    fi
    sleep 1
  done
  [[ ! -f $log ]] || cat "$log" >&2
  fail "containerd did not become ready"
}

containerd_asset() {
  case "$(uname -m)" in
    x86_64) printf '%s %s\n' containerd-2.4.1-linux-amd64.tar.gz d65eda6a188aac1006848d8060099be88ba9c4bcddbfd9a23a961194710d0dd4 ;;
    aarch64|arm64) printf '%s %s\n' containerd-2.4.1-linux-arm64.tar.gz 67f9b0a81c7140aaf15fe69053e88175270fadd33aeaffc1b9017123c1f55cea ;;
    *) fail "unsupported Linux architecture: $(uname -m)" ;;
  esac
}

oci_image() {
  case "$(uname -m)" in
    x86_64) printf '%s\n' quay.io/fedora/fedora@sha256:63773f454664cd77e239f8e0b13ae7f18effe9e3d6612a325b5646eb3bda11f1 ;;
    aarch64|arm64) printf '%s\n' quay.io/fedora/fedora@sha256:83205934094144b56f645f86c42b84f81083f423b0bea9cb233f91c21bab0919 ;;
    *) fail "unsupported Linux architecture: $(uname -m)" ;;
  esac
}

setup_containerd() {
  local root=$1 socket=$root/containerd.sock namespace log=$root/containerd.log
  local asset digest archive=$root/containerd.tar.gz runtime=$root/runtime containerd ctr image
  for command in curl mountpoint python3 runc sha256sum sudo tar; do
    require_command "$command"
  done
  read -r asset digest < <(containerd_asset)
  curl --fail --location --retry 5 --retry-all-errors --connect-timeout 30 \
    --output "$archive" \
    "https://github.com/containerd/containerd/releases/download/v${CONTAINERD_VERSION}/${asset}"
  printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --strict
  mkdir -p "$runtime"
  tar --extract --gzip --file "$archive" --directory "$runtime" --no-same-owner --no-same-permissions
  containerd=$runtime/bin/containerd
  ctr=$runtime/bin/ctr
  [[ -x $containerd && -x $ctr ]] || fail "containerd release is incomplete"
  "$containerd" --version | grep -F " v${CONTAINERD_VERSION} " >/dev/null \
    || fail "unexpected containerd version"
  provision_workspace "$root"
  mkdir -p "$root/containerd-root" "$root/containerd-state" "$root/agent-state"
  namespace="octacity-${GITHUB_RUN_ID:-local}-${GITHUB_RUN_ATTEMPT:-1}"
  [[ $namespace =~ ^[A-Za-z0-9_.-]+$ ]] || fail "derived containerd namespace is invalid"
  sudo sh -c 'nohup "$1" --address "$2" --root "$3" --state "$4" >"$5" 2>&1 & echo $! >"$6"' sh \
    "$containerd" "$socket" "$root/containerd-root" "$root/containerd-state" "$log" "$root/containerd.pid"
  wait_for_containerd "$ctr" "$socket" "$log"
  "$ctr" --address "$socket" plugins list \
    | awk '$1 == "io.containerd.grpc.v1" && $2 == "transfer" && $4 == "ok" { found = 1 } END { exit !found }' \
    || fail "containerd Transfer plugin is unavailable"
  image=$(oci_image)
  write_environment \
    "OCTACITY_CONTRACT_OCTA_RELEASE_ROOT=$root/octa-release" \
    "OCTACITY_CONTRACT_WORKSPACE_BYTES=$WORKSPACE_BYTES" \
    "OCTACITY_CONTRACT_CONTAINERD_ENDPOINT=$socket" \
    "OCTACITY_CONTRACT_CONTAINERD_NAMESPACE=$namespace" \
    "OCTACITY_CONTRACT_CONTAINERD_SNAPSHOTTER=overlayfs" \
    "OCTACITY_CONTRACT_CONTAINERD_RUNTIME=io.containerd.runc.v2" \
    "OCTACITY_CONTRACT_CONTAINERD_ENVIRONMENT_IDENTITY=containerd-release-v1" \
    "OCTACITY_CONTRACT_CONTAINERD_WORK_ROOT=$root/work" \
    "OCTACITY_CONTRACT_CONTAINERD_CACHE_ROOT=$root/cache" \
    "OCTACITY_CONTRACT_CONTAINERD_STATE_ROOT=$root/agent-state" \
    "OCTACITY_CONTRACT_CONTAINERD_IMAGE=$image"
}

microsandbox_asset() {
  case "$(uname -m)" in
    x86_64) printf '%s %s\n' microsandbox-linux-x86_64.tar.gz 37ffc7bf7b2b977ab004f620f47ae4466f021a9b880c94f46f697c56cf6932b7 ;;
    aarch64|arm64) printf '%s %s\n' microsandbox-linux-aarch64.tar.gz 1ace5e63bb5793034f0e8afe7d73c6af3e4a2b05cb5b9287cb2da42520a293d5 ;;
    *) fail "unsupported Linux architecture: $(uname -m)" ;;
  esac
}

pull_microsandbox_image() {
  local executable=$1 state_root=$2 image=$3 archive=$4 attempt max_attempts=3 retry_delay_seconds=2
  for (( attempt = 1; attempt <= max_attempts; attempt++ )); do
    if docker pull "$image"; then
      break
    fi
    (( attempt < max_attempts )) || return 1
    echo "Docker image pull attempt $attempt failed; retrying" >&2
    sleep "$retry_delay_seconds"
  done
  docker image save --output "$archive" "$image"
  MSB_HOME="$state_root/microsandbox" \
    "$executable" image load --quiet --input "$archive" --tag "$image"
}

setup_microsandbox() {
  local root=$1 asset digest archive=$root/microsandbox.tar.gz runtime=$root/runtime image state_root
  for command in curl docker find mountpoint python3 sha256sum sudo tar; do
    require_command "$command"
  done
  [[ -c /dev/kvm ]] || fail "GitHub-hosted runner does not expose /dev/kvm"
  sudo chown "$(id -u):$(id -g)" /dev/kvm
  [[ -r /dev/kvm && -w /dev/kvm ]] || fail "runner user cannot access /dev/kvm"
  read -r asset digest < <(microsandbox_asset)
  curl --fail --location --retry 5 --retry-all-errors --connect-timeout 30 \
    --output "$archive" \
    "https://github.com/superradcompany/microsandbox/releases/download/v${MICROSANDBOX_VERSION}/${asset}"
  printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --strict
  state_root=$(microsandbox_state_root)
  [[ ! -e $state_root ]] || fail "Microsandbox state root already exists: $state_root"
  mkdir --mode=0700 -- "$state_root"
  mark_microsandbox_state_root "$state_root"
  mkdir -p "$runtime" "$root/work"
  tar --extract --gzip --file "$archive" --directory "$runtime" --no-same-owner --no-same-permissions
  chmod 0755 "$runtime/msb"
  "$runtime/msb" --version | grep -Fx "msb $MICROSANDBOX_VERSION" >/dev/null \
    || fail "unexpected Microsandbox version"
  "$runtime/msb" doctor
  local firmware
  firmware=$(find "$runtime" -maxdepth 1 -type f -name 'libkrunfw.so.*' -print -quit)
  [[ -n $firmware ]] || fail "Microsandbox bundle contains no libkrun firmware"
  image=$(oci_image)
  pull_microsandbox_image "$runtime/msb" "$state_root" "$image" "$root/microsandbox-image.tar"
  write_environment \
    "OCTACITY_CONTRACT_OCTA_RELEASE_ROOT=$root/octa-release" \
    "OCTACITY_CONTRACT_WORKSPACE_BYTES=$WORKSPACE_BYTES" \
    "OCTACITY_CONTRACT_MICROSANDBOX_WORK_ROOT=$root/work" \
    "OCTACITY_CONTRACT_MICROSANDBOX_STATE_ROOT=$state_root" \
    "OCTACITY_CONTRACT_MICROSANDBOX_EXECUTABLE=$runtime/msb" \
    "OCTACITY_CONTRACT_MICROSANDBOX_LIBKRUNFW=$firmware" \
    "OCTACITY_CONTRACT_MICROSANDBOX_ENVIRONMENT_IDENTITY=microsandbox-${MICROSANDBOX_VERSION}-linux-$(uname -m)" \
    "OCTACITY_CONTRACT_MICROSANDBOX_IMAGE=$image" \
    "OCTACITY_CONTRACT_MICROSANDBOX_IMAGE_ARCHIVE=$root/microsandbox-image.tar" \
    "OCTACITY_CONTRACT_MICROSANDBOX_ALLOWED_HOST=example.com" \
    "OCTACITY_CONTRACT_MICROSANDBOX_DENIED_HOST=www.cloudflare.com"
}

verify_clean() {
  local backend=$1 root
  root=$(validated_root "$backend")
  case "$backend" in
    containerd)
      local socket=$root/containerd.sock namespace=${OCTACITY_CONTRACT_CONTAINERD_NAMESPACE:-} ctr=$root/runtime/bin/ctr
      [[ -n $namespace ]] || fail "containerd namespace is unavailable"
      [[ -x $ctr ]] || fail "staged ctr executable is unavailable"
      [[ -z $("$ctr" --address "$socket" --namespace "$namespace" tasks list --quiet) ]] \
        || fail "containerd tasks remain after the contract"
      [[ -z $("$ctr" --address "$socket" --namespace "$namespace" containers list --quiet) ]] \
        || fail "containerd containers remain after the contract"
      [[ -z $("$ctr" --address "$socket" --namespace "$namespace" leases list --quiet) ]] \
        || fail "containerd leases remain after the contract"
      ;;
    microsandbox)
      [[ -d $root/work ]] || fail "Microsandbox work root is missing"
      validated_microsandbox_state_root >/dev/null
      ;;
  esac
  [[ -d $root/work && ! -L $root/work ]] || fail "$backend work root is absent or symbolic"
  [[ -z $(find "$root/work" -mindepth 1 -maxdepth 1 -print -quit) ]] \
    || fail "$backend workspaces remain after the contract"
}

cleanup() {
  local backend=$1 root pid executable containerd_executable state_root
  [[ -e $(hosted_root "$backend") ]] || return 0
  root=$(validated_root "$backend")
  if [[ -f $root/containerd.pid ]]; then
    [[ ! -L $root/containerd.pid && $(stat -c %u "$root/containerd.pid") == 0 ]] \
      || fail "containerd pid file is not root-owned"
    pid=$(sudo cat "$root/containerd.pid")
    [[ $pid =~ ^[1-9][0-9]*$ ]] || fail "invalid containerd pid file"
    containerd_executable=$(realpath -e "$root/runtime/bin/containerd")
    executable=$(sudo readlink -f "/proc/$pid/exe" 2>/dev/null || true)
    [[ -z $executable || $executable == "$containerd_executable" ]] \
      || fail "pid file does not identify the staged containerd process"
    sudo kill "$pid" 2>/dev/null || true
    for _ in {1..30}; do
      sudo kill -0 "$pid" 2>/dev/null || break
      sleep 1
    done
    sudo kill -KILL "$pid" 2>/dev/null || true
  fi
  if mountpoint --quiet "$root/work"; then
    sudo umount "$root/work"
  fi
  if mountpoint --quiet "$root/cache"; then
    sudo umount "$root/cache"
  fi
  if [[ $backend == microsandbox ]]; then
    state_root=$(microsandbox_state_root)
    if [[ -e $state_root ]]; then
      state_root=$(validated_microsandbox_state_root)
      rm --recursive --force --one-file-system -- "$state_root"
    fi
  fi
  [[ ! -e $root ]] || sudo rm -rf -- "$root"
}

setup() {
  local backend=$1 version=$2 revision=$3 root
  [[ $(uname -s) == Linux ]] || fail "hosted OCI setup requires Linux"
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || fail "a valid Octa version is required"
  [[ $revision =~ ^[0-9a-f]{40}$ ]] || fail "a valid Octa revision is required"
  root=$(hosted_root "$backend")
  [[ ! -e $root ]] || fail "staging root already exists: $root"
  mkdir -p "$root"
  mark_root "$backend" "$root"
  stage_release "$root" "$version" "$revision"
  case "$backend" in
    containerd) setup_containerd "$root" ;;
    microsandbox) setup_microsandbox "$root" ;;
  esac
}

case "${1:-}" in
  setup)
    shift
    setup "$@"
    ;;
  verify-clean)
    shift
    verify_clean "$@"
    ;;
  cleanup)
    shift
    cleanup "$@"
    ;;
  *)
    echo "usage: $0 setup BACKEND OCTA_VERSION OCTA_REVISION | verify-clean BACKEND | cleanup BACKEND" >&2
    exit 2
    ;;
esac
