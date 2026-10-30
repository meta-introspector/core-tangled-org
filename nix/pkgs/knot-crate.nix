{
  rustPlatform,
  src,
  crate,
  cmake,
  perl,
  ...
}:
rustPlatform.buildRustPackage {
  pname = crate;
  version = "1.20.0";

  inherit src;

  cargoLock = import ../cargo-lock.nix src;

  nativeBuildInputs = [
    cmake
    perl
  ];

  dontUseCmakeConfigure = true;

  cargoBuildFlags = ["--bin" crate "--package" crate];
  doCheck = false;

  meta.mainProgram = crate;
}
