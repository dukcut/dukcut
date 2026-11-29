#!/bin/sh
# Installs the dukcut skill of this checkout where coding agents look for
# skills. `dukcut skills install` installs the one built into dukcut; this is
# for working on the skill, with --link.
#
#   skills/install.sh                    for every agent, for your user
#   skills/install.sh claude codex       only for those agents
#   skills/install.sh --project          into the current directory's project
#   skills/install.sh --link             link to this checkout instead of copying
#
# Agents: claude (Claude Code), codex (Codex CLI), opencode (OpenCode),
# agents (the shared .agents/skills directory several agents read).
set -eu

source_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)/dukcut
scope=user
link=false
agents=

for argument in "$@"; do
  case $argument in
    --project) scope=project ;;
    --link) link=true ;;
    claude | codex | opencode | agents) agents="$agents $argument" ;;
    -h | --help)
      sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "unknown argument: $argument (try --help)" >&2
      exit 2
      ;;
  esac
done
[ -n "$agents" ] || agents="claude codex opencode"

# Where an agent reads skills from, for the chosen scope.
directory() {
  case $scope:$1 in
    user:claude) echo "$HOME/.claude/skills" ;;
    user:codex | user:agents) echo "$HOME/.agents/skills" ;;
    user:opencode) echo "${XDG_CONFIG_HOME:-$HOME/.config}/opencode/skills" ;;
    project:claude) echo ".claude/skills" ;;
    project:codex | project:agents) echo ".agents/skills" ;;
    project:opencode) echo ".opencode/skills" ;;
  esac
}

for agent in $agents; do
  target=$(directory "$agent")/dukcut
  mkdir -p "$(dirname "$target")"
  rm -rf "$target"
  if $link; then
    ln -s "$source_dir" "$target"
  else
    cp -R "$source_dir" "$target"
  fi
  echo "$agent: $target"
done

command -v dukcut >/dev/null 2>&1 ||
  echo "note: dukcut is not on your PATH yet; the skill needs it (see the README's Install section)" >&2
