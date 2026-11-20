# shellcheck shell=bash
# install nix in the container as root, unless the image has it
set -eo pipefail

if [ -x /nix/var/nix/profiles/default/bin/nix ] || command -v nix >/dev/null; then
  echo "Nix is already installed."
else
  # the container has no init, so nix runs without a daemon
  curl --proto '=https' --tlsv1.2 -sSf -L "$TANGLED_NIX_INSTALLER" | sh -s -- install linux --init none --no-confirm --prefer-upstream-nix
fi

# there is no daemon and no sandbox in the container, and the step user builds directly
mkdir -p /etc/nix
printf 'experimental-features = nix-command flakes\nsandbox = false\nbuild-users-group =\n' > /etc/nix/nix.conf

# the installer runs as root, but steps use nix as the step user
if [ -n "$(find /nix ! -user "$TANGLED_UID" -print -quit)" ]; then
  chown -R "$TANGLED_UID:$TANGLED_UID" /nix
fi
