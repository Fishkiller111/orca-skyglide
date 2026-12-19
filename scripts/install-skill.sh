#!/usr/bin/env bash
set -euo pipefail

# Orca SkyGlide Universal Skill & CLI Installer
# Symlinks <repo>/skills/skyglide -> ~/.agents/skills/skyglide
# and optionally ~/Library/Caches/orca-skyglide/bin/skyglide-daemon -> ~/.local/bin/skyglide

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
SKILL_SRC="${REPO_ROOT}/skills/skyglide"
SKILLS_DIR="${SKYGLIDE_SKILLS_DIR:-${HOME}/.agents/skills}"
BIN_DIR="${SKYGLIDE_BIN_DIR:-${HOME}/.local/bin}"
DAEMON_BIN="${SKYGLIDE_DAEMON_BIN:-${HOME}/Library/Caches/orca-skyglide/bin/skyglide-daemon}"

ACTION="install"

usage() {
  cat <<EOF
Usage: $(basename "$0") [--install | --status | --uninstall] [--skills-dir <dir>] [--bin-dir <dir>]

Options:
  --install           Symlink skills/skyglide into \$SKYGLIDE_SKILLS_DIR (default: ~/.agents/skills/skyglide)
  --status            Print current installation status of the skill and CLI shim
  --uninstall         Remove the skyglide skill symlink (and CLI shim symlink if managed)
  --skills-dir <dir>  Override destination skills directory
  --bin-dir <dir>     Override destination CLI shim directory (default: ~/.local/bin)
  -h, --help          Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --install)
      ACTION="install"
      shift
      ;;
    --status)
      ACTION="status"
      shift
      ;;
    --uninstall)
      ACTION="uninstall"
      shift
      ;;
    --skills-dir)
      [[ $# -ge 2 ]] || { echo "error: --skills-dir requires a value" >&2; exit 2; }
      SKILLS_DIR="$2"
      shift 2
      ;;
    --bin-dir)
      [[ $# -ge 2 ]] || { echo "error: --bin-dir requires a value" >&2; exit 2; }
      BIN_DIR="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
done

SKILL_LINK="${SKILLS_DIR}/skyglide"
CLI_LINK="${BIN_DIR}/skyglide"

is_managed_cli_link() {
  [[ -L "${CLI_LINK}" ]] || return 1
  local target
  target="$(readlink "${CLI_LINK}" || true)"
  [[ "${target}" == *"skyglide-daemon" ]]
}

print_status() {
  local skill_state="not_installed"
  if [[ -L "${SKILL_LINK}" ]]; then
    local target
    target="$(readlink "${SKILL_LINK}")"
    if [[ -f "${SKILL_LINK}/SKILL.md" ]]; then
      skill_state="installed (${SKILL_LINK} -> ${target})"
    else
      skill_state="broken_symlink (${SKILL_LINK} -> ${target})"
    fi
  elif [[ -e "${SKILL_LINK}" ]]; then
    skill_state="conflict (existing non-symlink at ${SKILL_LINK})"
  fi

  local cli_state="not_installed"
  if [[ -L "${CLI_LINK}" ]]; then
    local target
    target="$(readlink "${CLI_LINK}")"
    if [[ -x "${CLI_LINK}" ]]; then
      cli_state="installed (${CLI_LINK} -> ${target})"
    else
      cli_state="broken_symlink (${CLI_LINK} -> ${target})"
    fi
  elif [[ -e "${CLI_LINK}" ]]; then
    cli_state="existing_non_symlink (${CLI_LINK})"
  fi

  echo "skill:  ${skill_state}"
  echo "source: ${SKILL_SRC}"
  echo "cli:    ${cli_state}"
}

do_install() {
  if [[ ! -f "${SKILL_SRC}/SKILL.md" ]]; then
    echo "error: skill source not found at ${SKILL_SRC}/SKILL.md" >&2
    exit 1
  fi

  mkdir -p "${SKILLS_DIR}"

  if [[ -L "${SKILL_LINK}" ]]; then
    local existing_target
    existing_target="$(readlink "${SKILL_LINK}")"
    if [[ "${existing_target}" != "${SKILL_SRC}" ]]; then
      ln -sfn "${SKILL_SRC}" "${SKILL_LINK}"
    fi
  elif [[ -e "${SKILL_LINK}" ]]; then
    echo "error: refusing to overwrite existing non-symlink directory/file at ${SKILL_LINK}" >&2
    echo "Back up or move ${SKILL_LINK} manually, then re-run --install." >&2
    exit 1
  else
    ln -s "${SKILL_SRC}" "${SKILL_LINK}"
  fi

  echo "Installed /skyglide skill: ${SKILL_LINK} -> ${SKILL_SRC}"

  # Optional CLI shim into ~/.local/bin/skyglide if daemon binary exists and bin dir is writable
  if [[ -x "${DAEMON_BIN}" ]]; then
    if mkdir -p "${BIN_DIR}" 2>/dev/null && [[ -w "${BIN_DIR}" ]]; then
      if [[ -L "${CLI_LINK}" ]]; then
        if is_managed_cli_link; then
          ln -sfn "${DAEMON_BIN}" "${CLI_LINK}"
          echo "Updated skyglide CLI shim: ${CLI_LINK} -> ${DAEMON_BIN}"
        else
          echo "Skipped CLI shim: ${CLI_LINK} points to another binary ($(readlink "${CLI_LINK}"))"
        fi
      elif [[ ! -e "${CLI_LINK}" ]]; then
        ln -s "${DAEMON_BIN}" "${CLI_LINK}"
        echo "Installed skyglide CLI shim: ${CLI_LINK} -> ${DAEMON_BIN}"
      else
        echo "Skipped CLI shim: existing non-symlink file at ${CLI_LINK}"
      fi
    fi
  fi
}

do_uninstall() {
  if [[ -L "${SKILL_LINK}" ]]; then
    rm -f "${SKILL_LINK}"
    echo "Removed /skyglide skill symlink: ${SKILL_LINK}"
  elif [[ -e "${SKILL_LINK}" ]]; then
    echo "error: refusing to remove non-symlink path at ${SKILL_LINK}" >&2
    exit 1
  else
    echo "/skyglide skill is not installed at ${SKILL_LINK}"
  fi

  if is_managed_cli_link; then
    rm -f "${CLI_LINK}"
    echo "Removed skyglide CLI shim symlink: ${CLI_LINK}"
  fi
}

case "${ACTION}" in
  install) do_install ;;
  status) print_status ;;
  uninstall) do_uninstall ;;
esac
