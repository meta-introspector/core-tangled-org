{
  buildGoApplication,
  modules,
  src,
}:
buildGoApplication {
  pname = "knotmirror-legacy";
  version = "0.1.0";
  inherit src modules;

  doCheck = false;

  subPackages = ["cmd/knotmirror"];

  meta = {
    mainProgram = "knotmirror";
  };
}
