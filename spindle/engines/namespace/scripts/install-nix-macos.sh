# shellcheck shell=bash
# install nix on the mac
set -eo pipefail

curl --proto '=https' --tlsv1.2 -sSf -L "$TANGLED_NIX_INSTALLER" | sh -s -- install --no-confirm --prefer-upstream-nix
