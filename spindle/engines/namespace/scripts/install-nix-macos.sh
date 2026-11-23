# shellcheck shell=bash
# install nix on the mac, on the cache volume when the workflow caches the store
set -eo pipefail

if [ -z "${TANGLED_NIX_VOLUME:-}" ]; then
  curl --proto '=https' --tlsv1.2 -sSf -L "$TANGLED_NIX_INSTALLER" | sh -s -- install --no-confirm --prefer-upstream-nix
  exit
fi

if [ -d "$TANGLED_NIX_VOLUME/store" ]; then
  echo "The Nix store is on the cache volume from an earlier run."
else
  echo "The cache volume has no Nix store yet; installing Nix onto it."
fi

# the installer finds the volume by its disk and its label
info=$(mktemp)
diskutil info -plist "$TANGLED_NIX_VOLUME" > "$info"

# upstream nix, because only it can leave the volume unencrypted
# an encrypted volume keeps its key on this mac, so the next mac cannot open it
curl --proto '=https' --tlsv1.2 -sSf -L "$TANGLED_NIX_INSTALLER" | sh -s -- install macos --no-confirm --prefer-upstream-nix \
  --encrypt false \
  --root-disk "$(plutil -extract ParentWholeDisk raw "$info")" \
  --volume-label "$(plutil -extract VolumeName raw "$info")"

# keep the evaluation and fetch caches of nix on the same volume as the store
sudo mkdir -p /nix/var/tangled/xdg-cache
# an earlier run can leave files there that root made, so give the whole tree to the runner
# find stops at the first file that is not the runner's, so this costs little
if [ -n "$(sudo find /nix/var/tangled/xdg-cache ! -user "$(id -u)" -print -quit)" ]; then
  sudo chown -R "$(id -u)" /nix/var/tangled/xdg-cache
fi
mkdir -p "$HOME/.cache"
ln -sfn /nix/var/tangled/xdg-cache "$HOME/.cache/nix"
