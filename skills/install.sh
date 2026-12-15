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
# Existing skill paths are left in place. Use the CLI to update a copy.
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
      sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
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

shared=false
for agent in $agents; do
  case $agent in
    codex | agents)
      if $shared; then continue; fi
      shared=true
      ;;
  esac
  target=$(directory "$agent")/dukcut
  if [ -e "$target" ] || [ -L "$target" ]; then
    echo "$agent: $target already exists, left in place"
    continue
  fi
  parent=$(dirname "$target")
  mkdir -p "$parent"
  (
    # Use the same advisory lock as the CLI, including on macOS without flock(1).
    if command -v flock >/dev/null 2>&1; then
      flock 9
    else
      perl -e 'flock(STDIN, 2) or die "cannot lock skill installation: $!"' <&9
    fi
    if [ -e "$target" ] || [ -L "$target" ]; then
      echo "$agent: $target already exists, left in place"
      exit 0
    fi
    if $link; then
      ln -s "$source_dir" "$parent"
    else
      if command -v sha256sum >/dev/null 2>&1; then
        digest=$(sha256sum < "$source_dir/SKILL.md")
      else
        digest=$(shasum -a 256 < "$source_dir/SKILL.md")
      fi
      mkdir "$target"
      cp -R "$source_dir/." "$target"
      printf '%s\n' "${digest%% *}" > "$target/.dukcut-skill.sha256"
    fi
    echo "$agent: $target"
  ) 9>> "$parent/.dukcut-install.lock"
done

command -v dukcut >/dev/null 2>&1 ||
  echo "note: dukcut is not on your PATH yet; the skill needs it (see the README's Install section)" >&2
