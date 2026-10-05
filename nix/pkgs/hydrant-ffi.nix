{
  lib,
  callPackage,
  rustPlatform,
  hydrant,
}: let
  # spindle gets the go wrapper from go.mod and this staticlib from the flake
  # input, so both have to be the same commit or the two sides of the C api
  # can disagree
  goModLine = lib.findFirst (lib.hasInfix "tangled.org/ptr.pet/hydrant ") null (lib.splitString "\n" (builtins.readFile ../../go.mod));
  goModRev = builtins.head (builtins.match ".*-([0-9a-f]{12})" goModLine);
in
  assert lib.assertMsg (lib.hasPrefix goModRev hydrant.rev)
  "the hydrant input is at ${hydrant.rev} but go.mod pins ${goModRev}, bump them together";
    (callPackage "${hydrant}/default.nix" {inherit rustPlatform;}).overrideAttrs {
      pname = "hydrant-ffi";
      cargoBuildFlags = ["-p" "hydrant-ffi"];
      postInstall = "install -Dm644 ffi/include/hydrant.h -t $out/include";
    }
