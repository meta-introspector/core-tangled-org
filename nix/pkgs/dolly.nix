{
  buildGoApplication,
  mkGoSrc,
  modules,
  writeShellScriptBin,
}: let
  dolly-unwrapped = buildGoApplication {
    pname = "dolly-unwrapped";
    version = "0.1.0";
    inherit modules;
    src = mkGoSrc "cmd/dolly";
    doCheck = false;
    subPackages = ["cmd/dolly"];
  };
in
  writeShellScriptBin "dolly" ''
    exec ${dolly-unwrapped}/bin/dolly \
    -template ${../../cmd/dolly/templates} \
    "$@"
  ''
