{
  buildGoApplication,
  modules,
  sqlite-lib,
  src,
}:
buildGoApplication {
  pname = "migrator";
  version = "0.1.0";
  inherit src modules;

  doCheck = false;

  subPackages = ["cmd/migrator"];
  tags = ["libsqlite3"];

  env.CGO_CFLAGS = "-I ${sqlite-lib}/include ";
  env.CGO_LDFLAGS = "-L ${sqlite-lib}/lib";
  CGO_ENABLED = 1;

  meta = {
    mainProgram = "migrator";
  };
}
