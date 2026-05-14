{
  buildGoApplication,
  modules,
  appview-static-files,
  sqlite-lib,
  src,
  # optional path to a directory of template overrides; files here are
  # copied on top of appview/pages/templates/ before the Go embed runs,
  # so any template file can be replaced without forking the whole tree.
  customTemplatesDir ? null,
}:
buildGoApplication {
  pname = "appview";
  version = "0.1.0";
  inherit src modules;

  postUnpack = ''
    pushd source
    mkdir -p appview/pages/static
    cp -frv ${appview-static-files}/* appview/pages/static
    ${
      if customTemplatesDir != null
      then ''
        echo "overlaying custom templates from ${customTemplatesDir}"
        cp -rfv ${customTemplatesDir}/* appview/pages/templates/
      ''
      else ""
    }
    popd
  '';

  doCheck = false;
  subPackages = ["cmd/appview"];

  tags = ["libsqlite3"];
  env.CGO_CFLAGS = "-I ${sqlite-lib}/include ";
  env.CGO_LDFLAGS = "-L ${sqlite-lib}/lib";
  CGO_ENABLED = 1;
}
