{
  lib,
  pkgsStatic,
  closureInfo,
  runCommand,
  squashfsTools,
  spindle-image-helpers,
}: let
  bash = pkgsStatic.bashNonInteractive;
  caPath = "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem";
  doas = pkgsStatic.doas.override {withPAM = false;};
  gitAlpine = pkgsStatic.callPackage ./spindle-static-git.nix {};
  gitAlma = pkgsStatic.callPackage ./spindle-static-git.nix {
    curlMinimal = pkgsStatic.curlMinimal.overrideAttrs (old: {
      configureFlags = (old.configureFlags or []) ++ ["--with-ca-bundle=${caPath}"];
    });
  };
  common = [pkgsStatic.nixStatic (lib.getBin pkgsStatic.jq)];
  alpine = common ++ [bash gitAlpine (lib.getBin pkgsStatic.curlMinimal) (lib.getBin pkgsStatic.zstd)];
  almalinux = common ++ [gitAlma];
  closure = closureInfo {rootPaths = lib.unique (alpine ++ almalinux ++ [doas]);};
  disk =
    runCommand "spindle-tools-disk-${pkgsStatic.stdenv.hostPlatform.linuxArch}" {
      __structuredAttrs = true;
      unsafeDiscardReferences.out = true;
      nativeBuildInputs = [squashfsTools];
    } ''
      out="''${outputs[out]}"
      mkdir -p "$out" tools/store
      while IFS= read -r path; do
        cp -a "$path" tools/store/
      done < ${closure}/store-paths
      cp ${closure}/{registration,store-paths} tools/
      identity="$(basename "$out").squashfs"
      printf '%s\n' "$identity" > tools/identity
      ${spindle-image-helpers.distrustRoots} tools
      mksquashfs tools "$out/$identity" -comp zstd -Xcompression-level 19 -noappend -no-xattrs -all-root -quiet
    '';
  identity = "${baseNameOf "${disk}"}.squashfs";
in {
  inherit disk identity bash caPath doas alpine almalinux;
  spec = {
    inherit identity;
    path = "${disk}/${identity}";
  };
}
