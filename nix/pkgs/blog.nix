{
  buildNpmPackage,
  buildGoApplication,
  modules,
  src,
  web-static-files,
}:
buildNpmPackage {
  pname = "tangled-blog";
  version = "0.0.1";

  # the blog renders the web app's ui components and theme straight from
  # web/src, so the build needs the repo root too
  inherit src;
  sourceRoot = "${src.name}/blog";

  npmDepsHash = "sha256-ZJSs4Iv0aUC6IYk0pJbXIVUaGXrLNrcNmKDGfN8iP0U=";

  env.ASTRO_TELEMETRY_DISABLED = "1";

  # same self-hosted fonts and logos as the web app (web/src/fonts.css)
  preBuild = ''
    mkdir -p public/fonts public/logos
    cp -f ${web-static-files}/fonts/* public/fonts/
    cp -f ${web-static-files}/logos/* public/logos/
  '';

  installPhase = ''
    runHook preInstall
    cp -r dist $out
    runHook postInstall
  '';

  # `blog publish`, which mirrors the posts to the pds as standard.site records
  passthru.bin = buildGoApplication {
    pname = "blog";
    version = "0.1.0";
    inherit src modules;
    doCheck = false;
    subPackages = ["cmd/blog"];
  };
}
