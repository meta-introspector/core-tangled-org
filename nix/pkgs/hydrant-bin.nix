{
  callPackage,
  rustPlatform,
  hydrant,
}:
# without the jetstream feature there is no /subscribe feed for spindle, appview and deliberi
# the derivation reads cargoBuildFeatures, so a buildFeatures override silently does nothing
(callPackage "${hydrant}/default.nix" {inherit rustPlatform;}).overrideAttrs {
  cargoBuildFeatures = ["jetstream"];
}
