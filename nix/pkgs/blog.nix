{
  stdenv,
  nodejs,
  pnpm,
  fetchPnpmDeps,
  pnpmConfigHook,
  buildGoApplication,
  modules,
  src,
  web-static-files,
}:
stdenv.mkDerivation (finalAttrs: {
  pname = "tangled-blog";
  version = "0.0.1";

  # the blog renders the web app's ui components and theme straight from
  # web/src, so the build needs the repo root too
  inherit src;
  sourceRoot = "${src.name}/blog";

  pnpmDeps = fetchPnpmDeps {
    inherit (finalAttrs) pname version src sourceRoot;
    fetcherVersion = 2;
    hash = "sha256-Xt0NUbeCiz7TKzhtuBZHXw4x5WkWwqmtf3Wlf0g6Nvo=";
  };

  nativeBuildInputs = [
    nodejs
    pnpm
    pnpmConfigHook
  ];

  env.ASTRO_TELEMETRY_DISABLED = "1";

  # same self-hosted fonts and logos as the web app (web/src/fonts.css)
  preBuild = ''
    mkdir -p public/fonts public/logos
    cp -f ${web-static-files}/fonts/* public/fonts/
    cp -f ${web-static-files}/logos/* public/logos/
  '';

  buildPhase = ''
    runHook preBuild
    pnpm run build
    runHook postBuild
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
})
