#!/bin/sh
# Finite model peer for the manually authored acceptance test, never a resolver.
set -eu
if [ "$#" = 1 ] && [ "$1" = --version ]; then
  printf '%s\n' 'codex-cli 0.161.0'
  exit 0
fi
fail() { printf '%s\n' 'manual model fixture rejected its input contract' >&2; exit 64; }
source_root=/workspace/source
# Direct fixture tests supply their own projection. The pinned CLI uses the guest path.
case "${1:-}" in
  --fixture-source-root=/*)
    source_root=${1#--fixture-source-root=}
    [ -d "$source_root" ] || fail
    shift
    ;;
esac
[ "$#" -ge 7 ] || fail
[ "$5" = --model=finite-model ] || fail
if [ "$1" = --ask-for-approval=never ]; then
  [ "$2" = exec ] && [ "$3" = --json ] && [ "$4" = --sandbox=workspace-write ] || fail
else
  [ "$1" = exec ] && [ "$2" = --json ] && [ "$3" = --sandbox=workspace-write ] \
    && [ "$4" = --ask-for-approval=never ] || fail
fi
case "$6" in --output-schema=*) schema=${6#--output-schema=} ;; *) fail ;; esac
[ -f "$schema" ] && [ ! -L "$schema" ] || fail
shift 6
if [ "$1" = --ignore-user-config ]; then
  [ "$#" -ge 3 ] && [ "$2" = '--config=mcp_servers={}' ] || fail
  shift 2
fi
case "$1" in
  --cd=*)
    # Match the pinned plugin's explicit workspace contract, not arbitrary CLI options.
    workspace=$(pwd -P)
    [ "$#" = 3 ] && [ "$1" = "--cd=$workspace/scratch" ] \
      && [ "$2" = "--add-dir=$workspace/output" ] || fail
    for directory in "$workspace/scratch" "$workspace/output"; do
      [ -d "$directory" ] && [ ! -L "$directory" ] || fail
    done
    cd "$workspace/scratch"
    shift 2
    ;;
esac
[ "$#" = 1 ] && [ "$1" = - ] || fail
prompt=$(head -c 1048577)
[ "$(printf %s "$prompt" | wc -c)" -le 1048576 ] || fail
contains() { printf %s "$prompt" | grep -Fq -- "$1"; }
if contains 'bulletin-request-canary'; then
  contains 'bulletin-criteria-canary' || fail
  for forbidden in compose-unselected-canary translate-unselected-canary bulletin-private-investigation-canary bulletin-unselected-project-canary later-document-canary; do
    ! contains "$forbidden" || fail
  done
  selected_file=
  if contains 'Read only repository A.'; then
    ! contains 'Read only repository B.' && grep -Fq '"translation"' "$schema" || fail
    selected_file=$source_root/README.md
    expected_code='code-guide-canary: console owns the operator interface'
  elif contains 'Read only repository B.'; then
    grep -Fq '"approved"' "$schema" || fail
    selected_file=$source_root/README.md
    expected_code='repository-b-canary: approved translation rules'
  fi
  if [ -n "$selected_file" ]; then
    [ -f "$selected_file" ] && [ ! -L "$selected_file" ] && [ ! -w "$selected_file" ] || fail
    grep -Fq "$expected_code" "$selected_file" || fail
  fi
  for path in "$source_root"/* "$source_root"/.[!.]* "$source_root"/..?*; do
    [ -n "$selected_file" ] && [ "$path" = "$selected_file" ] && continue
    [ ! -e "$path" ] && [ ! -L "$path" ] || fail
  done
  if grep -Fq '"caption"' "$schema"; then
    contains 'Compose a bulletin.' && contains 'style-guide-canary' || fail
    ! contains 'glossary-canary' && ! contains 'checklist-canary' || fail
    result='{"caption":"selected-caption","private_note":"compose-unselected-canary"}'
  elif grep -Fq '"translation"' "$schema"; then
    contains 'Translate the accepted caption.' && contains 'glossary-canary' && contains 'selected-caption' || fail
    ! contains 'style-guide-canary' && ! contains 'checklist-canary' || fail
    result='{"translation":"selected-translation","private_note":"translate-unselected-canary"}'
  elif grep -Fq '"approved"' "$schema"; then
    contains 'Audit the accepted translation.' && contains 'checklist-canary' && contains 'selected-translation' || fail
    ! contains 'style-guide-canary' && ! contains 'glossary-canary' || fail
    result='{"approved":true}'
  else
    fail
  fi
  printf '%s\n' '{"type":"turn.started"}' '{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"bulletin-private-investigation-canary"}}'
  # Test-only guest probe, retained by the ordinary private trace Artifact owner.
  # This inspects actual protected inputs; it is not a model claim or an evidence grant.
  if [ -f /octacity/protected/role-execution-package.json ]; then
    package=$(head -c 1048577 /octacity/protected/role-execution-package.json)
    node=$(head -c 1048577 /octacity/protected/task-envelope.json)
    [ "$(printf %s "$package" | wc -c)" -le 1048576 ] && [ "$(printf %s "$node" | wc -c)" -le 1048576 ] || fail
    printf '{"type":"item.completed","item":{"id":"input-receipt","type":"agent_message","text":"finite guest input probe","input_receipt":%s,"node_receipt":%s}}\n' "$package" "$node"
  fi
  printf '{"type":"turn.completed","result":%s,"thread_id":"manual-thread","turn_id":"manual-turn","usage":{"input_tokens":3,"cached_input_tokens":0,"output_tokens":5}}\n' "$result"
  exit 0
fi
contains 'ticket-request-canary' && contains 'process-criteria-canary' || fail
! contains 'first-private-investigation-canary' || fail
# Source access is explicit per assignment. The first worker has no checkout;
# the second can read exactly the selected, immutable code guide and no Git metadata.
if contains 'Read the selected code guide.'; then
  selected_file=$source_root/README.md
  grep -Fq '"component"' "$schema" || fail
  [ -f "$selected_file" ] && [ ! -L "$selected_file" ] || fail
  grep -Fq 'code-guide-canary: console owns the operator interface' "$selected_file" || fail
  [ ! -w "$selected_file" ] || fail
  for path in "$source_root"/* "$source_root"/.[!.]* "$source_root"/..?*; do
    [ "$path" = "$selected_file" ] || { [ ! -e "$path" ] && [ ! -L "$path" ]; } || fail
  done
else
  for path in "$source_root"/* "$source_root"/.[!.]* "$source_root"/..?*; do
    [ ! -e "$path" ] && [ ! -L "$path" ] || fail
  done
fi
printf '%s\n' '{"type":"turn.started"}'
if grep -Fq '"eligible"' "$schema"; then
  contains 'Assess Project fit.' && contains 'project-goals-canary' || fail
  ! contains 'component-guide-canary' && ! contains 'priority-guide-canary' || fail
  result='{"eligible":true,"summary":"eligible-public-summary","duplicate_search":"not_requested"}'
  printf '%s\n' '{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"first-private-investigation-canary"}}'
elif grep -Fq '"component"' "$schema"; then
  contains 'Classify only the accepted eligible ticket' && contains 'eligible-public-summary' || fail
  contains 'component-guide-canary' && contains 'priority-guide-canary' || fail
  ! contains 'project-goals-canary' && ! contains 'duplicate_search' || fail
  result='{"component":"console","priority":"normal"}'
else
  fail
fi
printf '{"type":"turn.completed","result":%s,"thread_id":"manual-thread","turn_id":"manual-turn","usage":{"input_tokens":3,"cached_input_tokens":0,"output_tokens":5}}\n' "$result"
