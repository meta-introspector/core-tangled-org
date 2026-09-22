{
  rustPlatform,
  src,
  ...
}: let
  flags = ["--bin" "tranquil-gate" "--package" "tranquil-gate"];
in
  rustPlatform.buildRustPackage {
    pname = "tranquil-gate";
    version = "0.1.0";

    inherit src;

    cargoLock = import ../cargo-lock.nix src;

    cargoBuildFlags = flags;
    cargoTestFlags = flags;

    meta.mainProgram = "tranquil-gate";
  }
