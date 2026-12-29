#!/bin/bash
# mine: keeps target/ small in every checkout of this repo. launchd runs it every 6 hours (prune.sh --install),
# so it works however a build was started. `prune.sh -n` only prints what it would delete.
# - Incremental caches: the newest 8 GB per checkout stay (PRUNE_GB). They were 45 GB of a 84 GB target.
# - Build outputs: the 6 newest per crate always stay (a crate needs several at once; keeping 2 made every build
#   start over), older ones go after 2 days.
set -euo pipefail
shopt -s nullglob
here="$(cd "$(dirname "$0")/../.." && pwd)"
if [[ "${1:-}" == --install ]]; then
  # The main checkout's copy: a worktree can go away.
  main="$(git -C "$here" worktree list --porcelain | sed -n '1s/^worktree //p')"
  plist="$HOME/Library/LaunchAgents/com.kel.ardia-prune.plist"
  cat > "$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>com.kel.ardia-prune</string>
<key>ProgramArguments</key><array><string>/bin/bash</string><string>$main/scripts/mine/prune.sh</string></array>
<key>StartInterval</key><integer>21600</integer>
<key>RunAtLoad</key><true/>
<key>ProcessType</key><string>Background</string>
<key>StandardOutPath</key><string>$main/target/prune.log</string>
<key>StandardErrorPath</key><string>$main/target/prune.log</string>
</dict></plist>
PLIST
  launchctl bootout "gui/$(id -u)/com.kel.ardia-prune" 2>/dev/null || true
  launchctl bootstrap "gui/$(id -u)" "$plist"
  echo "Runs every 6 hours: $plist"
  exit
fi
dry=false; [[ "${1:-}" == -n ]] && dry=true
trap 'code=$?; (( code == 0 )) || echo "$(date "+%F %T") stopped early, code $code"' EXIT
building() { pgrep -x 'cargo|rustc' >/dev/null; }
if ! $dry && building; then echo "$(date '+%F %T') a build is running; skipped"; exit; fi
cap_kb=$(( ${PRUNE_GB:-8} * 1024 * 1024 ))
old=$(( $(date +%s) - 2 * 86400 ))
newest() { find "$1" -type f -print0 2>/dev/null | xargs -0 stat -f %m 2>/dev/null | sort -n | tail -1 || true; }
drop() { if $dry; then du -sk "$1" | awk -v p="$1" '{print $1"\t"p}'; elif ! building; then rm -rf "$1"; fi; }  # a build may have started meanwhile
git -C "$here" worktree list --porcelain | sed -n 's/^worktree //p' | while read -r tree; do
  [[ -d $tree/target ]] || continue
  for crate in "$tree"/target/{debug,release}/build/*/; do
    dirs=("$crate"*/)
    (( ${#dirs[@]} > 6 )) || continue
    for hash in "${dirs[@]}"; do at=$(newest "$hash"); echo "${at:-0} $hash"; done |
      sort -rn | tail -n +7 | while read -r at hash; do (( at > old )) || drop "${hash%/}"; done
  done
  caches=("$tree"/target/{debug,release}/incremental/*/)
  (( ${#caches[@]} )) || continue
  { stat -f '%m %N' "${caches[@]}" 2>/dev/null || true; } | sort -rn | cut -d' ' -f2- | tr '\n' '\0' | { xargs -0 du -sk 2>/dev/null || true; } |
    awk -F'\t' -v cap="$cap_kb" '{sum += $1} sum > cap {print $2}' | while read -r dir; do drop "${dir%/}"; done
done
$dry || echo "$(date '+%F %T') pruned; free: $(df -h "$here" | awk 'END {print $4}')"
