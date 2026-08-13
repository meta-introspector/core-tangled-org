# Shared cargoLock for every package built from the root Cargo.lock.
# Bump the hash whenever the jacquard rev in Cargo.toml's [patch.crates-io] changes:
#   nix-prefetch-git --url https://tangled.org/oppi.li/jacquard --rev <rev> --fetch-submodules
src: {
  lockFile = "${src}/Cargo.lock";
  # One entry covers every crate from the same git rev; importCargoLock keys by commit sha.
  outputHashes = {
    "jacquard-0.12.1" = "sha256-cq5E8wkLp64nuSpaSrsZgUmqlBp4tnpxNqt5Zs0EDu0=";
  };
}
