#!/bin/sh
set -eu

server=/usr/local/bin/octacity-server
if [ "$(id -u)" -ne 0 ]; then
  exec "$server" "$@"
fi

# Compose file-backed secrets retain host-side ownership. Copy only the fixed
# server allowlist into an ephemeral directory before dropping privileges.
target=/run/octacity-secrets
mkdir -p "$target"
chmod 0700 "$target"
for name in \
  postgres-url \
  object-access-key \
  object-secret-key \
  signing-key \
  agent-enrollment-key \
  cache-credential-key
do
  source=/run/secrets/$name
  if [ ! -f "$source" ] || [ -L "$source" ]; then
    echo "required server secret is not a regular file: $name" >&2
    exit 1
  fi
  destination=$target/$name
  cp "$source" "$destination"
  chmod 0600 "$destination"
  chown octacity:octacity "$destination"
done
# Factory is opt-in. Its installed profile crosses the private input boundary;
# separately installed connector files below use fixed names and size bounds.
profile=/run/secrets/factory-profiles.json
if [ -e "$profile" ] || [ -L "$profile" ]; then
  if [ ! -f "$profile" ] || [ -L "$profile" ]; then
    echo "Factory profile catalog is not a regular file" >&2
    exit 1
  fi
  destination=$target/factory-profiles.json
  head -c 4194305 "$profile" > "$destination"
  if [ "$(wc -c < "$destination")" -gt 4194304 ]; then
    echo "Factory profile catalog exceeds its bound" >&2
    exit 1
  fi
  chmod 0600 "$destination"
  chown octacity:octacity "$destination"
fi
bundle=/run/octacity-factory-connectors
copy_factory_private_inputs() (
  if [ ! -e "$bundle/$2" ] && [ ! -L "$bundle/$2" ]; then
    return
  fi
  if [ ! -d "$bundle" ] || [ -L "$bundle" ]; then
    echo "Factory connector bundle is invalid" >&2
    exit 1
  fi
  count=0
  for source in "$bundle"/"$1"*; do
    name=${source##*/}
    case "$name" in
      factory-signal-connectors.json|factory-issue-mcp-readers.json|factory-signal-[0-9][0-9][0-9][0-9]-configuration) limit=4194304 ;;
      factory-signal-[0-9][0-9][0-9][0-9]-credential|factory-issue-mcp-[0-9][0-9][0-9][0-9]-credential) limit=65536 ;;
      *) echo "Factory connector bundle is invalid" >&2; exit 1 ;;
    esac
    count=$((count + 1))
    if [ "$count" -gt 129 ] || [ ! -f "$source" ] || [ -L "$source" ]; then
      echo "Factory connector bundle is invalid" >&2
      exit 1
    fi
    destination=$target/$name
    head -c "$((limit + 1))" "$source" > "$destination"
    if [ "$(wc -c < "$destination")" -gt "$limit" ]; then
      echo "Factory connector input exceeds its bound" >&2
      exit 1
    fi
    chmod 0600 "$destination"
    chown octacity:octacity "$destination"
  done
)
copy_factory_private_inputs factory-signal- factory-signal-connectors.json
copy_factory_private_inputs factory-issue-mcp- factory-issue-mcp-readers.json
copy_factory_directory() {
  [ "$3" -le 4 ] || { echo "Factory executable installation is invalid" >&2; exit 1; }
  mkdir -p "$2"
  chmod 0700 "$2"
  chown octacity:octacity "$2"
  for source in "$1"/* "$1"/.[!.]* "$1"/..?*; do
    [ -e "$source" ] || [ -L "$source" ] || continue
    name=${source##*/}
    case "$name" in
      .|..|-*|*[!A-Za-z0-9_.-]*) echo "Factory executable installation is invalid" >&2; exit 1 ;;
    esac
    delivery_count=$((delivery_count + 1))
    if [ "$delivery_count" -gt 1024 ] || [ "${#name}" -gt 128 ] || [ -L "$source" ]; then
      echo "Factory executable installation is invalid" >&2; exit 1
    fi
    if [ -d "$source" ]; then
      copy_factory_directory "$source" "$2/$name" "$(( $3 + 1 ))"
    elif [ -f "$source" ]; then
      mode=0600
      limit=4194304
      if [ -x "$source" ]; then mode=0700; limit=268435456; fi
      destination=$2/$name
      head -c "$((limit + 1))" "$source" > "$destination"
      bytes=$(wc -c < "$destination")
      delivery_bytes=$((delivery_bytes + bytes))
      if [ "$bytes" -gt "$limit" ] || [ "$delivery_bytes" -gt 536870912 ]; then
        echo "Factory executable installation exceeds its bound" >&2; exit 1
      fi
      chmod "$mode" "$destination"
      chown octacity:octacity "$destination"
    else
      echo "Factory executable installation is invalid" >&2; exit 1
    fi
  done
}
for installation in delivery runtime; do
  source=$bundle/factory-$installation
  if [ -e "$source" ] || [ -L "$source" ]; then
    if [ ! -d "$source" ] || [ -L "$source" ]; then
      echo "Factory executable installation is invalid" >&2; exit 1
    fi
    delivery_count=0
    delivery_bytes=0
    copy_factory_directory "$source" "/run/octacity-$installation" 0
  fi
