{
  rustPlatform,
  src,
  ...
}: let
  flags = ["--bin" "gitmirror" "-p" "gitmirror"];
in
  rustPlatform.buildRustPackage {
    pname = "gitmirror";
    version = "0.0.1";

    inherit src;

    doCheck = false;

    cargoLock.lockFile = "${src}/Cargo.lock";

    cargoBuildFlags = flags;
    cargoTestFlags = flags;
  }
