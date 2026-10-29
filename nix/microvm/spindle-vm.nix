{
  self,
  microvm,
  spindleRegistry,
}: runnerModule: let
  # merged into base.nix's nixpkgs entry, so nixpkgs#lib.version carries the rev
  registry = {
    nixpkgs.to = {inherit (spindleRegistry.nixpkgs) rev lastModified;};
    unstable.to = spindleRegistry.unstable;
  };
in {
  imports = [
    microvm.nixosModules.microvm
    ./base.nix
    runnerModule
    self.nixosModules.shuttle
    ({
      config,
      pkgs,
      ...
    }: {
      services.tangled.shuttle.enable = true;
      nix.registry = registry;

      # the blacklist goes by label, so a rename in nixpkgs would quietly trust them
      # again. the main bundle keeps blacklisted roots as rejected TRUSTED CERTIFICATE
      # blocks, so look in the no-trust-rules one
      system.checks = [
        (pkgs.runCommand "spindle-distrusted-roots-check" {} ''
          ${pkgs.python3.interpreter} ${../pkgs/spindle-distrusted-roots/distrust-roots.py} \
            --roots ${../pkgs/spindle-distrusted-roots/roots} \
            ${dirOf config.environment.etc."ssl/certs/ca-certificates.crt".source}/ca-no-trust-rules-bundle.crt
          touch $out
        '')
      ];

      # the blacklist goes by label, so a rename in nixpkgs would quietly trust them
      # again. the main bundle keeps blacklisted roots as rejected TRUSTED CERTIFICATE
      # blocks, so look in the no-trust-rules one
      system.checks = [
        (pkgs.runCommand "spindle-distrusted-roots-check" {} ''
          ${pkgs.python3.interpreter} ${../pkgs/spindle-distrusted-roots/distrust-roots.py} \
            --roots ${../pkgs/spindle-distrusted-roots/roots} \
            ${dirOf config.environment.etc."ssl/certs/ca-certificates.crt".source}/ca-no-trust-rules-bundle.crt
          touch $out
        '')
      ];

      environment.etc = {
        "spindle/nixos/base.nix".source = ./base.nix;
        "spindle/nixos/runner.nix".source = runnerModule;
        "spindle/nixos/shuttle.nix".text = ''
          { config, lib, pkgs, ... }:
          {
            imports = [${../modules/shuttle.nix}];
            services.tangled.shuttle.package = lib.mkDefault ${self.packages.${pkgs.stdenv.hostPlatform.system}.shuttle};
          }
        '';
        "spindle/nixos/user-config.nix".source = ./user-config.nix;
        "spindle/nixos/microvm".source = microvm;
        # pkgs.path is fine here because we pass the nixpkgs source into the vm in ./base.nix
        "spindle/nixos/default.nix".text = ''
          let
            nixpkgs = ${pkgs.path};
            nixos = import (nixpkgs + "/nixos") {
              system = "${pkgs.stdenv.hostPlatform.system}";
              configuration = {
                imports = [
                  /etc/spindle/nixos/microvm/nixos-modules/microvm/default.nix
                  /etc/spindle/nixos/base.nix
                  /etc/spindle/nixos/runner.nix
                  /etc/spindle/nixos/shuttle.nix
                  /etc/spindle/nixos/user-config.nix
                ];
                services.tangled.shuttle.enable = true;
                nix.registry = builtins.fromJSON '''${builtins.toJSON registry}''';
              };
            };
          in
          nixos.system
        '';
      };
    })
  ];
}