done

integration_bundle=/run/octacity-integration-installation
if [ -e "$integration_bundle" ] || [ -L "$integration_bundle" ]; then
  [ -d "$integration_bundle" ] && [ ! -L "$integration_bundle" ] || { echo "integration installation is invalid" >&2; exit 1; }
  key_file=$integration_bundle/installation-key
  [ -f "$key_file" ] && [ ! -L "$key_file" ] || { echo "integration installation is invalid" >&2; exit 1; }
  key=$(head -c 66 "$key_file")
  case "$key" in ''|*[!a-f0-9]*) echo "integration installation is invalid" >&2; exit 1 ;; esac
  [ "${#key}" -eq 64 ] || { echo "integration installation is invalid" >&2; exit 1; }
  integration_root=/var/lib/octacity-integrations/$key
  provider=$integration_root/adapters/github
  for directory in /var/lib/octacity-integrations "$integration_root" "$integration_root/adapters" "$provider" "$provider/credentials"; do
    [ ! -L "$directory" ] || { echo "integration directory is invalid" >&2; exit 1; }
    mkdir -p "$directory"
    chmod 0700 "$directory"
    chown octacity:octacity "$directory"
  done
  install_integration_file() {
    [ -f "$1" ] && [ ! -L "$1" ] || { echo "integration file is invalid" >&2; exit 1; }
    if [ -e "$2" ] || [ -L "$2" ]; then
      [ -f "$2" ] && [ ! -L "$2" ] && cmp -s "$1" "$2" || { echo "immutable integration installation differs" >&2; exit 1; }
    else
      head -c "$(( $3 + 1 ))" "$1" > "$2"
      [ "$(wc -c < "$2")" -le "$3" ] || { echo "integration file exceeds its bound" >&2; exit 1; }
      chmod "$4" "$2"
      chown octacity:octacity "$2"
    fi
  }
  install_integration_file "$integration_bundle/catalog.json" "$integration_root/catalog.json" 4194304 0600
  install_integration_file "$integration_bundle/adapter.toml" "$provider/adapter.toml" 1048576 0600
  install_integration_file "$integration_bundle/github-work.toml" "$provider/github-work.toml" 65536 0600
  if [ -e "$integration_bundle/source-profiles.json" ] || [ -L "$integration_bundle/source-profiles.json" ]; then
    install_integration_file "$integration_bundle/source-profiles.json" "$integration_root/source-profiles.json" 4194304 0600
    for directory in selections mappings; do
      configurations=$integration_bundle/$directory
      [ -d "$configurations" ] && [ ! -L "$configurations" ] || { echo "Source configurations are invalid" >&2; exit 1; }
      [ ! -L "$provider/$directory" ] || { echo "Source configurations are invalid" >&2; exit 1; }
      mkdir -p "$provider/$directory"
      chmod 0700 "$provider/$directory"
      chown octacity:octacity "$provider/$directory"
      configuration_count=0
      for configuration in "$configurations"/*.json; do
        [ -e "$configuration" ] || [ -L "$configuration" ] || continue
        name=${configuration##*/}
        key_name=${name%.json}
        case "$key_name" in ''|*[!a-f0-9]*) echo "Source configuration name is invalid" >&2; exit 1 ;; esac
        configuration_count=$((configuration_count + 1))
        [ "${#key_name}" -eq 64 ] && [ "$configuration_count" -le 128 ] || { echo "Source configurations exceed their bounds" >&2; exit 1; }
        install_integration_file "$configuration" "$provider/$directory/$name" 65536 0600
      done
    done
  fi
  # Retained integrations keep their exact installed provider across image updates.
  # The declared manifest remains authoritative; changed installed bytes fail closed.
  executable_digest=$(sed -n 's/^executable_sha256 = "\([a-f0-9]*\)"$/\1/p' "$provider/adapter.toml")
  case "$executable_digest" in ''|*[!a-f0-9]*) echo "integration executable identity is invalid" >&2; exit 1 ;; esac
  [ "${#executable_digest}" -eq 64 ] || { echo "integration executable identity is invalid" >&2; exit 1; }
  executable=$provider/plugin
  packaged=/usr/local/bin/octacity-github
  integration_executable_matches() {
    [ -f "$1" ] && [ ! -L "$1" ] &&
      [ "$(sha256sum "$1" | cut -d ' ' -f 1)" = "$executable_digest" ]
  }
  restore_integration_executable() (
    replace_packaged=false
    if [ -e "$executable" ] || [ -L "$executable" ]; then
      # Older entrypoints could leave the current image's binary on a failed install.
      if [ ! -f "$executable" ] || [ -L "$executable" ] || ! cmp -s "$executable" "$packaged"; then
        echo "installed integration executable differs from required SHA-256 $executable_digest" >&2
        exit 1
      fi
      replace_packaged=true
    fi
    # Delivery's validated read-only bundle has already been copied into this tmpfs.
    for candidate in "$packaged" \
      "/run/octacity-delivery/$executable_digest/github/octacity-github" \
      /run/octacity-delivery/github/octacity-github; do
      integration_executable_matches "$candidate" || continue
      staging=$(mktemp -d "$provider/.plugin-restore.XXXXXXXX")
      trap 'rm -f -- "$staging/plugin"; rmdir -- "$staging"' EXIT
      install_integration_file "$candidate" "$staging/plugin" 268435456 0700
      if ! integration_executable_matches "$staging/plugin"; then
        echo "GitHub integration executable changed during restoration: $executable_digest" >&2
        exit 1
      fi
      if [ "$replace_packaged" = true ]; then
        [ -f "$executable" ] && [ ! -L "$executable" ] && cmp -s "$executable" "$packaged" || {
          echo "installed integration executable changed during restoration" >&2; exit 1;
        }
        mv -T -- "$staging/plugin" "$executable"
      else
        ln -T -- "$staging/plugin" "$executable"
      fi
      return
    done
    echo "GitHub integration executable SHA-256 $executable_digest is unavailable in the server image and retained Delivery archive" >&2
    exit 1
  )
  if ! integration_executable_matches "$executable"; then
    restore_integration_executable
  fi
  install_integration_file "$integration_bundle/server.toml" "$target/integration-server.toml" 65536 0600
  [ ! -L /run/octacity-management ] || { echo "management channel is invalid" >&2; exit 1; }
  mkdir -p /run/octacity-management
  chmod 0711 /run/octacity-management
  chown octacity:octacity /run/octacity-management
fi
chown octacity:octacity "$target"

exec su -s /bin/sh -- octacity -c 'exec "$0" "$@"' "$server" "$@"
