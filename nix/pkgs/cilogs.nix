{
  buildGoApplication,
  modules,
  src,
}:
buildGoApplication {
  pname = "cilogs";
  version = "0.1.0";
  inherit src modules;

  doCheck = false;

  subPackages = ["cmd/cilogs"];
  CGO_ENABLED = 0;

  meta = {
    mainProgram = "cilogs";
  };
}
