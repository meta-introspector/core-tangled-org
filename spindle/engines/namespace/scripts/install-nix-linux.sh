# shellcheck shell=bash
# install nix in the job container as root, unless the image or the cache volume has it
set -eo pipefail

if [ -x /nix/var/nix/profiles/default/bin/nix ] || command -v nix >/dev/null; then
  echo "Nix is already installed, or on the cache volume from an earlier run."
else
  # the container has no init, so nix runs without a daemon
  curl --proto '=https' --tlsv1.2 -sSf -L "$TANGLED_NIX_INSTALLER" | sh -s -- install linux --init none --no-confirm --prefer-upstream-nix
fi

# /etc is not on the cache volume, so write the config on every run
# there is no daemon and no sandbox in the container, and the step user builds directly
mkdir -p /etc/nix /nix/var/tangled/xdg-cache "$TANGLED_HOME/.cache"
printf 'experimental-features = nix-command flakes\nsandbox = false\nbuild-users-group =\n' > /etc/nix/nix.conf

# keep the evaluation and fetch caches of nix on the same volume as the store
ln -sfn /nix/var/tangled/xdg-cache "$TANGLED_HOME/.cache/nix"

# the installer runs as root, but steps use nix as the step user
# find stops at the first file that is not the user's, so a store from an earlier run costs little
if [ -n "$(find /nix "$TANGLED_HOME/.cache" ! -user "$TANGLED_UID" -print -quit)" ]; then
  chown -R "$TANGLED_UID:$TANGLED_UID" /nix "$TANGLED_HOME/.cache"
fi
